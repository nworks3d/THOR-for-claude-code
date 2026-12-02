use super::*;

#[test]
fn install_writes_a_post_commit_hook_that_calls_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let results = install_git_hooks(dir.path(), EXE, ROOT).unwrap();

    assert!(results.iter().all(|(_, o)| *o == HookOutcome::Added));
    let body = fs::read_to_string(dir.path().join("post-commit")).unwrap();
    assert!(body.contains(EXE), "the hook must call the codeindex binary");
    assert!(body.contains("refresh"), "and it must call refresh");
}

/// Why: `core.hooksPath` switches off every
/// repository's own hooks. A dispatcher that does not chain would silence
/// this project's private-data gate without a word.
#[test]
fn every_dispatcher_hands_control_back_to_the_repository_hook() {
    let dir = tempfile::tempdir().unwrap();
    install_git_hooks(dir.path(), EXE, ROOT).unwrap();

    for event in DISPATCHED_EVENTS {
        let body = fs::read_to_string(dir.path().join(event)).unwrap();
        assert!(
            body.contains(&format!("hooks/{event}")),
            "{event} must chain to the repository's own {event}"
        );
        assert!(
            body.contains("exec \"$repo_hook\""),
            "{event} must actually exec it, not merely name it"
        );
    }
}

#[test]
fn the_chain_uses_git_common_dir_so_it_never_points_at_itself() {
    let body = dispatcher_body("pre-commit", EXE, ROOT);
    assert!(body.contains("--git-common-dir"));
    assert!(
        !body.contains("--git-path hooks"),
        "--git-path hooks answers with OUR directory once core.hooksPath is set, \
             so the chain would exec itself forever"
    );
}

#[test]
fn an_existing_foreign_hooks_path_is_never_taken_over() {
    let ours = "C:/Users/dev/thor2/githooks";
    assert_eq!(decide_hooks_path(None, ours), HooksPathOutcome::Set);
    assert_eq!(decide_hooks_path(Some(""), ours), HooksPathOutcome::Set);
    assert_eq!(decide_hooks_path(Some(ours), ours), HooksPathOutcome::AlreadyOurs);
    assert_eq!(
        decide_hooks_path(Some("C:\\Users\\dev\\thor2\\githooks\\"), ours),
        HooksPathOutcome::AlreadyOurs,
        "the same directory with the other slash is still ours"
    );
    assert_eq!(
        decide_hooks_path(Some("D:/someone/else/hooks"), ours),
        HooksPathOutcome::Foreign("D:/someone/else/hooks".to_string())
    );
}

#[test]
fn installing_twice_reports_already_present_and_rewrites_nothing() {
    let dir = tempfile::tempdir().unwrap();
    install_git_hooks(dir.path(), EXE, ROOT).unwrap();
    let before = fs::read(dir.path().join("post-commit")).unwrap();

    let second = install_git_hooks(dir.path(), EXE, ROOT).unwrap();
    assert!(second.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent));
    assert_eq!(before, fs::read(dir.path().join("post-commit")).unwrap());
}

/// A commit must never fail or stall because the index could not be
/// refreshed. git ignores post-commit's exit code, but a hook that exits
/// non-zero still prints noise, and `set -e` would abandon the chain.
#[test]
fn the_post_commit_body_never_lets_a_failure_escape() {
    let body = dispatcher_body("post-commit", EXE, ROOT);
    assert!(body.contains(">/dev/null 2>&1"), "refresh output stays out of the way");
    assert!(body.trim_end().ends_with("exit 0"));
    assert!(!body.contains("set -e"), "set -e would skip the chain on any failure");
}

#[test]
fn the_post_commit_body_only_refreshes_when_an_index_exists() {
    let body = dispatcher_body("post-commit", EXE, ROOT);
    assert!(
        body.contains("[ -f \"$INDEX_ROOT/$key.db\" ]"),
        "a repository THOR has no index for must be left completely alone"
    );
}

#[test]
fn merge_rewrite_and_branch_switch_refresh_and_other_hooks_do_not() {
    for event in ["post-commit", "post-merge", "post-rewrite", "post-checkout"] {
        let body = dispatcher_body(event, EXE, ROOT);
        assert!(body.contains(EXE) && body.contains("refresh"), "{event} must refresh");
        assert!(body.contains(&format!("hooks/{event}")), "{event} must still chain");
        assert!(body.trim_end().ends_with("exit 0"));
    }
    let checkout = dispatcher_body("post-checkout", EXE, ROOT);
    let guard = "if [ \"$3\" = \"1\" ]; then";
    assert!(checkout.contains(guard), "only a branch switch refreshes");
    assert!(checkout.find(guard).unwrap() < checkout.find(EXE).unwrap());
    for event in ["pre-push", "pre-rebase", "commit-msg", "prepare-commit-msg"] {
        assert!(!dispatcher_body(event, EXE, ROOT).contains(EXE), "{event} must not refresh");
    }
}

