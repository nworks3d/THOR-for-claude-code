use super::*;

/// THE EXACT DEFECT, end to end: a run whose commit lands locally but
/// whose push fails (here, a broken PUSH url - the deterministic way to
/// get "pull succeeds, push fails" without racing a real network) must
/// leave that commit stuck ahead of `origin/main`. The NEXT run, even
/// well inside the debounce window, must push the stuck commit first
/// and say so - never silently wait out another DEBOUNCE_HOURS while
/// origin stays behind.
#[test]
fn a_commit_that_never_reached_origin_is_pushed_on_the_next_run_and_reported() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);

    // Break ONLY the push URL: `pull` (fetch) still reaches the real
    // remote and succeeds, so the run gets all the way to `commit`
    // before `push` fails - exactly the shape backup_to_repo's own doc
    // comment on this defect describes.
    git_ok(&fx.work, &["remote", "set-url", "--push", "origin", "/no/such/path"]);

    let first = backup_to_repo(&store, &fx.work, "thor2", true);
    assert!(first.is_err(), "a broken push URL must fail the run: {first:?}");
    assert_eq!(
        commits_ahead_of_upstream(&fx.work),
        Some(1),
        "the commit must land locally even though the push failed"
    );

    // Restore connectivity, then run again well inside the debounce
    // window (force = false): the catch-up push must still happen.
    git_ok(&fx.work, &["remote", "set-url", "--push", "origin", fx.remote.to_str().unwrap()]);
    let second = backup_to_repo(&store, &fx.work, "thor2", false).unwrap().to_string();
    assert!(
        second.contains("pushed 1 backup commit(s) that had not reached the remote"),
        "must say what it caught up: {second}"
    );
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(0), "origin must now have the commit");
}

/// The two "nothing to catch up" shapes together: right after a clean
/// push, local and upstream are equal, so the new catch-up logic must
/// add nothing to the output and must read exactly as it always has -
/// and a second, forced run with nothing new to commit must still
/// succeed rather than fail.
#[test]
fn local_equal_to_upstream_is_unchanged_and_a_forced_no_op_run_still_succeeds() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);

    let first = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert_eq!(first.result, BackupResult::Pushed);
    let out = first.to_string();
    assert!(
        out.starts_with("pushed thor2 backup ("),
        "a first real backup with nothing ahead of origin must read exactly as before: {out}"
    );
    assert!(!out.contains("had not reached the remote"));
    assert_eq!(commits_ahead_of_upstream(&fx.work), Some(0));

    // Forced again, nothing changed: must not fail, and must read
    // exactly as the existing "nothing to commit" line always has.
    let out2 = backup_to_repo(&store, &fx.work, "thor2", true);
    assert!(out2.is_ok(), "a forced run with nothing new to commit must not fail: {out2:?}");
    let out2 = out2.unwrap();
    assert_eq!(out2.result, BackupResult::Unchanged);
    assert_eq!(out2.to_string(), "no change since last backup (3 events) - nothing to commit");
}

/// A repo with no `origin` remote at all (or one whose `main` was never
/// fetched) has nothing to catch up and nothing to measure the debounce
/// against upstream with - the debounce must keep working from local
/// history alone, exactly as it did before this file learned about
/// upstreams, and it must never attempt a push that would only fail
/// loudly against a remote that does not exist.
#[test]
fn no_upstream_configured_keeps_todays_local_only_debounce() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    git_ok(dir.path(), &["init", "-b", "main", work.to_str().unwrap()]);
    git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    git_ok(&work, &["config", "user.name", "Test"]);
    std::fs::create_dir_all(work.join("thor2")).unwrap();
    std::fs::write(work.join("thor2").join("events.jsonl"), "{}\n").unwrap();
    git_ok(&work, &["add", "thor2/"]);
    git_ok(&work, &["commit", "-m", "prior local backup, no remote configured yet"]);

    let store = EventStore::in_memory().unwrap();
    let skipped = backup_to_repo(&store, &work, "thor2", false).unwrap();
    assert_eq!(skipped.result, BackupResult::Fresh);
    let out = skipped.to_string();
    assert!(
        out.contains("h old (< 20h) - skipping"),
        "with no origin at all, the debounce must still work from local history alone: {out}"
    );
    assert!(!out.contains("had not reached the remote"));
}

