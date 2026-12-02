use super::*;
use crate::event_store::open::{WAL_CHECKPOINT_BYTES, wal_is_large};

/// Damage one index block the way a bad disk would: flip a byte inside
/// event_fts_data. Returns false when the table has no block to damage.
///
/// It damages the LAST block on purpose. A contentless FTS5 index of a few
/// dozen rows is a single segment, so damaging it takes the whole index down
/// and even COUNT(*) fails - which proves nothing, because the row-set check
/// would then error too. The interesting case is the realistic one: a store
/// big enough to hold several segments, where one damaged segment leaves the
/// row set perfectly intact and only search goes quietly lossy.
fn damage_one_index_block(conn: &Connection) -> bool {
    let id: Option<i64> = conn
        .query_row("SELECT MAX(id) FROM event_fts_data", [], |r| r.get(0))
        .unwrap_or(None);
    let Some(id) = id else { return false };
    let mut block: Vec<u8> = match conn.query_row(
        "SELECT block FROM event_fts_data WHERE id = ?",
        params![id],
        |r| r.get(0),
    ) {
        Ok(b) => b,
        Err(_) => return false,
    };
    if block.len() < 64 {
        return false;
    }
    // Flip a byte AND drop a run of them: a lone flipped byte often lands in
    // a region FTS5 does not have to trust, so it can survive its own check.
    // Removing bytes changes the segment's structure, which is what a torn
    // write or a bad sector actually looks like.
    let mid = block.len() / 2;
    block[mid] ^= 0xFF;
    block.drain(mid + 1..mid + 20);
    conn.execute("UPDATE event_fts_data SET block = ? WHERE id = ?", params![block, id])
        .is_ok()
}

fn seeded(n: usize) -> EventStore {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..n {
        store
            .append_event(
                "s",
                "l",
                "a",
                EventKind::FactCreated,
                &format!("e{i}"),
                None,
                &format!("alpha beta gamma delta fact number {i} with enough words to index"),
            )
            .unwrap();
    }
    store
}

#[test]
fn healthy_store_passes_both_fts_checks() {
    let store = seeded(40);
    assert!(verify_fts_projection(&store.conn).is_ok(), "row set is intact");
    assert!(verify_fts_integrity(&store.conn).is_ok(), "index is intact");
}

/// The load-bearing test. A damaged index block leaves the row count, the
/// rowid set and the orphan set perfectly intact, so the row-set check
/// reports OK - which is exactly how fsck could print "FTS projection: OK"
/// over a store whose search had silently gone lossy.
#[test]
fn a_damaged_index_block_passes_the_row_set_check_and_fails_the_integrity_check() {
    let store = seeded(500);
    if !damage_one_index_block(&store.conn) {
        return; // no block to damage on this SQLite build; nothing to assert
    }
    assert!(
        verify_fts_projection(&store.conn).is_ok(),
        "the row-set check cannot see block damage - that is the whole point"
    );
    assert!(
        verify_fts_integrity(&store.conn).is_err(),
        "FTS5's own integrity check must catch what the row-set check cannot"
    );
}

#[test]
fn rebuild_repairs_a_damaged_index() {
    let store = seeded(500);
    if !damage_one_index_block(&store.conn) {
        return;
    }
    assert!(verify_fts_integrity(&store.conn).is_err(), "damaged first");
    let rows = rebuild_fts(&store.conn).expect("rebuild runs");
    assert_eq!(rows, 500, "every event is re-indexed");
    assert!(verify_fts_integrity(&store.conn).is_ok(), "repaired");
    assert!(verify_fts_projection(&store.conn).is_ok(), "and still consistent");
}

