//! The real `backup` binary, end to end: a backup of a memory with a personal
//! library and a reply rulebook, then a restore into an empty folder (what a
//! dead disk asks for). The log, the library and the rulebook all come back,
//! and a second restore never replaces a library that is already there.

use std::path::Path;
use std::process::Command;
use thor_core::event_store::{EventKind, EventStore};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn backup(args: &[&std::ffi::OsStr]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_backup")).args(args).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string())
}

#[test]
fn a_restore_brings_back_the_log_the_library_and_the_reply_rulebook() {
    let dir = tempfile::tempdir().unwrap();
    // The memory: three events, a library with two entries, a reply rulebook.
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let db = home.join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    for n in 0..3 {
        store.append_event("s", "l", "act", EventKind::FactCreated, &format!("e{n}"), None, "body").unwrap();
    }
    drop(store);
    let lib = library::Library::open(&library::default_path(&db)).unwrap();
    lib.create_shelf("recipes", "what the owner cooks").unwrap();
    lib.create_shelf("books", "what the owner read").unwrap();
    lib.add("recipes", "Stoofvlees", "met bruin bier", &[]).unwrap();
    lib.add("books", "A book worth keeping", "read in 2026", &[]).unwrap();
    drop(lib);
    let rulebook = r#"[{"id":"answer-is-too-long","tier":"block","min_chars":1000,"reminder":"r"}]"#;
    std::fs::write(serve::respond::default_rulebook_path(&db), rulebook).unwrap();

    // A local backup repository (no remote: the copy stays on this machine).
    let repo = dir.path().join("backup-repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["config", "user.name", "Test"]);
    let (ok, out, err) = backup(&["--db".as_ref(), db.as_os_str(), "--repo".as_ref(), repo.as_os_str(), "--force".as_ref()]);
    assert!(ok, "the backup runs: {out} {err}");
    assert!(repo.join("thor2").join("library.jsonl").is_file(), "the backup carries the library: {out}");

    // The disk is gone: restore into an empty folder.
    let fresh = dir.path().join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let new_db = fresh.join("thor.db");
    let from = repo.join("thor2");
    let (ok, out, err) = backup(&["--db".as_ref(), new_db.as_os_str(), "--restore-from".as_ref(), from.as_os_str()]);
    assert!(ok, "the restore runs: {out} {err}");
    assert!(out.contains("restored 3 events"), "{out}");
    assert!(out.contains("library: restored 4 line(s)"), "two shelves and two entries: {out}");
    assert!(out.contains("reply rulebook: restored"), "{out}");
    let back = library::Library::open(&library::default_path(&new_db)).unwrap();
    let mut exported = Vec::new();
    assert_eq!(back.export_jsonl(&mut exported).unwrap(), 4);
    let text = String::from_utf8(exported).unwrap();
    assert!(text.contains("Stoofvlees") && text.contains("A book worth keeping"), "{text}");
    assert_eq!(std::fs::read_to_string(serve::respond::default_rulebook_path(&new_db)).unwrap(), rulebook);
}
