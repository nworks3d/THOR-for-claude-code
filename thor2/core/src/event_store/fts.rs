use super::*;

/// Assert the FTS recall projection matches the log: same row count AND the same
/// rowid set as event.seq. This is the fsck-side half of the "projection written
/// in the append tx" contract. A contentless FTS5 index stores no column text to
/// read back, so per-row CONTENT is not independently compared here; content
/// cannot drift from the code path anyway, because each FTS row is written in the
/// same transaction as its event and body_ch is append-only (any body_ch edit is
/// already caught by the hash chain in verify_chain_integrity). This row-set
/// check catches a missing, extra, or orphan index entry (a store from before the index existed, an
/// aborted backfill, or external tampering of event_fts).
pub fn verify_fts_projection(conn: &Connection) -> Result<(), String> {
    let db_err = |e: rusqlite::Error| format!("FTS projection check could not run: {}", e);
    let events: i64 = conn
        .query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))
        .map_err(db_err)?;
    let indexed: i64 = conn
        .query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0))
        .map_err(db_err)?;
    if events != indexed {
        return Err(format!(
            "FTS index has {} rows but the log has {} (projection drift)",
            indexed, events
        ));
    }
    let missing: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM event WHERE seq NOT IN (SELECT rowid FROM event_fts)",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if missing > 0 {
        return Err(format!("{} event rows are missing from the FTS index", missing));
    }
    let orphan: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM event_fts WHERE rowid NOT IN (SELECT seq FROM event)",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if orphan > 0 {
        return Err(format!(
            "{} FTS entries point at a non-existent event seq",
            orphan
        ));
    }
    Ok(())
}

/// Ask FTS5 to verify its own inverted index, which the row-set check above
/// cannot do. The two are complements, not alternatives: verify_fts_projection
/// catches a missing, extra or orphan ROW, this catches a row that is present
/// but whose index blocks are damaged.
///
/// Why it matters: a corrupted segment inside event_fts_data leaves the row
/// count, the rowid set and the orphan set all perfectly intact, so the check
/// above reports OK - while MATCH silently returns FEWER rows, with no error.
/// With this crate's bundled SQLite, 500 events and one damaged block dropped
/// recall to 259 of 500 while the row-set check passed. Nothing in THOR
/// can cause that (each FTS row is written in the append transaction, under WAL
/// and synchronous=FULL); it arrives from outside - a failing disk, a
/// filesystem that lied about fsync, a bad copy of a shipped replica, or
/// tampering. THOR ships stores over a wire and restores them from exports, so
/// "the program cannot cause it" is not the same as "it cannot happen here".
///
/// The `rank` argument is 0 deliberately. On a contentless table there is no
/// content table to compare against, and 1 (the "also compare the content"
/// form) behaves identically here - claiming otherwise would be theatre.
///
/// The damage is repairable without touching history: the index is a projection
/// of an append-only log, so rebuilding it loses nothing. `verify <path> --rebuild-fts`
/// does exactly that. It is deliberately NOT automatic: sync_fts returns early
/// when the counts match (which is the state after this kind of damage), and a
/// silent rewrite of an index at the moment the disk under it is suspect is the
/// wrong reflex.
pub fn verify_fts_integrity(conn: &Connection) -> Result<(), String> {
    conn.execute("INSERT INTO event_fts(event_fts, rank) VALUES('integrity-check', 0)", [])
        .map(|_| ())
        .map_err(|e| format!("FTS index is damaged: {}", e))
}

/// Rebuild the FTS index from the log, unconditionally. `sync_fts` is the
/// cheap guard that runs on every open and returns early when the counts
/// already match; this is the explicit repair for damage the counts cannot see
/// (see verify_fts_integrity). Losing the index costs nothing - it is derived.
pub fn rebuild_fts(conn: &Connection) -> Result<usize, String> {
    let db_err = |e: rusqlite::Error| format!("FTS rebuild failed: {}", e);
    conn.execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", [])
        .map_err(db_err)?;
    conn.execute(
        "INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event",
        [],
    )
    .map_err(db_err)
}
