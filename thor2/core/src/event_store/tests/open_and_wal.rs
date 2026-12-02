use super::*;
use crate::event_store::open::WAL_SIZE_LIMIT_BYTES;

/// A resolve of a diverged item deletes heads and adds none: the newest
/// seq stays, the fingerprint must still move.
#[test]
fn the_heads_fingerprint_moves_when_a_head_is_deleted_without_a_new_one() {
    let mut store = EventStore::in_memory().unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, "P:old", None, "old").unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, "P:new", None, "new").unwrap();
    let before = store.projected_heads_fingerprint().unwrap();
    store.conn.execute("DELETE FROM head_state WHERE entity_id = 'P:old'", []).unwrap();
    let after = store.projected_heads_fingerprint().unwrap();
    assert_eq!(before.0, after.0, "the newest head seq did not move");
    assert_ne!(before, after, "the fingerprint must");
}

/// The cache key is asked a few hundred times by the weekly check: it must move with every
/// append and must never walk the table (a row count did, 25 ms on a 340,000 event log).
#[test]
fn the_cache_fingerprint_moves_with_each_append_and_reads_no_rows() {
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(store.cache_fingerprint().unwrap(), 0);
    store.append_event("s", "l", "t", EventKind::FactCreated, "P:a", None, "a").unwrap();
    let one = store.cache_fingerprint().unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, "P:b", None, "b").unwrap();
    let two = store.cache_fingerprint().unwrap();
    assert!(one > 0 && two > one, "{one} then {two}");
    let plan: Vec<String> = store
        .conn
        .prepare("EXPLAIN QUERY PLAN SELECT COALESCE(MAX(seq), 0) FROM event")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(plan.iter().all(|step| !step.starts_with("SCAN")), "the key must not scan the table: {plan:?}");
}

/// Both file-backed constructors must cap how large the WAL is allowed
/// to stay after a checkpoint reclaims it - `journal_size_limit` is a
/// per-connection setting SQLite does not persist to the database file,
/// so it has to be set again on every open, not just the one that
/// created the store.
#[test]
fn new_and_open_existing_both_cap_the_wal_journal_size() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("cap.db");
    let expect_cap = |conn: &Connection, who: &str| {
        let limit: i64 = conn.query_row("PRAGMA journal_size_limit", [], |r| r.get(0)).unwrap();
        assert_eq!(limit, WAL_SIZE_LIMIT_BYTES as i64, "{who} must set the journal_size_limit cap");
    };

    let store = EventStore::new(&db_path).unwrap();
    expect_cap(&store.conn, "new()");
    drop(store);

    let store = EventStore::open_existing(&db_path).unwrap();
    expect_cap(&store.conn, "open_existing()");
}

/// Every file in `dir`, by name, with its full contents.
fn dir_snapshot(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect()
}

/// A read-only SQLite connection to a closed
/// WAL-mode store creates `-wal` and `-shm` beside it and leaves them there,
/// so a caller that promised to change nothing in the store's directory
/// still changed it. The directory also carries a space and a `#`, the two
/// characters a hand-built URI most often gets wrong.
#[test]
fn a_read_only_open_of_a_closed_store_changes_nothing_in_its_directory() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("a store #1");
    std::fs::create_dir(&sub).unwrap();
    let db_path = sub.join("ro.db");
    let mut store = EventStore::new(&db_path).unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, "P:a", None, "a v1").unwrap();
    drop(store);
    let before = dir_snapshot(&sub);
    assert_eq!(before.len(), 1, "fixture sanity: a closed store is one file: {:?}", before.keys());

    let mut ro = EventStore::open_read_only(&db_path).unwrap();
    assert_eq!(ro.get_next_seq().unwrap(), 2, "the read must see what was written");
    assert!(
        ro.append_event("s", "l", "t", EventKind::FactCreated, "P:b", None, "b v1").is_err(),
        "a read-only store must refuse an append rather than take it"
    );
    drop(ro);

    assert_eq!(dir_snapshot(&sub), before, "the store's directory must be byte-identical after a read-only open");
}

/// With a live writer (a `-wal` on disk) the read goes through the WAL, so
/// it sees what is committed there but not yet in the main file, and it
/// leaves the main file and the WAL exactly as they were.
#[test]
fn a_read_only_open_beside_a_live_writer_sees_the_wal_and_changes_neither_file() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("live.db");
    let mut writer = EventStore::new(&db_path).unwrap();
    writer.conn.execute_batch("PRAGMA wal_autocheckpoint = 0").unwrap();
    writer.append_event("s", "l", "t", EventKind::FactCreated, "P:a", None, "a v1").unwrap();
    let main_before = std::fs::read(&db_path).unwrap();
    let wal_path = dir.path().join("live.db-wal");
    let wal_before = std::fs::read(&wal_path).unwrap();

    let ro = EventStore::open_read_only(&db_path).unwrap();
    assert_eq!(ro.get_next_seq().unwrap(), 2, "the committed event lives in the WAL and must be seen");
    drop(ro);

    assert_eq!(std::fs::read(&db_path).unwrap(), main_before, "the main file must not change");
    assert_eq!(std::fs::read(&wal_path).unwrap(), wal_before, "the WAL must not change");
    drop(writer);
}

#[test]
fn a_read_only_open_never_creates_a_store() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("missing.db");
    assert!(EventStore::open_read_only(&db_path).is_err());
    assert!(!db_path.exists(), "a read-only open must never create the file");
}
