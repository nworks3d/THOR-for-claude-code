use super::*;

// ------------------------------------------------ the NAS remote

/// The fixture plus a second bare remote called `nas` that already has
/// `main` (the state after the first push to the NAS by hand).
fn fixture_with_nas() -> (GitFixture, std::path::PathBuf) {
    let fx = make_git_fixture();
    let nas = fx._dir.path().join("nas.git");
    git_ok(fx._dir.path(), &["init", "--bare", nas.to_str().unwrap()]);
    git_ok(&fx.work, &["remote", "add", "nas", nas.to_str().unwrap()]);
    git_ok(&fx.work, &["push", "nas", "main"]);
    (fx, nas)
}

fn count_commits(git_dir: &Path, rev: &str) -> usize {
    let out = Command::new("git").arg("-C").arg(git_dir).args(["rev-list", "--count", rev]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
fn a_remote_named_nas_gets_the_backup_by_itself_and_origin_is_left_alone() {
    let (fx, nas) = fixture_with_nas();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let out = backup_to_remote(&store, &fx.work, "thor2", true, None).unwrap().to_string();
    assert!(out.contains("pushed thor2 backup"), "{out}");
    assert_eq!(count_commits(&nas, "main"), 2, "the NAS has the initial commit and the backup");
    assert_eq!(count_commits(&fx.remote, "main"), 1, "origin must not receive the backup");
}

#[test]
fn the_plain_entry_point_also_follows_the_nas_remote() {
    // The hook and the scheduled task never pass a remote: they must end
    // up at the NAS anyway.
    let (fx, nas) = fixture_with_nas();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    backup_to_repo(&store, &fx.work, "thor2", true).unwrap();
    assert_eq!(count_commits(&nas, "main"), 2);
    assert_eq!(count_commits(&fx.remote, "main"), 1);
}

#[test]
fn a_remote_asked_for_by_name_beats_the_nas_default() {
    let (fx, nas) = fixture_with_nas();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    backup_to_remote(&store, &fx.work, "thor2", true, Some("origin")).unwrap();
    assert_eq!(count_commits(&fx.remote, "main"), 2);
    assert_eq!(count_commits(&nas, "main"), 1);
}

#[test]
fn a_remote_that_does_not_exist_is_refused_with_the_fix() {
    let fx = make_git_fixture();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    let err = backup_to_remote(&store, &fx.work, "thor2", true, Some("vault")).unwrap_err().to_string();
    assert!(err.contains("no remote named 'vault'") && err.contains("git remote add vault"), "{err}");
}

#[test]
fn a_commit_that_never_reached_the_nas_is_pushed_on_the_next_run() {
    let (fx, nas) = fixture_with_nas();
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);
    git_ok(&fx.work, &["remote", "set-url", "--push", "nas", "/no/such/path"]);
    assert!(backup_to_remote(&store, &fx.work, "thor2", true, None).is_err());
    assert_eq!(count_commits(&nas, "main"), 1);
    git_ok(&fx.work, &["remote", "set-url", "--push", "nas", nas.to_str().unwrap()]);
    let second = backup_to_remote(&store, &fx.work, "thor2", false, None).unwrap().to_string();
    assert!(second.contains("pushed 1 backup commit(s) that had not reached the remote"), "{second}");
    assert_eq!(count_commits(&nas, "main"), 2);
}

#[test]
fn the_target_names_the_nas_remote_and_its_address() {
    let (fx, nas) = fixture_with_nas();
    let target = resolve_target(&fx.work, None).unwrap();
    assert_eq!(target.remote, "nas");
    assert_eq!(target.branch, "main");
    assert_eq!(target.tracking.as_deref(), Some("refs/remotes/nas/main"));
    assert_eq!(remote_url(&fx.work, "nas").as_deref(), Some(nas.to_str().unwrap()));
}
