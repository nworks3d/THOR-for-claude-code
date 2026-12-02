use super::*;

impl EventStore {
    pub(crate) fn init_schema(conn: &Connection) -> SqlResult<()> {
        // Projections stance: head-sets WERE a pure fold recomputed from the
        // event log on every read (M0/M1a, see cas::compute_head_sets). M2
        // materializes that fold - as the M0 comment here always prescribed:
        // written in the SAME transaction as the append, and fsck asserts
        // stored projection == from-scratch fold. The log stays the only
        // truth; every projection table is derived, rebuildable, and readers
        // fall back to the fold whenever the projection is not current.
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS event (
                seq INTEGER PRIMARY KEY,
                event_uuid TEXT NOT NULL UNIQUE,
                session_id TEXT NOT NULL,
                lineage_id TEXT NOT NULL,
                actor TEXT NOT NULL,
                kind TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                parent_rev TEXT,
                body TEXT NOT NULL,
                body_ch TEXT NOT NULL,
                prev_hash TEXT NOT NULL,
                this_hash TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_event_entity ON event(entity_id);
            CREATE INDEX IF NOT EXISTS idx_event_hash ON event(this_hash);
            -- Derived, like every index here: lets a reader of a few kinds out of
            -- a long log (the verdicts the decay folds read) skip the 98 percent
            -- of the rows that are firings. Nothing reads it for correctness: a
            -- store without it (read-only open of an older store, a copy) gives
            -- the same rows by a scan, only slower.
            CREATE INDEX IF NOT EXISTS idx_event_kind_seq ON event(kind, seq);
            -- Recall projection (M1): a contentless FTS5 index over body_ch,
            -- keyed by the event seq (rowid). Written in the SAME transaction as
            -- the event append (see insert_event), so the index can never lag the
            -- log. `verify` (verify_fts_projection) asserts the index ROW SET
            -- equals the log; sync_fts heals a cold-open row-count mismatch (a
            -- pre-M1 store or aborted backfill). Per-row text is not separately
            -- audited (contentless index), but it cannot drift from the code path.
            CREATE VIRTUAL TABLE IF NOT EXISTS event_fts USING fts5(body_ch, content='');
            -- Heads projection (M2): cas::compute_head_sets and
            -- compute_projects, materialized. head_state holds every CURRENT
            -- head (one row per contested head; >1 rows = DIVERGED);
            -- entity_meta holds the effective project per seen entity (NULL =
            -- global); projection_meta.tip_seq records the last folded seq.
            -- Maintained by apply_projection_delta inside the append
            -- transaction; any writer that bypasses append (restore, a
            -- pre-M2 binary) leaves tip_seq behind MAX(seq), which makes
            -- every reader fall back to the full fold and the next append
            -- rebuild the projection in-transaction. Nothing here is truth.
            CREATE TABLE IF NOT EXISTS head_state (
                entity_id TEXT NOT NULL,
                rev_hash TEXT NOT NULL,
                head_seq INTEGER NOT NULL,
                PRIMARY KEY (entity_id, rev_hash)
            );
            CREATE INDEX IF NOT EXISTS idx_head_entity ON head_state(entity_id);
            CREATE TABLE IF NOT EXISTS entity_meta (
                entity_id TEXT PRIMARY KEY,
                project TEXT
            );
            CREATE TABLE IF NOT EXISTS projection_meta (
                k TEXT PRIMARY KEY,
                v INTEGER NOT NULL
            );
            -- Binding projection: one row per (Moment/Target/Always) binding
            -- an item's CURRENT single live head declares, so a caller can
            -- narrow to candidates by binding shape - kind='always' for
            -- session start, kind='moment' + value=<action> for the moment
            -- surface, kind='target' + target_kind=<kind> for a target match
            -- (narrowed to the right TargetKind only; the exact value/
            -- normalisation match still runs on the fully parsed item, see
            -- serve::rank::target_matches) - without parsing every live
            -- item's body on every call (see live.rs's own doc comment for
            -- the defect this closes: PARSING, not the head fold, was the
            -- remaining cost). Kept current per-entity inside
            -- apply_projection_delta, in the SAME transaction as the append,
            -- exactly like head_state; a store whose log predates this table
            -- gets it backfilled once (see ensure_item_binding_projection),
            -- never re-derives it from anything but the JSON body already on
            -- disk, and readers fall back to the full scan whenever it is not
            -- current - correctness never depends on this table, only speed
            -- does.
            CREATE TABLE IF NOT EXISTS item_binding (
                entity_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                value TEXT,
                target_kind TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_item_binding_entity ON item_binding(entity_id);
            CREATE INDEX IF NOT EXISTS idx_item_binding_moment ON item_binding(kind, value);
            CREATE INDEX IF NOT EXISTS idx_item_binding_target ON item_binding(kind, target_kind);
            ",
        )?;
        Ok(())
    }

