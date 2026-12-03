use super::*;

#[test]
fn a_stranded_file_that_cannot_be_read_is_said_not_taken_for_none() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert_eq!(drain_refusals_line(&db), None, "no file at all is silent");
    std::fs::create_dir(crate::drain::stranded_path(&db)).unwrap();
    let said = drain_refusals_line(&db).expect("a file that cannot be read is not silence");
    assert!(said.starts_with("drain: could not be checked"), "{said}");
}

#[test]
fn calls_let_through_on_the_owners_words_say_when_the_memory_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-memory.db");
    let lines = owner_asked_lines(&missing, serve::time::now_unix());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("could not be checked"), "{lines:?}");
}

/// A memory whose event table is gone: the file opens, every read of the log fails.
fn a_memory_whose_log_cannot_be_read(dir: &Path) -> PathBuf {
    let db = dir.join("thor.db");
    crate::install::ensure_store(&db).unwrap();
    let mut store = EventStore::open_existing(&db).unwrap();
    store.conn_mut().execute_batch("DROP TABLE event").unwrap();
    db
}

/// A line that reads the live items must say it could not check, never print the answer for an
/// empty memory ("all 0 rules have a falsifier", no notes, nothing wrong).
#[test]
fn the_lines_that_read_the_live_items_say_could_not_be_checked_when_the_log_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_whose_log_cannot_be_read(dir.path());
    let said = [
        ("owner queue", owner_queue_line(&db).unwrap()),
        ("open points", open_points_line(&db, false).unwrap()),
        ("answer guard", answer_guard_line(&db).unwrap()),
        ("secrets in notes", secrets_in_notes_line(&db).unwrap()),
        ("falsifiers", falsifier_line(&db)),
        ("provable rules", proof_line(&db, false)),
        ("dead moments", dead_moment_bindings_line(&db)),
        ("project keys", orphan_projects_line(&db, None)),
        ("working copies", working_copy_lines(&db).join("\n")),
        ("standing rules overflow", standing_rules_overflow_lines(&db, false).join("\n")),
        ("pinned block", pinned_block_lines(&db).join("\n")),
        ("projects without a folder", folderless_note(&db).unwrap()),
    ];
    for (label, line) in said {
        assert!(line.contains("could not be checked") || line.contains("not checked"), "{label}: {line}");
    }
}
