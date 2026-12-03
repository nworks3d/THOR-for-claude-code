use super::*;

/// A bare remote that refuses any object over `limit` bytes, the way
/// GitHub refuses a file over 100 MB - the exact failure.
fn refuse_big_objects(remote: &Path, limit: u64) {
    let hook = remote.join("hooks").join("pre-receive");
    let script = [
        "#!/bin/sh".to_string(),
        "while read old new ref; do".to_string(),
        "  if [ \"$old\" = 0000000000000000000000000000000000000000 ]; then range=\"$new\"; else range=\"$old..$new\"; fi".to_string(),
        format!("  git rev-list --objects $range | git cat-file --batch-check='%(objectsize) %(rest)' | awk '$1 > {limit} {{bad=1}} END {{exit bad}}' || {{ echo 'file is too large for this remote' >&2; exit 1; }}"),
        "done".to_string(),
        String::new(),
    ]
    .join("\n");
    std::fs::write(&hook, script).unwrap();
    // The machine's shared git hooks (core.hooksPath) would otherwise
    // replace this remote's own hooks folder.
    git_ok(remote, &["config", "core.hooksPath", hook.parent().unwrap().to_str().unwrap()]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn a_log_bigger_than_the_remote_allows_still_backs_up_in_segments() {
    let fx = make_git_fixture();
    refuse_big_objects(&fx.remote, 150_000);
    let store = big_store(300);
    let sizes = Sizes { segment_bytes: 100_000, push_limit_bytes: 150_000 };
    let out = backup_to_repo_sized(&store, &fx.work, "thor2", true, sizes).unwrap().to_string();
    assert!(out.starts_with("pushed thor2 backup ("), "{out}");
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(0));
    assert!(!fx.work.join("thor2").join("events.jsonl").exists());
    assert!(fx.work.join("thor2").join("events-0001.jsonl").exists());
}

/// Control for the test above: the fixture remote really does refuse one
/// big file, so the segment test proves something.
#[test]
fn the_fixture_remote_refuses_a_single_big_file() {
    let fx = make_git_fixture();
    refuse_big_objects(&fx.remote, 150_000);
    std::fs::write(fx.work.join("big.bin"), vec![b'x'; 200_000]).unwrap();
    git_ok(&fx.work, &["add", "big.bin"]);
    git_ok(&fx.work, &["commit", "-m", "big"]);
    let out = Command::new("git").arg("-C").arg(&fx.work).args(["push", "origin", "main"]).output().unwrap();
    assert!(!out.status.success(), "the control remote must refuse the big file");
}

#[test]
fn the_old_single_file_leaves_the_export_tree_in_the_same_commit() {
    let fx = make_git_fixture();
    let store = big_store(20);
    std::fs::create_dir_all(fx.work.join("thor2")).unwrap();
    std::fs::write(fx.work.join("thor2").join("events.jsonl"), "{}\n").unwrap();
    git_ok(&fx.work, &["add", "thor2/"]);
    git_ok(&fx.work, &["commit", "-m", "old single-file backup"]);
    git_ok(&fx.work, &["push", "origin", "main"]);
    let sizes = Sizes { segment_bytes: 100_000, push_limit_bytes: 150_000 };
    backup_to_repo_sized(&store, &fx.work, "thor2", true, sizes).unwrap();
    let tree = Command::new("git")
        .arg("-C")
        .arg(&fx.work)
        .args(["ls-tree", "-r", "--name-only", "origin/main"])
        .output()
        .unwrap();
    let tree = String::from_utf8_lossy(&tree.stdout).to_string();
    assert!(!tree.contains("thor2/events.jsonl"), "old file still in the remote tree: {tree}");
    assert!(tree.contains("thor2/events-0001.jsonl"), "{tree}");
}

/// The stuck state the live repo is in: a local backup commit that holds
/// a file the remote will never take. The next run drops that one local
/// commit (it is only an export, regenerated below) and pushes the
/// segments - no force push, nothing on the remote is rewritten.
#[test]
fn a_local_commit_the_remote_refuses_is_replaced_not_pushed_forever() {
    let fx = make_git_fixture();
    refuse_big_objects(&fx.remote, 150_000);
    let store = big_store(300);
    std::fs::create_dir_all(fx.work.join("thor2")).unwrap();
    let mut f = std::fs::File::create(fx.work.join("thor2").join("events.jsonl")).unwrap();
    export_jsonl(&store, &mut f).unwrap();
    drop(f);
    git_ok(&fx.work, &["add", "thor2/"]);
    git_ok(&fx.work, &["commit", "-m", "thor2 backup (300 events)"]);
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(1));

    let sizes = Sizes { segment_bytes: 100_000, push_limit_bytes: 150_000 };
    let out = backup_to_repo_sized(&store, &fx.work, "thor2", true, sizes).unwrap().to_string();
    assert!(out.contains("dropped 1 local backup commit"), "must say what it did: {out}");
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(0));
    let log = Command::new("git")
        .arg("-C")
        .arg(&fx.work)
        .args(["log", "--format=%s", "origin/main"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout).lines().count(), 2, "initial + one new backup commit");
}

#[test]
fn an_unpushed_commit_that_is_not_a_backup_is_never_dropped() {
    let fx = make_git_fixture();
    let store = big_store(300);
    std::fs::write(fx.work.join("big.bin"), vec![b'x'; 200_000]).unwrap();
    git_ok(&fx.work, &["add", "big.bin"]);
    git_ok(&fx.work, &["commit", "-m", "someone's own work"]);
    let sizes = Sizes { segment_bytes: 100_000, push_limit_bytes: 150_000 };
    let err = backup_to_repo_sized(&store, &fx.work, "thor2", true, sizes);
    assert!(err.is_err(), "a commit that is not ours must be reported, never rewritten");
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(1), "the commit must still be there");
}
