use super::*;

impl EventStore {
    pub fn get_next_seq(&self) -> SqlResult<i64> {
        next_seq(&self.conn)
    }

    pub fn get_prev_hash(&self) -> SqlResult<String> {
        last_hash(&self.conn)
    }

    // ---- Heads projection (M2) readers -------------------------------------
    //
    // Only meaningful when `heads_projection_current()` - every caller checks
    // that first and falls back to the cas fold otherwise. The check is two
    // index-only lookups (the contiguous-tip gap-scan mistake is deliberately
    // not repeated here: MAX(seq), never a scan).

    /// True when the heads projection covers the whole log.
    pub fn heads_projection_current(&self) -> bool {
        let tip: i64 = match self
            .conn
            .query_row("SELECT v FROM projection_meta WHERE k = 'tip_seq'", [], |r| r.get(0))
        {
            Ok(v) => v,
            Err(_) => return false,
        };
        let max_seq: i64 = match self
            .conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM event", [], |r| r.get(0))
        {
            Ok(v) => v,
            Err(_) => return false,
        };
        tip == max_seq && max_seq > 0
    }

    /// A cheap fingerprint of "the live items changed": the newest `head_seq`
    /// of any current head and how many current heads there are. The newest
    /// seq moves whenever an item is created, revised or retracted (a new head
    /// always carries a newer seq) and never for telemetry; the count moves
    /// when a head is deleted without a new one added (resolving a diverged
    /// item). For a cache of a derived list. Only meaningful when the
    /// projection is current.
    pub fn projected_heads_fingerprint(&self) -> SqlResult<(i64, i64)> {
        self.conn.query_row("SELECT COALESCE(MAX(head_seq), 0), COUNT(*) FROM head_state", [], |r| Ok((r.get(0)?, r.get(1)?)))
    }

    /// `projected_heads_fingerprint`, only when the projection is current and the fingerprint
    /// can be read: the key a list derived from the live items is kept under. `None` means the
    /// list must be worked out from the store and nothing may be kept.
    pub fn kept_heads_fingerprint(&self) -> Option<(i64, i64)> {
        self.heads_projection_current().then(|| self.projected_heads_fingerprint().ok()).flatten()
    }