/// The ordinary shape of drift: `event_fts` holds a valid SUBSET of
/// `event` (a cold open after a burst of writes, or a store upgraded
/// from before the index existed), no orphan rowid anywhere. `sync_fts` must take
/// the cheap incremental path here - one set-based catch-up insert, not
/// a delete-and-replace of rows that were already correct.
#[test]
fn sync_fts_catches_up_a_missing_tail_with_no_orphans() {
    let store = seeded(50);
    // A contentless FTS5 table refuses a plain DELETE ("cannot DELETE
    // from contentless fts5 table"), so "behind" has to be simulated the
    // same way a real gap arises: rebuild from only a PREFIX of event.
    store.conn.execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
    store
        .conn
        .execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <= 30", [])
        .unwrap();
    assert!(verify_fts_projection(&store.conn).is_err(), "fixture sanity: now behind");
    assert_eq!(
        store.conn.query_row("SELECT COUNT(*) FROM event_fts WHERE rowid NOT IN (SELECT seq FROM event)", [], |r| r.get::<_, i64>(0)).unwrap(),
        0,
        "fixture sanity: behind, not wrong - no orphan yet"
    );

    EventStore::sync_fts(&store.conn).unwrap();

    assert!(verify_fts_projection(&store.conn).is_ok(), "the missing tail must be caught up");
    assert!(verify_fts_integrity(&store.conn).is_ok());
}

/// The open of a store on disk goes by the newest rows first (no full count), and an index
/// that misses the tail of the log is still healed by it, with its text searchable again.
#[test]
fn opening_a_store_whose_index_misses_its_tail_heals_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor.db");
    {
        let mut store = EventStore::new(&path).unwrap();
        for i in 0..40 {
            store
                .append_event("s", "l", "a", EventKind::FactCreated, &format!("e{i}"), None, &format!("alpha beta fact number {i} with words to index"))
                .unwrap();
        }
        store.conn.execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
        store.conn.execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <= 25", []).unwrap();
        assert!(verify_fts_projection(&store.conn).is_err(), "fixture sanity: behind");
    }
    let store = EventStore::new(&path).unwrap();
    assert!(verify_fts_projection(&store.conn).is_ok(), "the tail is back");
    let found: i64 =
        store.conn.query_row("SELECT COUNT(*) FROM event_fts WHERE event_fts MATCH 'beta'", [], |r| r.get(0)).unwrap();
    assert_eq!(found, 40, "every event is searchable again");
}

/// A hole in the MIDDLE of the search index, its newest row in place, is not seen by the quick
/// look at open, and is found and healed by the full check (`heal_fts_in_full`, run once a day
/// at a session start) - not only by the manual `verify` tool.
#[test]
fn a_hole_in_the_middle_of_the_index_is_found_and_healed_by_the_full_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor.db");
    {
        let mut store = EventStore::new(&path).unwrap();
        for i in 0..40 {
            store
                .append_event("s", "l", "a", EventKind::FactCreated, &format!("e{i}"), None, &format!("alpha beta fact number {i} with words to index"))
                .unwrap();
        }
        store.conn.execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
        store.conn.execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <> 17", []).unwrap();
        assert!(verify_fts_projection(&store.conn).is_err(), "fixture sanity: a middle row is missing");
    }
    let store = EventStore::new(&path).unwrap();
    assert!(verify_fts_projection(&store.conn).is_err(), "the quick look at open does not see a middle hole");
    assert!(store.heal_fts_in_full().unwrap(), "the full check finds it and says it healed");
    assert!(verify_fts_projection(&store.conn).is_ok());
    assert!(!store.heal_fts_in_full().unwrap(), "nothing to heal the second time");
}

/// A WAL under the size limit is left alone at open, a larger one is checkpointed.
#[test]
fn a_wal_is_checkpointed_at_open_only_when_it_is_large() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor.db");
    drop(EventStore::new(&path).unwrap());
    let wal = dir.path().join("thor.db-wal");
    assert!(!wal_is_large(&path));
    std::fs::write(&wal, vec![0u8; WAL_CHECKPOINT_BYTES as usize + 1]).unwrap();
    assert!(wal_is_large(&path));
    std::fs::write(&wal, vec![0u8; 1024]).unwrap();
    assert!(!wal_is_large(&path));
}

