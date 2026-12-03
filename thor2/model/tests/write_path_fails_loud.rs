//! A write must never fail silently, tested against the real compiled binary: `model declare`
//! against a broken store or with a refused item exits non-zero with a message on stderr and
//! appends nothing. The read boundary of the same broken store fails open, in
//! `serve/tests/hook_fails_open.rs`.

use std::process::Command;
use thor_core::event_store::EventStore;

#[test]
fn declare_against_a_corrupt_store_fails_loudly_not_silently() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("corrupt.db");
    std::fs::write(&db_path, b"this is not a sqlite database, just garbage bytes").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_model"))
        .arg("--db")
        .arg(&db_path)
        .arg("declare")
        .args(["--id", "x1", "--kind", "rule", "--text", "never force-push to main"])
        .arg("--always")
        .output()
        .expect("failed to run the model binary");

    assert_ne!(out.status.code(), Some(0), "a write against a broken store must not exit 0");
    assert!(!out.stderr.is_empty(), "a broken write must say something on stderr, never stay silent");
    assert!(out.stdout.is_empty(), "nothing was written, so there is nothing to confirm on stdout");
}

#[test]
fn declare_of_a_refused_item_fails_loudly_and_writes_nothing() {
    // Run through the real binary, not only the library's gate tests, so the CLI's own
    // exit-code and stderr contract is what is pinned.
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("fine.db");
    drop(EventStore::new(&db_path).unwrap());

    let out = Command::new(env!("CARGO_BIN_EXE_model"))
        .arg("--db")
        .arg(&db_path)
        .arg("declare")
        .args(["--id", "x2", "--kind", "rule", "--text", "no binding at all"])
        // deliberately no --moment / --target / --always: ground 1
        .output()
        .expect("failed to run the model binary");

    assert_eq!(out.status.code(), Some(1), "a refused declare must exit 1, not 0");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("refused"), "stderr must say it was refused, got: {stderr}");

    let store = EventStore::open_existing(&db_path).unwrap();
    assert!(store.get_all_events().unwrap().is_empty(), "nothing may have been written for a refused item");
}