    /// Is this rev a CURRENT head of its entity? (Point lookup on the PK.)
    pub fn projected_is_head(&self, entity_id: &str, rev_hash: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM head_state WHERE entity_id = ? AND rev_hash = ?",
                params![entity_id, rev_hash],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Number of current heads (>1 = DIVERGED).
    pub fn projected_head_count(&self, entity_id: &str) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM head_state WHERE entity_id = ?",
                params![entity_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// The entity's effective project. Outer None = entity never seen;
    /// inner None = global.
    pub fn projected_project(&self, entity_id: &str) -> Option<Option<String>> {
        self.conn
            .query_row(
                "SELECT project FROM entity_meta WHERE entity_id = ?",
                params![entity_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
    }

    /// Every project scope the store holds a live (non-retracted) item under,
    /// with how many items that is: the `project` field of each current head's
    /// body, read by SQLite in one grouped query over the heads projection (a
    /// body that is not JSON is skipped). Empty when the projection is not
    /// current or the query cannot run (the caller then simply knows no scope,
    /// which is the safe direction for a name lookup). Ordered by name.
    ///
    /// NOT `entity_meta.project`: that column is the core layer's own scope (the
    /// prefix of an entity id before a colon), which a THOR item never has - its
    /// project lives in its body.
    pub fn project_scope_counts(&self) -> Vec<(String, i64)> {
        if !self.heads_projection_current() {
            return Vec::new();
        }
        let sql = format!(
            "SELECT p, COUNT(DISTINCT entity_id) FROM (
                 SELECT h.entity_id AS entity_id,
                        CASE WHEN json_valid(e.body) THEN json_extract(e.body, '$.project') END AS p
                 FROM head_state h
                 JOIN event e ON e.seq = h.head_seq
                 WHERE e.kind <> '{}'
             ) WHERE typeof(p) = 'text' AND p <> ''
             GROUP BY p ORDER BY p",
            EventKind::FactRetracted.as_str()
        );
        let Ok(mut stmt) = self.conn.prepare(&sql) else { return Vec::new() };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else { return Vec::new() };
        rows.filter_map(Result::ok).collect()
    }

    /// Every current head as its full event row, with the head count and the
    /// effective project of its entity - the anchored-pass workload (walk all
    /// heads once) without the O(log) fold. Ordered by entity for determinism.
    pub fn projected_head_events(&self) -> SqlResult<Vec<(Event, i64, Option<String>)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, (SELECT COUNT(*) FROM head_state h2 WHERE h2.entity_id = h.entity_id),
                    m.project
             FROM head_state h
             JOIN event e ON e.seq = h.head_seq
             LEFT JOIN entity_meta m ON m.entity_id = h.entity_id
             ORDER BY h.entity_id, h.rev_hash",
            EVENT_COLUMNS
                .split(", ")
                .map(|c| format!("e.{}", c))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
        let rows = stmt.query_map([], |row| {
            let ev = row_to_event(row)?;
            let n: i64 = row.get(12)?;
            let project: Option<String> = row.get(13)?;
            Ok((ev, n, project))
        })?;
        rows.collect()
    }

    /// True when the binding projection (`item_binding`) is safe to read: the
    /// heads projection it is derived from is itself current, AND the
    /// one-time backfill for a pre-existing log has run (see
    /// `ensure_item_binding_projection`, called from `new`/`in_memory` on
    /// every open - so in practice this is only ever false for a store this
    /// binary has literally never opened with a write handle, or one whose
    /// heads projection itself fell behind). The caller (`serve::live`) falls
    /// back to the full scan whenever this is false, exactly like
    /// `live_items` already falls back on `heads_projection_current`.
    pub fn item_binding_projection_current(&self) -> bool {
        if !self.heads_projection_current() {
            return false;
        }
        let built: i64 = self
            .conn
            .query_row("SELECT v FROM projection_meta WHERE k = 'item_binding_built'", [], |r| r.get(0))
            .unwrap_or(0);
        built != 0
    }

    /// Every entity id currently bound `Always` - session start's own
    /// candidate pool (see `serve::session_start`), read straight out of the
    /// binding projection instead of parsing every live item. Only meaningful
    /// when `item_binding_projection_current()`.
    pub fn projected_always_entities(&self) -> SqlResult<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT entity_id FROM item_binding WHERE kind = 'always'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    /// Every entity id whose binding projection COULD match this input: an
    /// exact `value` match for `kind = 'moment'` (mirrors
    /// `serve::rank::binding_matches`'s exact `Action` equality exactly, no
    /// narrowing loss possible), or a `target_kind`-only match for
    /// `kind = 'target'` (broader on purpose - the exact value/normalisation
    /// comparison, `serve::rank::target_matches`, still runs on the fully
    /// parsed item afterwards, so this can only ever over-include, never
    /// drop a true match). Deduplicated; order is not meaningful here, the
    /// caller re-derives real order from the fully parsed candidates same as
    /// today. Only meaningful when `item_binding_projection_current()`.
    pub fn projected_binding_candidates(
        &self,
        moments: &[String],
        target_kinds: &[String],
    ) -> SqlResult<Vec<String>> {
        let mut ids: HashSet<String> = HashSet::new();
        if !moments.is_empty() {
            let placeholders = vec!["?"; moments.len()].join(",");
            let sql = format!(
                "SELECT DISTINCT entity_id FROM item_binding WHERE kind = 'moment' AND value IN ({placeholders})"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(moments.iter()), |r| r.get::<_, String>(0))?;
            for row in rows {
                ids.insert(row?);
            }
        }
        if !target_kinds.is_empty() {
            let placeholders = vec!["?"; target_kinds.len()].join(",");
            let sql = format!(
                "SELECT DISTINCT entity_id FROM item_binding WHERE kind = 'target' AND target_kind IN ({placeholders})"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(target_kinds.iter()), |r| r.get::<_, String>(0))?;
            for row in rows {
                ids.insert(row?);
            }
        }
        Ok(ids.into_iter().collect())
    }

    /// Exactly `projected_head_events`, narrowed to a specific set of entity
    /// ids - the fetch half of the binding-projection fast path: once
    /// `projected_binding_candidates`/`projected_always_entities` names WHICH
    /// entities could match, this loads just their current head rows instead
    /// of every current head in the store. Empty input yields an empty
    /// result without ever preparing a statement (an empty SQL `IN ()` is
    /// invalid, and "nothing named" trivially means "nothing found").
    pub fn projected_head_events_for(&self, entity_ids: &[String]) -> SqlResult<Vec<(Event, i64, Option<String>)>> {
        if entity_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; entity_ids.len()].join(",");
        let sql = format!(
            "SELECT {}, (SELECT COUNT(*) FROM head_state h2 WHERE h2.entity_id = h.entity_id),
                    m.project
             FROM head_state h
             JOIN event e ON e.seq = h.head_seq
             LEFT JOIN entity_meta m ON m.entity_id = h.entity_id
             WHERE h.entity_id IN ({placeholders})
             ORDER BY h.entity_id, h.rev_hash",
            EVENT_COLUMNS
                .split(", ")
                .map(|c| format!("e.{}", c))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(entity_ids.iter()), |row| {
            let ev = row_to_event(row)?;
            let n: i64 = row.get(12)?;
            let project: Option<String> = row.get(13)?;
            Ok((ev, n, project))
        })?;
        rows.collect()
    }

    /// The current heads of ONE entity as (rev_hash, head_seq) rows. Only
    /// meaningful when the projection is current.
    pub fn projected_heads_of(&self, entity_id: &str) -> SqlResult<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT rev_hash, head_seq FROM head_state WHERE entity_id = ? ORDER BY rev_hash")?;
        let rows = stmt.query_map(params![entity_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        rows.collect()
    }

    /// One event by seq (the projected recall path fetches candidates
    /// point-wise instead of loading the whole log).
    pub fn get_event_by_seq(&self, seq: i64) -> SqlResult<Option<Event>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {} FROM event WHERE seq = ?", EVENT_COLUMNS))?;
        let mut rows = stmt.query_map(params![seq], row_to_event)?;
        rows.next().transpose()
    }

    /// Rebuild the heads projection from the log, in one transaction. The
    /// explicit form of what the next append would do anyway - for a store
    /// upgraded from a pre-M2 binary that wants the fast path before its
    /// first write (`verify <path-to-thor.db> --rebuild-heads`).
    pub fn rebuild_heads_projection(&mut self) -> anyhow::Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let tip = Self::rebuild_projection(&tx)?;
        tx.commit()?;
        Ok(tip)
    }