    /// One event's delta on the heads projection - the incremental mirror of
    /// the cas fold arms, applied inside the SAME transaction as the append.
    /// cas::compute_head_sets/compute_projects stay the authority; the
    /// differential fsck check and the equivalence tests pin this mirror to
    /// them. Any change to the fold MUST change both places.
    pub(crate) fn apply_projection_delta(
        conn: &Connection,
        seq: i64,
        kind: EventKind,
        entity_id: &str,
        parent_rev: Option<&str>,
        body: &str,
        this_hash: &str,
    ) -> SqlResult<()> {
        // Project fold mirror: birth on first sight for every kind EXCEPT a
        // reprojected event (whose arm only writes when its body parses -
        // a malformed reproject is a full no-op, not a birth).
        match kind {
            EventKind::FactReprojected => {
                if let Some(override_project) = crate::cas::parse_reproject_body(body) {
                    conn.execute(
                        "INSERT INTO entity_meta (entity_id, project) VALUES (?, ?)
                         ON CONFLICT(entity_id) DO UPDATE SET project = excluded.project",
                        params![entity_id, override_project],
                    )?;
                }
            }
            // Mirrors cas::compute_projects: delivery/usefulness telemetry is
            // never a birth event, so it must not mint a phantom project
            // entry for an entity id that was only ever served or marked,
            // never created.
            EventKind::ItemServed
            | EventKind::ItemMarkedUseful
            | EventKind::ItemMarkedNoise
            | EventKind::GateRefused
            | EventKind::GateStoodAside => {}
            _ => {
                conn.execute(
                    "INSERT OR IGNORE INTO entity_meta (entity_id, project) VALUES (?, ?)",
                    params![entity_id, crate::repo::owner_project(entity_id)],
                )?;
            }
        }
        // Head-set fold mirror.
        match kind {
            EventKind::FactCreated => {
                conn.execute(
                    "INSERT OR IGNORE INTO head_state (entity_id, rev_hash, head_seq) VALUES (?, ?, ?)",
                    params![entity_id, this_hash, seq],
                )?;
            }
            EventKind::FactRevised | EventKind::FactSuperseded | EventKind::FactRetracted => {
                if let Some(parent) = parent_rev {
                    // Fast-forward when the cited parent IS a current head;
                    // the DELETE's row count is the membership test.
                    conn.execute(
                        "DELETE FROM head_state WHERE entity_id = ? AND rev_hash = ?",
                        params![entity_id, parent],
                    )?;
                }
                conn.execute(
                    "INSERT OR IGNORE INTO head_state (entity_id, rev_hash, head_seq) VALUES (?, ?, ?)",
                    params![entity_id, this_hash, seq],
                )?;
            }
            EventKind::FactResolved => {
                if let Some((keep_rev, discarded)) = crate::cas::parse_resolve_body(body) {
                    let current: std::collections::HashSet<String> = {
                        let mut stmt = conn.prepare(
                            "SELECT rev_hash FROM head_state WHERE entity_id = ?",
                        )?;
                        let rows = stmt.query_map(params![entity_id], |r| r.get::<_, String>(0))?;
                        rows.collect::<Result<_, _>>()?
                    };
                    let keep_also_discarded = discarded.contains(&keep_rev);
                    let mut cited: std::collections::HashSet<String> =
                        discarded.iter().cloned().collect();
                    cited.insert(keep_rev.clone());
                    let valid =
                        !keep_also_discarded && current.contains(&keep_rev) && cited == current;
                    if valid {
                        for rev in &discarded {
                            conn.execute(
                                "DELETE FROM head_state WHERE entity_id = ? AND rev_hash = ?",
                                params![entity_id, rev],
                            )?;
                        }
                    }
                }
            }
            EventKind::FactReasserted
            | EventKind::FactEchoed
            | EventKind::FactReprojected
            | EventKind::ItemServed
            | EventKind::ItemMarkedUseful
            | EventKind::ItemMarkedNoise
            | EventKind::GateRefused
            | EventKind::GateStoodAside => {}
        }
        // Binding projection mirror: only the kinds above that can move a
        // head need it, so a delivery/usefulness telemetry event (ItemServed
        // et al, appended on every hook call) never touches this table at
        // all - head_state did not change for those either.
        match kind {
            EventKind::FactCreated
            | EventKind::FactRevised
            | EventKind::FactSuperseded
            | EventKind::FactRetracted
            | EventKind::FactResolved => {
                Self::refresh_item_binding(conn, entity_id)?;
            }
            EventKind::FactReasserted
            | EventKind::FactEchoed
            | EventKind::FactReprojected
            | EventKind::ItemServed
            | EventKind::ItemMarkedUseful
            | EventKind::ItemMarkedNoise
            | EventKind::GateRefused
            | EventKind::GateStoodAside => {}
        }
        Ok(())
    }