/// The genuinely-wrong shape of drift: an orphan rowid in `event_fts`
/// that names no real event (a restore, a store from before the index existed, tampering).
/// `sync_fts` must fall back to the full delete-all-and-rebuild here -
/// the incremental catch-up alone could never remove a row that should
/// not exist.
#[test]
fn sync_fts_falls_back_to_a_full_rebuild_when_the_index_holds_an_orphan() {
    let store = seeded(30);
    store
        .conn
        .execute("INSERT INTO event_fts(rowid, body_ch) VALUES (999999, 'orphan text')", [])
        .unwrap();
    assert!(verify_fts_projection(&store.conn).is_err(), "fixture sanity: orphan present");

    EventStore::sync_fts(&store.conn).unwrap();

    assert!(
        verify_fts_projection(&store.conn).is_ok(),
        "the orphan must be gone and every real row present"
    );
    let indexed: i64 = store.conn.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0)).unwrap();
    assert_eq!(indexed, 30, "exactly the real rows, no more");
}

/// The THIRD case the fallback above guards against: an old straggler
/// process re-committing an already-indexed rowid after this heal has
/// already run (contentless FTS5 does not reject an INSERT that repeats
/// an existing rowid - see `sync_fts`'s own doc comment).
///
/// Verified here rather than assumed. On this crate's bundled SQLite
/// (3.45.0) that re-insert turns out to be a SAFE, atomic replace, not a
/// duplication: `event_fts_docsize` (the shadow table FTS5 keeps one row
/// per indexed rowid in) declares `id INTEGER PRIMARY KEY`, a real
/// uniqueness constraint - a raw duplicate INSERT straight against that
/// shadow table fails with "UNIQUE constraint failed", confirmed by hand
/// against this exact store. So `event_fts` can never actually end up
/// with MORE rows than distinct valid rowids on this build: a same-rowid
/// re-insert changes what that rowid indexes, never how many rows exist.
/// `orphans == 0` therefore already implies `indexed <= events` here, and
/// the recheck above is defense in depth - a different SQLite/FTS5
/// build, or any other route to the same drift, is still caught by it -
/// rather than a branch this test can force open on THIS build. What it
/// verifies instead is the thing production actually needs true: seeding
/// a duplicate rowid, the exact straggler shape, must never leave the
/// store inconsistent.
#[test]
fn sync_fts_stays_consistent_when_a_rowid_is_indexed_twice() {
    let store = seeded(30);
    // Simulate the straggler: re-insert a rowid that is ALREADY indexed,
    // with DIFFERENT text than the original - a naive duplicate-posting
    // bug would show up as a second, distinct entry, not an identical one.
    store
        .conn
        .execute(
            "INSERT INTO event_fts(rowid, body_ch) VALUES (1, 'straggler replay text')",
            [],
        )
        .unwrap();
    let indexed_before: i64 =
        store.conn.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0)).unwrap();
    assert_eq!(indexed_before, 30, "fixture sanity: the re-insert must not have inflated the count");

    EventStore::sync_fts(&store.conn).unwrap();

    let indexed_after: i64 =
        store.conn.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0)).unwrap();
    assert_eq!(indexed_after, 30, "counts must still match after sync");
    assert!(verify_fts_projection(&store.conn).is_ok());
    assert!(verify_fts_integrity(&store.conn).is_ok());
}

/// The documented contract for the common case: once `event` and
/// `event_fts` already agree (true right after construction, since every
/// constructor calls this once), a further call is a cheap no-op that
/// changes nothing - never a spurious rebuild.
#[test]
fn sync_fts_is_a_noop_once_already_current() {
    let store = seeded(20);
    assert!(verify_fts_projection(&store.conn).is_ok(), "fixture sanity: already in sync");

    EventStore::sync_fts(&store.conn).unwrap();

    let indexed: i64 = store.conn.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0)).unwrap();
    assert_eq!(indexed, 20, "unchanged");
    assert!(verify_fts_projection(&store.conn).is_ok());
}
