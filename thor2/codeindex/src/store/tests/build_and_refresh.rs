use super::*;

// ---- requirement 1: index comes from git ----------------------------

#[test]
fn build_full_indexes_the_files_git_tracks_at_head() {
    let repo = TestRepo::init();
    repo.write("a.txt", "hello world");
    repo.write("sub/b.txt", "second file");
    let commit = repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    let stats = build_full(&mut store, repo.path()).unwrap();

    assert_eq!(stats.commit, commit);
    assert_eq!(stats.files_indexed, 2);
    assert_eq!(store.file_count().unwrap(), 2);
    assert_eq!(store.indexed_commit().unwrap(), Some(commit));
}

#[test]
fn an_untracked_file_never_appears_in_the_index() {
    // The point of requirement 1: this is a git-derived index, not a
    // directory scan - a file git does not know about must be invisible
    // to it even though it sits right there on disk.
    let repo = TestRepo::init();
    repo.write("tracked.txt", "this one is committed");
    repo.commit("initial");
    repo.write("untracked.txt", "this one never was");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let answer = search(&store, repo.path(), "never was", 10).unwrap();
    assert!(
        answer.hits.is_empty(),
        "an untracked file must not be searchable - the index reads git, not the directory"
    );
}

// ---- requirement: a non-git directory is refused, not guessed at ----

#[test]
fn a_directory_without_git_is_refused_not_silently_empty() {
    let dir = tempfile::tempdir().unwrap();
    // no `git init` here at all
    let mut store = Store::in_memory().unwrap();
    let err = build_full(&mut store, dir.path()).unwrap_err();
    assert!(
        matches!(err, CodeIndexError::NotAGitRepo(_)),
        "expected a named NotAGitRepo refusal, got: {err}"
    );
    assert_eq!(store.file_count().unwrap(), 0, "a refused build must write nothing");
}

#[test]
fn refresh_against_a_non_git_directory_is_also_refused() {
    let repo = TestRepo::init();
    repo.write("a.txt", "hi");
    repo.commit("initial");
    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    // move the "repository" conceptually: point refresh at a plain temp
    // dir instead, simulating a store whose repo vanished.
    let not_a_repo = tempfile::tempdir().unwrap();
    let err = refresh(&mut store, not_a_repo.path()).unwrap_err();
    assert!(matches!(err, CodeIndexError::NotAGitRepo(_)));
}

#[test]
fn refresh_before_any_build_full_is_refused_with_a_named_error() {
    let repo = TestRepo::init();
    repo.write("a.txt", "hi");
    repo.commit("initial");
    let mut store = Store::in_memory().unwrap();
    let err = refresh(&mut store, repo.path()).unwrap_err();
    assert!(matches!(err, CodeIndexError::NotIndexed));
}

// ---- requirement 3: cheap refresh, per-file, never a forced full reindex

#[test]
fn refresh_with_no_new_commits_is_a_true_no_op() {
    let repo = TestRepo::init();
    repo.write("a.txt", "content");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    let build = build_full(&mut store, repo.path()).unwrap();

    let stats = refresh(&mut store, repo.path()).unwrap();
    assert!(stats.no_op);
    assert_eq!(stats.files_changed, 0);
    assert_eq!(stats.previous_commit, build.commit);
    assert_eq!(stats.new_commit, build.commit);
}

#[test]
fn a_refresh_after_changing_one_file_only_rereads_that_file() {
    let repo = TestRepo::init();
    repo.write("a.txt", "original a");
    repo.write("b.txt", "original b");
    repo.write("c.txt", "original c");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    repo.write("b.txt", "CHANGED b");
    repo.commit("change b only");

    let stats = refresh(&mut store, repo.path()).unwrap();
    assert!(!stats.no_op);
    assert_eq!(stats.files_changed, 1, "only b.txt actually changed content");
    assert_eq!(stats.files_deleted, 0);

    // a.txt and c.txt must still read exactly as they were - proof that
    // refresh did not blindly rebuild everything
    let a = search(&store, repo.path(), "original a", 10).unwrap();
    assert_eq!(a.hits.len(), 1);
    let c = search(&store, repo.path(), "original c", 10).unwrap();
    assert_eq!(c.hits.len(), 1);
    let b_old = search(&store, repo.path(), "original b", 10).unwrap();
    assert!(b_old.hits.is_empty(), "the stale content of b.txt must be gone after refresh");
    let b_new = search(&store, repo.path(), "CHANGED b", 10).unwrap();
    assert_eq!(b_new.hits.len(), 1);
}