/// A backup repository with NO remote at all is a deliberate local copy
/// (`install --set-backup local`): it commits and says so, and neither
/// pulls nor pushes. A repository that has any remote still pulls and
/// pushes as before, so a typo'd remote name never turns into a silent
/// local-only backup.
#[test]
fn a_repository_with_no_remote_is_a_local_copy_that_commits_and_never_pushes() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    git_ok(dir.path(), &["init", "-b", "main", work.to_str().unwrap()]);
    git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    git_ok(&work, &["config", "user.name", "Test"]);

    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let made = backup_to_repo(&store, &work, "thor2", true).unwrap();
    assert_eq!(made.result, BackupResult::Local);
    let out = made.to_string();
    assert!(out.contains("local backup") && out.contains("no remote"), "{out}");
    let log = git_text(&work, &["log", "--oneline"]).unwrap();
    assert_eq!(log.lines().count(), 1, "one commit holds the export: {log}");

    let again = backup_to_repo(&store, &work, "thor2", true).unwrap().to_string();
    assert!(again.contains("nothing to commit"), "{again}");
}

/// Why: no upstream check here may be
/// hard-coded to `origin/main`. A branch tracking a DIFFERENT remote
/// name AND a DIFFERENT branch name - so a hard-coded pair could not
/// accidentally still work - proves the catch-up push, the debounce
/// age check, and the final pull/push all resolve the REAL configured
/// upstream (`@{u}`) instead.
#[test]
fn catch_up_and_backup_work_against_an_upstream_that_is_not_origin_main() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    let work = dir.path().join("work");
    git_ok(dir.path(), &["init", "--bare", remote.to_str().unwrap()]);
    let out = Command::new("git")
        .args(["clone", remote.to_str().unwrap(), work.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "clone failed: {}", String::from_utf8_lossy(&out.stderr));
    git_ok(&work, &["checkout", "-b", "release"]);
    git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    git_ok(&work, &["config", "user.name", "Test"]);
    git_ok(&work, &["remote", "rename", "origin", "upstream"]);
    git_ok(&work, &["commit", "--allow-empty", "-m", "initial"]);
    git_ok(&work, &["push", "-u", "upstream", "release"]);

    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);

    // Break ONLY the push URL, the same deterministic shape the
    // origin/main fixture above uses: `pull` (fetch) still reaches the
    // real remote and succeeds, so the run gets all the way to `commit`
    // before `push` fails.
    git_ok(&work, &["remote", "set-url", "--push", "upstream", "/no/such/path"]);
    let first = backup_to_repo(&store, &work, "thor2", true);
    assert!(first.is_err(), "a broken push URL must fail the run: {first:?}");
    assert_eq!(
        commits_ahead_of_upstream(&work),
        Some(1),
        "commits_ahead_of_upstream must resolve @{{u}} (upstream/release here), not a hard-coded \
         origin/main that does not exist in this fixture"
    );

    // Restore connectivity, then run again well inside the debounce
    // window (force = false): the catch-up push must still happen,
    // against the real upstream/release, not origin/main.
    git_ok(&work, &["remote", "set-url", "--push", "upstream", remote.to_str().unwrap()]);
    let second = backup_to_repo(&store, &work, "thor2", false).unwrap().to_string();
    assert!(
        second.contains("pushed 1 backup commit(s) that had not reached the remote"),
        "must catch up against the real upstream (upstream/release): {second}"
    );
    assert_eq!(commits_ahead_of_upstream(&work), Some(0), "the real upstream must now have the commit");
}
