use super::*;

// ------------------------------------- one backup at a time, and no hang

/// The backup folder's lock file (what another running backup leaves).
fn lock_of(repo: &Path) -> PathBuf {
    repo.join(".git").join(RUN_LOCK_NAME)
}

#[test]
fn a_backup_started_while_another_runs_does_nothing_and_does_not_fail() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    std::fs::write(lock_of(&fx.work), "running").unwrap();

    let out = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();

    // "backup is..." is the start of every line the backup program reads as "sent nothing, failed nothing".
    assert!(out.starts_with("backup is already running"), "{out}");
    assert!(!fx.work.join("thor2").exists(), "nothing was exported while another run held the folder");
    assert!(lock_of(&fx.work).exists(), "the other run's lock is left alone");

    std::fs::remove_file(lock_of(&fx.work)).unwrap();
    let out = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert!(out.starts_with("pushed thor2 backup"), "{out}");
    assert!(!lock_of(&fx.work).exists(), "the lock goes when the run ends");
}

#[test]
fn a_lock_left_by_a_killed_run_is_taken_over_after_an_hour_and_not_before() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let set_age = |secs: u64| {
        std::fs::write(lock_of(&fx.work), "killed").unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(lock_of(&fx.work)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
    };

    set_age(30 * 60);
    let young = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert!(young.starts_with("backup is already running") && young.contains("(started 30 min ago)"), "{young}");

    set_age(2 * 3600);
    let old = backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert!(old.starts_with("pushed thor2 backup"), "a lock two hours old is a killed run's: {old}");
    assert!(!lock_of(&fx.work).exists());
}

#[test]
fn a_failed_run_still_lets_go_of_the_lock() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    git_ok(&fx.work, &["remote", "set-url", "--push", "origin", "/no/such/path"]);

    assert!(backup_to_repo(&store, &fx.work, "thor2", true).is_err());

    assert!(!lock_of(&fx.work).exists(), "the next run must not find a lock a failure left");
}
