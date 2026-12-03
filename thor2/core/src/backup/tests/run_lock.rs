use super::*;
use std::path::PathBuf;
use std::time::SystemTime;

// ------------------------------------- one backup at a time, and no hang

/// The backup folder's lock file (what another running backup holds).
fn lock_of(repo: &Path) -> PathBuf {
    repo.join(".git").join(RUN_LOCK_NAME)
}

/// Another running backup: the lock file open and locked, as `take_run_lock`
/// does it.
fn hold_lock_as_another_run(repo: &Path) -> std::fs::File {
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock_of(repo)).unwrap();
    file.try_lock().expect("nobody else holds the lock yet");
    file
}

#[test]
fn a_backup_started_while_another_runs_does_nothing_and_does_not_fail() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let other = hold_lock_as_another_run(&fx.work);

    let skipped = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert_eq!(skipped.result, BackupResult::Busy);
    assert!(!skipped.result.ran());
    let out = skipped.to_string();

    assert!(out.starts_with("backup is already running"), "{out}");
    assert!(!fx.work.join("thor2").exists(), "nothing was exported while another run held the folder");

    drop(other);
    let out = backup_to_repo(&store, &fx.work, "thor2", true).unwrap().to_string();
    assert!(out.starts_with("pushed thor2 backup"), "{out}");
}

#[test]
fn a_waiting_run_says_how_long_the_other_one_has_been_running() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let other = hold_lock_as_another_run(&fx.work);
    other.set_modified(SystemTime::now() - Duration::from_secs(30 * 60)).unwrap();

    let out = backup_to_repo(&store, &fx.work, "thor2", true).unwrap().to_string();
    assert!(out.starts_with("backup is already running") && out.contains("(started 30 min ago)"), "{out}");
}

#[test]
fn a_lock_file_left_by_a_killed_run_holds_nothing() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    // A killed run took its operating-system lock with it; only the file is left.
    std::fs::write(lock_of(&fx.work), "killed").unwrap();

    let out = backup_to_repo(&store, &fx.work, "thor2", true).unwrap().to_string();
    assert!(out.starts_with("pushed thor2 backup"), "a dead run's file is no reason to wait: {out}");
}

#[test]
fn a_failed_run_still_lets_go_of_the_lock() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    git_ok(&fx.work, &["remote", "set-url", "--push", "origin", "/no/such/path"]);

    assert!(backup_to_repo(&store, &fx.work, "thor2", true).is_err());

    assert!(matches!(take_run_lock(&fx.work), RunLock::Taken(_)), "the next run must not find a lock a failure left");
}