#[test]
fn a_fast_forward_merge_refreshes_and_a_file_checkout_does_not() {
    let repo = GateRepo::new();
    // A stand-in for the code index program: it appends one line per call.
    let fake = repo.root.path().join("fakeindex.sh");
    let log = repo.root.path().join("calls.log");
    fs::write(&fake, format!("#!/bin/sh\necho \"$3\" >> \"{}\"\n", slashes(&log))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let index_root = repo.root.path().join("index");
    fs::create_dir_all(&index_root).unwrap();
    // The project key is the repository folder's name.
    fs::write(index_root.join("repo.db"), "").unwrap();
    install_git_hooks(&repo.hooks(), &slashes(&fake), &slashes(&index_root)).unwrap();
    let calls = || fs::read_to_string(&log).unwrap_or_default().lines().count();

    repo.write("a.txt", b"one\n");
    repo.stage_all();
    assert!(repo.commit("one").status.success());
    repo.git_ok(&["branch", "side"]);
    repo.git_ok(&["checkout", "--quiet", "side"]);
    repo.write("a.txt", b"two\n");
    repo.stage_all();
    assert!(repo.commit("two").status.success());
    repo.git_ok(&["checkout", "--quiet", "-"]);

    let before = calls();
    repo.git_ok(&["merge", "--quiet", "--ff-only", "side"]);
    assert_eq!(calls(), before + 1, "a fast-forward merge refreshes the index once");

    let before = calls();
    repo.git_ok(&["checkout", "--quiet", "HEAD~1", "--", "a.txt"]);
    assert_eq!(calls(), before, "a checkout of a single file must not refresh");
}

/// Every hook event of `githooks(5)` in git 2.55 (the manual page's own
/// section headings: `git help githooks`). When a later git documents one
/// more, it goes here AND in `DISPATCHED_EVENTS` or `NOT_DISPATCHED`, and this
/// test says so until it does.
const GIT_DOCUMENTS: [&str; 28] = [
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

/// The list is a safety floor: an event missing here is a repository hook
/// git silently stops calling. Checked against ALL of git's documented
/// events, in both directions:
/// nothing documented is missing, nothing is listed twice, and the events
/// left out are named with a reason.
#[test]
fn the_dispatcher_set_is_every_hook_event_git_documents() {
    let mut ours: Vec<&str> = DISPATCHED_EVENTS.iter().copied().chain(NOT_DISPATCHED.iter().map(|(event, _)| *event)).collect();
    ours.sort_unstable();
    let mut documented = GIT_DOCUMENTS.to_vec();
    documented.sort_unstable();
    assert_eq!(ours, documented, "a hook event git documents has no dispatcher and no reason for having none (or one is listed twice)");
    for event in FIRST_EVENTS {
        assert!(DISPATCHED_EVENTS.contains(event), "{event} was dispatched by every earlier version");
    }
    for (event, why) in NOT_DISPATCHED {
        assert!(!DISPATCHED_EVENTS.contains(event), "{event} is both dispatched and left out");
        assert!(why.len() > 20, "{event} is left out without a reason");
    }
}

#[test]
fn install_writes_a_dispatcher_for_every_dispatched_event_and_none_for_the_two_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let results = install_git_hooks(dir.path(), EXE, ROOT).unwrap();
    assert_eq!(results.len(), DISPATCHED_EVENTS.len());
    for event in GIT_DOCUMENTS {
        let left_out = NOT_DISPATCHED.iter().any(|(e, _)| *e == event);
        assert_eq!(dir.path().join(event).is_file(), !left_out, "{event}");
    }
}

/// A hooks folder an older version made holds only the nine first
/// dispatchers: it is still THOR's own, or an uninstall would leave it.
#[test]
fn a_hooks_folder_with_only_the_first_nine_dispatchers_is_still_recognised_as_thors() {
    let dir = tempfile::tempdir().unwrap();
    install_git_hooks(dir.path(), EXE, ROOT).unwrap();
    for event in DISPATCHED_EVENTS.iter().filter(|e| !FIRST_EVENTS.contains(e)) {
        fs::remove_file(dir.path().join(event)).unwrap();
    }
    assert!(is_thor_made_hooks_dir(&dir.path().display().to_string()));
    fs::remove_file(dir.path().join("pre-push")).unwrap();
    assert!(!is_thor_made_hooks_dir(&dir.path().display().to_string()), "a folder that lost a first dispatcher is not recognised");
}

#[test]
fn the_hook_files_are_written_with_lf_and_no_bom() {
    let dir = tempfile::tempdir().unwrap();
    install_git_hooks(dir.path(), EXE, ROOT).unwrap();

    for event in DISPATCHED_EVENTS {
        let bytes = fs::read(dir.path().join(event)).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "{event} carries a BOM");
        assert!(!bytes.contains(&b'\r'), "{event} carries CRLF, which git's sh chokes on");
    }
}