    /// Differential audit: the stored projection must equal the from-scratch
    /// fold (heads, divergence and projects). Returns a list of human-readable
    /// mismatches; empty = consistent. `fsck` calls this; the M0 comment on
    /// init_schema always promised it.
    pub fn verify_heads_projection(&self) -> anyhow::Result<Vec<String>> {
        let mut issues = Vec::new();
        if !self.heads_projection_current() {
            issues.push("heads projection not current (tip_seq behind the log) - readers are on the fold fallback; the next append rebuilds it".to_string());
            return Ok(issues);
        }
        let events = self.get_all_events()?;
        let folded = crate::cas::compute_head_sets(&events);
        let folded_projects = crate::cas::compute_projects(&events);
        // Stored heads.
        let mut stored: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT entity_id, rev_hash FROM head_state")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (e, h) = row?;
                stored.entry(e).or_default().insert(h);
            }
        }
        for (entity, hs) in &folded {
            match stored.get(entity) {
                Some(s) if *s == hs.heads => {}
                Some(_) => issues.push(format!("head-set mismatch for {}", entity)),
                None => issues.push(format!("entity {} missing from head_state", entity)),
            }
        }
        for entity in stored.keys() {
            if !folded.contains_key(entity) {
                issues.push(format!("stale entity {} in head_state", entity));
            }
        }
        // Stored projects.
        {
            let mut stmt = self.conn.prepare("SELECT entity_id, project FROM entity_meta")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            let mut stored_projects: std::collections::HashMap<String, Option<String>> =
                std::collections::HashMap::new();
            for row in rows {
                let (e, p) = row?;
                stored_projects.insert(e, p);
            }
            for (entity, project) in &folded_projects {
                if stored_projects.get(entity) != Some(project) {
                    issues.push(format!("project mismatch for {}", entity));
                }
            }
        }
        Ok(issues)
    }
}
