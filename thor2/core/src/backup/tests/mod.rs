use super::*;
use crate::test_support::git as sandbox;
use std::io::Cursor;

mod console_window;
mod export_and_restore;
mod media_gate;
mod nas_remote;
mod remote_limits;
mod run_lock;
mod time_limits;
mod upstream;

fn seed(store: &mut EventStore) -> Vec<String> {
    let a = store.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first body").unwrap();
    let b = store.append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&a.this_hash), "second body").unwrap();
    store.append_event("s", "l", "act", EventKind::FactCreated, "e2", None, "other entity").unwrap();
    vec![a.this_hash, b.this_hash]
}

// ---------------------------------------------- segments

/// A store whose export is a few hundred KB, big enough to need several
/// segments at the tiny segment size the tests use.
fn big_store(events: usize) -> EventStore {
    let mut store = EventStore::in_memory().unwrap();
    let body = "x".repeat(900);
    for i in 0..events {
        store
            .append_event("s", "l", "act", EventKind::FactCreated, &format!("e{i}"), None, &body)
            .unwrap();
    }
    store
}

// ---------------------------------------------- real-git fixture tests
//
// Everything below runs the real `git` binary against a throwaway bare
// remote plus a working clone - the only way to prove the catch-up push
// against the actual failure shape it exists to heal: a commit
// that landed locally while a push to origin failed.

/// Run `git <args>` in `dir`, panicking with stdout+stderr on failure -
/// test fixture plumbing only. Production code never panics on a failed
/// git call; see `git` above, which turns failure into an `Err`.
fn git_ok(dir: &Path, args: &[&str]) {
    sandbox::run(dir, args);
}

/// A `git` command in the sandbox, for the tests that read its output.
fn git_output(dir: &Path, args: &[&str]) -> std::process::Output {
    sandbox::output(dir, args)
}

/// Clone `remote` into `work`, with the sandbox's settings written into the clone.
fn clone_isolated(remote: &Path, work: &Path) {
    let out = sandbox::command().args(["clone", remote.to_str().unwrap(), work.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "clone failed: {}", String::from_utf8_lossy(&out.stderr));
    sandbox::isolate(work);
}

/// A bare remote plus a working clone tracking it on `main`, with one
/// initial (empty) commit already pushed so `origin/main` exists - the
/// smallest fixture every test below builds on.
struct GitFixture {
    _dir: tempfile::TempDir,
    remote: std::path::PathBuf,
    work: std::path::PathBuf,
}

fn make_git_fixture() -> GitFixture {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("remote.git");
    let work = dir.path().join("work");
    git_ok(dir.path(), &["init", "--bare", remote.to_str().unwrap()]);
    sandbox::isolate(&remote);
    clone_isolated(&remote, &work);
    git_ok(&work, &["checkout", "-b", "main"]);
    git_ok(&work, &["commit", "--allow-empty", "-m", "initial"]);
    git_ok(&work, &["push", "-u", "origin", "main"]);
    GitFixture { _dir: dir, remote, work }
}