    /// Recompute `item_binding` for exactly one entity, derived from
    /// `head_state`'s OWN idea of that entity's current state (just updated
    /// by the match block above) - never re-decided from the event's own
    /// kind/body directly, so this stays correct no matter which arm touched
    /// it (create, revise, retract, resolve all shift a head differently).
    /// A diverged entity (more than one current head) or one with no live
    /// head at all contributes no rows, matching `live_items`'s own liveness
    /// rule exactly (see `serve::live`: `head_set.heads.len() != 1` => skip).
    /// Called once per touched entity inside the SAME transaction as the
    /// append (or once per event during a full `rebuild_projection` replay,
    /// ending on the same correct state), so this table can never be more or
    /// less current than `head_state` itself.
    fn refresh_item_binding(conn: &Connection, entity_id: &str) -> SqlResult<()> {
        conn.execute("DELETE FROM item_binding WHERE entity_id = ?", params![entity_id])?;
        let head_seqs: Vec<i64> = {
            let mut stmt = conn.prepare("SELECT head_seq FROM head_state WHERE entity_id = ?")?;
            let rows = stmt.query_map(params![entity_id], |r| r.get::<_, i64>(0))?;
            rows.collect::<Result<_, _>>()?
        };
        if head_seqs.len() != 1 {
            return Ok(()); // diverged, or no live head at all: publish nothing
        }
        let (event_kind, body): (String, String) = conn.query_row(
            "SELECT kind, body FROM event WHERE seq = ?",
            params![head_seqs[0]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if event_kind == EventKind::FactRetracted.as_str() {
            return Ok(()); // a tombstone is not a live item
        }
        for row in extract_binding_rows(&body) {
            conn.execute(
                "INSERT INTO item_binding (entity_id, kind, value, target_kind) VALUES (?, ?, ?, ?)",
                params![entity_id, row.kind, row.value, row.target_kind],
            )?;
        }
        Ok(())
    }

    /// Rebuild the heads projection from the whole log, inside the caller's
    /// transaction. Same delta function per event, so incremental and rebuilt
    /// state cannot diverge from each other by construction.
    pub(crate) fn rebuild_projection(conn: &Connection) -> SqlResult<i64> {
        conn.execute("DELETE FROM head_state", [])?;
        conn.execute("DELETE FROM entity_meta", [])?;
        let mut tip = 0i64;
        let mut stmt = conn.prepare(
            "SELECT seq, kind, entity_id, parent_rev, body, this_hash FROM event ORDER BY seq",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        for row in rows {
            let (seq, kind_s, entity_id, parent_rev, body, this_hash) = row?;
            let Some(kind) = EventKind::from_name(&kind_s) else {
                // An unknown kind cannot be folded; leave the projection
                // stale (tip stays behind), so readers keep falling back.
                return Err(rusqlite::Error::InvalidQuery);
            };
            Self::apply_projection_delta(
                conn,
                seq,
                kind,
                &entity_id,
                parent_rev.as_deref(),
                &body,
                &this_hash,
            )?;
            tip = seq;
        }
        conn.execute(
            "INSERT INTO projection_meta (k, v) VALUES ('tip_seq', ?)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![tip],
        )?;
        Ok(tip)
    }

    /// Rebuild the FTS projection from the log if the two ever disagree in row
    /// count (e.g. a store written by a pre-M1 binary that had no FTS table, or
    /// an aborted backfill). Cheap no-op when they already match. Append keeps
    /// them in lockstep in-transaction; this only heals a cold-open mismatch.
    ///
    /// TWO BUGS FOUND LIVE in the previous shape of this
    /// function, on a store 73k rows behind: it kept a `Rows` cursor over
    /// `event` open for the whole reinsert loop while writing `event_fts` one
    /// row at a time on the SAME connection - SQLite will not actually commit
    /// a write statement while a sibling statement on the same connection is
    /// still active, so the "per row" inserts never autocommitted
    /// individually, the whole rebuild ran as one very long-held write lock,
    /// and it pinned the WAL against checkpointing for as long as that cursor
    /// stayed open. And the mismatch check above was never exclusive across
    /// processes: `new()` runs on every `model show`, every `serve
    /// hook`/`why`/`scope`, so a second caller that also saw a mismatch
    /// before the first one committed just restarted the same DELETE-ALL,
    /// and the index could livelock forever under concurrent callers instead
    /// of converging - measured as the event/event_fts gap swinging between
    /// roughly 500 and 60000 rows sample to sample while several `serve`
    /// processes ran, instead of climbing smoothly to completion.
    ///
    /// Fixed by making the heal ONE set-based transaction with no statement
    /// left open across it (either it fully lands, closing the mismatch for
    /// every later open, or it fully rolls back to the exact pre-heal state
    /// for the next caller to retry - never a half-rebuilt state that forces
    /// every caller to repeat the whole thing), and by rechecking the counts
    /// once the write lock is actually held: a second caller that raced the
    /// first one in now finds nothing left to do instead of redoing the same
    /// rebuild for no reason. When `event_fts` holds no orphan rows (every
    /// indexed rowid still names a real event - the ordinary "just behind"
    /// case) only the missing tail is inserted, one set-based statement, not
    /// a delete-and-replace of rows that were already correct; a genuine
    /// disagreement (an orphan rowid: a restore, a pre-M1 store, tampering)
    /// still gets the full delete-all-and-rebuild `rebuild_fts` also uses.
    ///
    /// A THIRD case surfaced from a straggler running the OLD binary above:
    /// a contentless FTS5 table does not reject an INSERT that repeats an
    /// already-indexed rowid, so a straggler process finishing its own stale
    /// heal AFTER this one already landed can leave `event_fts` with MORE
    /// rows than `event` while every rowid it holds is still perfectly
    /// real - `indexed > events` with ZERO orphans. The incremental branch
    /// only adds a seq that is NOT YET present, so it cannot remove that
    /// extra copy, and would otherwise leave the mismatch to be
    /// re-detected, and re-no-op'd, on every later open forever. Rechecking
    /// the count AFTER the incremental insert (instead of trusting the
    /// orphan test alone to decide "done") closes that: any disagreement
    /// still standing, from either cause, falls through to the same full
    /// delete-all-and-rebuild.
    pub(crate) fn sync_fts(conn: &Connection) -> SqlResult<()> {
        // THE QUICK LOOK at every open: the newest row of the log and the newest row of the index
        // (the index is keyed by the log's own `seq`). Both are a single step at the end of their
        // table; the two full counts of `sync_fts_full` cost 23 ms and 8 ms on a 400 MB log
        // at every hook call. An index that holds the newest event is left
        // alone here; one that does not, or whose newest row differs, goes through the full count
        // and the heal. A hole in the MIDDLE of the index, with its newest row in place, is not seen
        // by this look: `heal_fts_in_full` (once a day at a session start, and `doctor` through
        // `verify_fts_projection`) finds and heals it.
        let newest_event: Option<i64> = conn.query_row("SELECT MAX(seq) FROM event", [], |r| r.get(0))?;
        let newest_indexed: Option<i64> = conn.query_row("SELECT MAX(rowid) FROM event_fts", [], |r| r.get(0))?;
        if newest_event == newest_indexed {
            return Ok(());
        }
        Self::sync_fts_full(conn)
    }

    /// The whole check and heal: full counts, the incremental catch-up, the full rebuild.
    pub(crate) fn sync_fts_full(conn: &Connection) -> SqlResult<()> {
        let events: i64 = conn.query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))?;
        let indexed: i64 = conn.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0))?;
        if events == indexed {
            return Ok(());
        }
        let tx = conn.unchecked_transaction()?;
        let events: i64 = tx.query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))?;
        let mut indexed: i64 = tx.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0))?;
        if events == indexed {
            return Ok(()); // someone else's heal landed while we waited for the write lock
        }
        let orphans: i64 = tx.query_row(
            "SELECT COUNT(*) FROM event_fts WHERE rowid NOT IN (SELECT seq FROM event)",
            [],
            |r| r.get(0),
        )?;
        if orphans == 0 {
            tx.execute(
                "INSERT INTO event_fts(rowid, body_ch)
                 SELECT seq, body_ch FROM event WHERE seq NOT IN (SELECT rowid FROM event_fts)",
                [],
            )?;
            indexed = tx.query_row("SELECT COUNT(*) FROM event_fts", [], |r| r.get(0))?;
        }
        if indexed != events {
            // Either a genuine orphan was present above, or (the duplicate-
            // rowid case) the incremental catch-up changed nothing: fall
            // back to the full rebuild rather than commit a heal that left
            // the mismatch standing.
            tx.execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", [])?;
            tx.execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// One-time backfill for `item_binding` on a store whose log predates
    /// that table: from this code's own first run onward the table stays
    /// current incrementally, one entity at a time, inside
    /// `apply_projection_delta` - but that only ever refreshes the ONE entity
    /// an append touches, so an entity nobody has revised since would
    /// otherwise carry zero binding rows forever, and every reader would fall
    /// back to the full scan for good. Runs at most once per store (gated by
    /// `projection_meta`'s `item_binding_built` flag, set in the SAME
    /// transaction as the backfill it guards) and only once `head_state`
    /// itself is caught up - a bypass writer leaves head_state stale too, and
    /// this simply waits for the next append's own rebuild to catch both up
    /// together. Cheap on every call after the first: one indexed point
    /// lookup, same shape as `heads_projection_current`'s own check.
    pub(crate) fn ensure_item_binding_projection(conn: &Connection) -> SqlResult<()> {
        let built: i64 = conn
            .query_row("SELECT v FROM projection_meta WHERE k = 'item_binding_built'", [], |r| r.get(0))
            .unwrap_or(0);
        if built != 0 {
            return Ok(());
        }
        let max_seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM event", [], |r| r.get(0))?;
        if max_seq == 0 {
            // Nothing written yet: mark built so a fresh store never repeats
            // this check, and stays incrementally correct from its first
            // append onward (see apply_projection_delta).
            conn.execute(
                "INSERT INTO projection_meta (k, v) VALUES ('item_binding_built', 1)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                [],
            )?;
            return Ok(());
        }
        let tip: i64 = conn
            .query_row("SELECT v FROM projection_meta WHERE k = 'tip_seq'", [], |r| r.get(0))
            .unwrap_or(0);
        if tip != max_seq {
            // head_state itself is not caught up (a bypass writer); leave
            // item_binding unbuilt too and try again on the next open. The
            // read path already falls back to the full scan whenever
            // heads_projection_current is false, so nothing here is ever
            // relied on before it is genuinely ready.
            return Ok(());
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM item_binding", [])?;
        let rows: Vec<(String, String, String)> = {
            // Only entities with EXACTLY one current head contribute
            // bindings - the same `!= 1` liveness rule `live_items` itself
            // applies (a diverged entity is skipped, never guessed at).
            let mut stmt = tx.prepare(
                "SELECT h.entity_id, e.kind, e.body
                 FROM head_state h
                 JOIN event e ON e.seq = h.head_seq
                 WHERE (SELECT COUNT(*) FROM head_state h2 WHERE h2.entity_id = h.entity_id) = 1",
            )?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            mapped.collect::<Result<_, _>>()?
        };
        for (entity_id, event_kind, body) in rows {
            if event_kind == EventKind::FactRetracted.as_str() {
                continue; // a tombstone is not a live item
            }
            for row in extract_binding_rows(&body) {
                tx.execute(
                    "INSERT INTO item_binding (entity_id, kind, value, target_kind) VALUES (?, ?, ?, ?)",
                    params![entity_id, row.kind, row.value, row.target_kind],
                )?;
            }
        }
        tx.execute(
            "INSERT INTO projection_meta (k, v) VALUES ('item_binding_built', 1)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}
