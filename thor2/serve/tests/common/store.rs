//! A new store in a folder of its own, with sidecar files written beside it.

use std::path::PathBuf;

/// A new store in a folder of its own, with each `(file name, text)` of `files` written beside it.
pub fn store_with(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    (dir, db)
}