#[test]
fn refresh_picks_up_a_newly_added_file() {
    let repo = TestRepo::init();
    repo.write("a.txt", "first");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();
    assert_eq!(store.file_count().unwrap(), 1);

    repo.write("new.txt", "brand new file content");
    repo.commit("add new file");
    let stats = refresh(&mut store, repo.path()).unwrap();

    assert_eq!(stats.files_changed, 1);
    assert_eq!(store.file_count().unwrap(), 2);
    let hit = search(&store, repo.path(), "brand new", 10).unwrap();
    assert_eq!(hit.hits.len(), 1);
}

#[test]
fn refresh_removes_a_deleted_file_from_the_index() {
    let repo = TestRepo::init();
    repo.write("a.txt", "keep me");
    repo.write("gone.txt", "delete me");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();
    assert_eq!(store.file_count().unwrap(), 2);

    repo.remove("gone.txt");
    repo.commit("remove gone.txt");
    let stats = refresh(&mut store, repo.path()).unwrap();

    assert_eq!(stats.files_deleted, 1);
    assert_eq!(store.file_count().unwrap(), 1);
    let hit = search(&store, repo.path(), "delete me", 10).unwrap();
    assert!(hit.hits.is_empty());
}

#[test]
fn refresh_follows_a_renamed_file_to_its_new_path() {
    // git's own diff reports a high-similarity move as one R(ename)
    // record, not a delete+add pair - this exercises that branch of
    // gitutil::changed_paths / refresh so it is not dead, untested code.
    let repo = TestRepo::init();
    repo.write("old_name.txt", "identical content that survives the move");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();
    assert_eq!(store.file_count().unwrap(), 1);

    let out = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["mv", "old_name.txt", "new_name.txt"])
        .output()
        .unwrap();
    assert!(out.status.success(), "git mv failed: {}", String::from_utf8_lossy(&out.stderr));
    repo.commit("rename old_name.txt to new_name.txt");

    let stats = refresh(&mut store, repo.path()).unwrap();
    assert_eq!(stats.files_changed, 1, "the rename counts as one changed path");
    assert_eq!(store.file_count().unwrap(), 1, "still exactly one file, not two");

    let old = search(&store, repo.path(), "identical content", 10).unwrap();
    assert_eq!(old.hits.len(), 1);
    assert_eq!(old.hits[0].path, "new_name.txt", "found only under its new path");
}

#[test]
fn refresh_updates_the_indexed_commit_even_when_nothing_changed_files_wise() {
    // An empty commit (allowed with --allow-empty) moves HEAD but
    // changes no file - refresh must still record the new commit, not
    // silently leave the index pointing at the old one.
    let repo = TestRepo::init();
    repo.write("a.txt", "content");
    let first = repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let out = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["commit", "--quiet", "--allow-empty", "-m", "empty"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let second = gitutil::head_commit(repo.path()).unwrap();
    assert_ne!(first, second);

    let stats = refresh(&mut store, repo.path()).unwrap();
    assert!(!stats.no_op);
    assert_eq!(stats.files_changed, 0);
    assert_eq!(store.indexed_commit().unwrap(), Some(second));
}

// ---- binary files are archived as "not chunked", never as garbage ---

#[test]
fn a_binary_file_is_skipped_not_chunked_into_garbage() {
    let repo = TestRepo::init();
    repo.write_bytes("image.bin", &[0u8, 1, 2, 3, 0, 255, 254]);
    repo.write("readme.txt", "plain text file");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    let stats = build_full(&mut store, repo.path()).unwrap();

    assert_eq!(stats.files_skipped_binary, 1);
    assert_eq!(stats.files_indexed, 1);
    assert_eq!(store.file_count().unwrap(), 1);
}
