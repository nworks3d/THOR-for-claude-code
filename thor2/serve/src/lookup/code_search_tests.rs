#![cfg(test)]

use super::*;
use std::fs;
use thor_core::test_support::git;

/// A throwaway git repository under a tempdir, made in the git test sandbox.
struct TestRepo {
    dir: tempfile::TempDir,
}

impl TestRepo {
    fn init() -> Self {
        let dir = tempfile::tempdir().unwrap();
        git::init(dir.path());
        git::isolate(dir.path());
        TestRepo { dir }
    }

    fn write(&self, rel_path: &str, content: &str) {
        fs::write(self.dir.path().join(rel_path), content).unwrap();
    }

    fn commit(&self, message: &str) -> String {
        git::run(self.dir.path(), &["add", "-A"]);
        git::run(self.dir.path(), &["commit", "--quiet", "-m", message]);
        git::run(self.dir.path(), &["rev-parse", "HEAD"])
    }

    fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

#[test]
fn search_code_finds_a_hit_with_its_commit() {
    let repo = TestRepo::init();
    repo.write("greeter.rs", "fn greet() -> &'static str { \"hello from the fixture\" }");
    let commit = repo.commit("initial");

    let index_dir = tempfile::tempdir().unwrap();
    let index_db = index_dir.path().join("index.db");
    {
        let mut store = codeindex::Store::open(&index_db).unwrap();
        codeindex::build_full(&mut store, repo.path()).unwrap();
    }

    let answer = search_code(&index_db, repo.path(), "hello from the fixture", 10).unwrap();
    assert_eq!(answer.hits.len(), 1);
    assert_eq!(answer.hits[0].path, "greeter.rs");
    assert_eq!(answer.hits[0].commit_id, commit);
    assert_eq!(answer.provenance.indexed_commit, commit);
    assert_eq!(answer.provenance.current_commit, Ok(commit));
    assert_eq!(answer.provenance.files_differ, Some(0));
}

#[test]
fn search_code_over_an_unbuilt_index_is_a_named_error_not_a_panic() {
    let repo = TestRepo::init();
    repo.write("a.txt", "content");
    repo.commit("initial");
    let index_dir = tempfile::tempdir().unwrap();
    let index_db = index_dir.path().join("index.db");
    // deliberately never built
    let err = search_code(&index_db, repo.path(), "content", 10).unwrap_err();
    assert!(!err.is_empty(), "a lookup, not an injection surface, must report the error plainly");
}

#[test]
fn code_index_status_reports_drift_after_a_new_commit() {
    let repo = TestRepo::init();
    repo.write("a.txt", "version one");
    let first = repo.commit("v1");

    let index_dir = tempfile::tempdir().unwrap();
    let index_db = index_dir.path().join("index.db");
    {
        let mut store = codeindex::Store::open(&index_db).unwrap();
        codeindex::build_full(&mut store, repo.path()).unwrap();
    }

    repo.write("a.txt", "version two");
    let second = repo.commit("v2");

    let status = code_index_status(&index_db, repo.path()).unwrap();
    assert_eq!(status.indexed_commit, first);
    assert_eq!(status.current_commit, Ok(second));
    assert_eq!(status.files_differ, Some(1));
}

#[test]
fn an_uncommitted_change_is_counted_in_the_answers_provenance() {
    let repo = TestRepo::init();
    repo.write("a.txt", "version one");
    repo.commit("v1");
    let index_dir = tempfile::tempdir().unwrap();
    let index_db = index_dir.path().join("index.db");
    {
        let mut store = codeindex::Store::open(&index_db).unwrap();
        codeindex::build_full(&mut store, repo.path()).unwrap();
    }
    let clean = search_code(&index_db, repo.path(), "version", 10).unwrap();
    assert_eq!(clean.provenance.uncommitted_changed, Some(0));

    repo.write("a.txt", "version two, not committed");
    let dirty = search_code(&index_db, repo.path(), "version", 10).unwrap();
    assert_eq!(dirty.provenance.uncommitted_changed, Some(1), "the edit is in the working copy only");
}
