use super::*;

impl EventStore {
    pub fn get_event_by_uuid(&self, event_uuid: &str) -> SqlResult<Option<Event>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {} FROM event WHERE event_uuid = ?", EVENT_COLUMNS))?;
        match stmt.query_row([event_uuid], row_to_event) {
            Ok(event) => Ok(Some(event)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn get_all_events(&self) -> SqlResult<Vec<Event>> {
        query_all_events(&self.conn)
    }

    /// Every event's `(kind, entity_id)` only, in log order - a far lighter
    /// read than `get_all_events` for a caller that only ever inspects those
    /// two fields. `serve::usefulness`'s two decay folds (`ever_marked_useful`,
    /// `noise_counts`) must not call `get_all_events` and pay for a fully
    /// materialized `Event` - body, body_ch, both hashes, session/lineage/
    /// actor, parent_rev, all of it thrown away - on every row of the WHOLE
    /// log, twice per hook call. This selects only the two columns either
    /// fold ever reads, so there is nothing left to allocate for a row that
    /// does not match. `prepare_cached`: both callers run this exact SQL text
    /// back to back on the same connection, so the second pays no re-parse.
    pub fn event_kinds(&self) -> SqlResult<Vec<(EventKind, String)>> {
        let mut stmt = self.conn.prepare_cached("SELECT kind, entity_id FROM event ORDER BY seq")?;
        let rows = stmt.query_map([], |row| {
            let kind_str: &str = row.get_ref(0)?.as_str()?;
            let kind = EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
            let entity_id: String = row.get(1)?;
            Ok((kind, entity_id))
        })?;
        rows.collect()
    }

    /// Every event of one of `kinds` as `(kind, entity_id)`, in log order. The
    /// narrow sibling of `event_kinds` for a caller that wants only a few kinds
    /// out of a long log (the decay folds read two verdict kinds out of a log
    /// that is mostly firings). It returns exactly the rows `event_kinds` would
    /// for those kinds, in the same order, with or without `idx_event_kind_seq`:
    /// the index only decides how fast. A store that lacks it (opened read-only,
    /// a copy, an older store) is scanned. An empty `kinds` reads nothing.
    pub fn event_kinds_of(&self, kinds: &[EventKind]) -> SqlResult<Vec<(EventKind, String)>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; kinds.len()].join(", ");
        let sql = format!("SELECT kind, entity_id FROM event WHERE kind IN ({marks}) ORDER BY seq");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        let rows = stmt.query_map(rusqlite::params_from_iter(names), |row| {
            let kind_str: &str = row.get_ref(0)?.as_str()?;
            let kind = EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
            let entity_id: String = row.get(1)?;
            Ok((kind, entity_id))
        })?;
        rows.collect()
    }

    /// The log position of the newest verdict (`item_marked_useful`, `item_marked_noise`) and
    /// how many verdicts the log holds: it moves with every verdict, and with nothing else. One
    /// lookup on the index of kinds. What a caller keeps from `verdict_places` is still good
    /// while this has not moved.
    pub fn verdict_fingerprint(&self) -> SqlResult<(i64, i64)> {
        self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0), COUNT(*) FROM event WHERE kind IN ('item_marked_useful', 'item_marked_noise')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// Every verdict (`item_marked_useful`, `item_marked_noise`) as `(seq, kind,
    /// entity_id, place)`, in log order, `place` being the `"place"` the verdict's
    /// body names, when it names one. The body is read only for the rows that
    /// carry a place at all (a `LIKE` on the column), so a long log of plain
    /// verdicts costs no more than `event_kinds_of` did.
    pub fn verdict_places(&self) -> SqlResult<Vec<VerdictPlace>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, entity_id, CASE WHEN body LIKE '%\"place\"%' THEN body ELSE NULL END FROM event WHERE kind IN ('item_marked_useful', 'item_marked_noise') ORDER BY seq",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind_str: &str = row.get_ref(1)?.as_str()?;
            let kind = EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
            let body: Option<String> = row.get(3)?;
            let place = body
                .and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok())
                .and_then(|v| v.get("place").and_then(|p| p.as_str()).map(str::to_string));
            Ok((row.get::<_, i64>(0)?, kind, row.get::<_, String>(2)?, place))
        })?;
        rows.collect()
    }

    /// Every event's `(kind, entity_id, actor)`, in log order - the same
    /// shape as `event_kinds` above, plus the actor column, for a caller
    /// that needs to tell WHO a delivery was served to apart (see
    /// `serve::usefulness::ASSISTANT_DELIVERY_ACTOR`'s own doc comment for
    /// why that distinction exists). A SIBLING function, not a widening of
    /// `event_kinds` itself: that function's other callers
    /// (`ever_marked_useful`, `noise_counts`, `noise_since_last_useful`)
    /// only ever read two columns, and would pay for a third they never
    /// touch on every row of the whole log. Same `prepare_cached` shape,
    /// same `ORDER BY seq`, same error handling as `event_kinds` - the two
    /// must never quietly drift apart on what they agree about.
    pub fn event_kinds_with_actor(&self) -> SqlResult<Vec<(EventKind, String, String)>> {
        let mut stmt = self.conn.prepare_cached("SELECT kind, entity_id, actor FROM event ORDER BY seq")?;
        let rows = stmt.query_map([], |row| {
            let kind_str: &str = row.get_ref(0)?.as_str()?;
            let kind = EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
            let entity_id: String = row.get(1)?;
            let actor: String = row.get(2)?;
            Ok((kind, entity_id, actor))
        })?;
        rows.collect()
    }

    /// Every firing and every verdict on the log, oldest first, as
    /// `(seq, kind, entity_id, actor, session_id)` - never a body.
    ///
    /// Exists for the evaluation filing gate (`model::store`), which has to
    /// answer two questions `event_kinds_with_actor` cannot: WHERE on the log
    /// an item crossed the judgement threshold (so the set a report must
    /// settle can be fixed at the moment the evaluation started), and in
    /// WHICH session it fired (so a session is only asked about what it was
    /// there to see). Same scan shape as `event_kinds_with_actor`: three
    /// small columns more, still no bodies.
    pub fn firings_and_verdicts(&self) -> SqlResult<Vec<FiringOrVerdict>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, entity_id, actor, session_id FROM event \
             WHERE kind IN ('item_served', 'item_marked_useful', 'item_marked_noise') ORDER BY seq",
        )?;
        let rows = stmt.query_map([], |row| {
            let seq: i64 = row.get(0)?;
            let kind_str: &str = row.get_ref(1)?.as_str()?;
            let kind = EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?;
            Ok((seq, kind, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, String>(4)?))
        })?;
        rows.collect()
    }

    /// The ids this session was actually served, once each.
    ///
    /// Exists so a caller can ask about something the CURRENT reader has
    /// really seen. A lifetime serving count says an item fired a hundred
    /// times, but says nothing about whether the person being asked was ever
    /// in the room: a rule scoped to another project fires only there, so
    /// asking this session "did it belong where it fired" has no answerable
    /// form. Indexed the same way `event_kinds` is - two columns, no bodies.
    pub fn served_ids_in_session(&self, session_id: &str) -> SqlResult<Vec<String>> {
        if let Some(answer) = self.cached_served_ids(session_id)? {
            return Ok(answer);
        }
        let mut stmt = self
            .conn
            .prepare_cached("SELECT DISTINCT entity_id FROM event WHERE kind = 'item_served' AND session_id = ?")?;
        let rows = stmt.query_map([session_id], |row| row.get::<_, String>(0))?;
        rows.collect()
    }

    /// Turn on the memo of the two by-session reads for THIS connection.
    ///
    /// WHY. Neither read has an index to use (`session_id` is not indexed, and
    /// the log is hundreds of MB), so each call is a full pass over it. A
    /// reader that asks one of them per refusal or per rule - `doctor`'s teeth
    /// and refusal-outcome lines did, 54 s of a 63 s line on a 270k-event
    /// store - pays that pass hundreds of times. With the memo on, the first
    /// call of each kind of question does the pass once and groups the rows by
    /// session; every later call is a map lookup that returns the identical
    /// rows (same order: the log's, oldest first).
    ///
    /// OFF BY DEFAULT, and meant for a short-lived read-only caller. A
    /// long-lived connection would hold the whole answer in memory, and the
    /// Stop hook reads one session's rows on purpose without loading every
    /// session's. Never stale: see `SessionReads`.
    pub fn cache_session_reads(&self) {
        *self.session_reads.borrow_mut() = Some(SessionReads::default());
    }

    /// The log's highest seq (0 when empty): the staleness mark of the memo,
    /// and the read error stays visible to the caller.
    pub fn log_tip(&self) -> SqlResult<i64> {
        self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM event", [], |row| row.get(0))
    }

    /// `None` when the memo is off.
    fn cached_served_ids(&self, session_id: &str) -> SqlResult<Option<Vec<String>>> {
        if self.session_reads.borrow().is_none() {
            return Ok(None);
        }
        let tip = self.log_tip()?;
        let mut guard = self.session_reads.borrow_mut();
        let reads = guard.as_mut().expect("checked above");
        if reads.tip != tip {
            *reads = SessionReads { tip, ..Default::default() };
        }
        if reads.served.is_none() {
            let mut stmt =
                self.conn.prepare("SELECT DISTINCT session_id, entity_id FROM event WHERE kind = 'item_served'")?;
            let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
            let mut by_session: std::collections::HashMap<String, Vec<String>> = Default::default();
            for row in rows {
                let (session, entity) = row?;
                by_session.entry(session).or_default().push(entity);
            }
            by_session.values_mut().for_each(|ids| ids.sort());
            reads.served = Some(by_session);
        }
        Ok(Some(reads.served.as_ref().and_then(|m| m.get(session_id)).cloned().unwrap_or_default()))
    }

    /// `None` when the memo is off.
    fn cached_events_in_session(&self, kinds: &[EventKind], session_id: &str) -> SqlResult<Option<Vec<Event>>> {
        if self.session_reads.borrow().is_none() {
            return Ok(None);
        }
        let tip = self.log_tip()?;
        let mut names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let key = names.join(",");
        let mut guard = self.session_reads.borrow_mut();
        let reads = guard.as_mut().expect("checked above");
        if reads.tip != tip {
            *reads = SessionReads { tip, ..Default::default() };
        }
        if !reads.by_kinds.contains_key(&key) {
            let marks = vec!["?"; names.len()].join(", ");
            let sql = format!("SELECT {} FROM event WHERE kind IN ({marks}) ORDER BY seq", EVENT_COLUMNS);
            let mut stmt = self.conn.prepare(&sql)?;
            let events = stmt.query_map(rusqlite::params_from_iter(names.iter()), row_to_event)?;
            let mut by_session: std::collections::HashMap<String, Vec<Event>> = Default::default();
            for event in events {
                let event = event?;
                by_session.entry(event.session_id.clone()).or_default().push(event);
            }
            reads.by_kinds.insert(key.clone(), by_session);
        }
        Ok(Some(reads.by_kinds.get(&key).and_then(|m| m.get(session_id)).cloned().unwrap_or_default()))
    }

    pub fn get_events_by_entity(&self, entity_id: &str) -> SqlResult<Vec<Event>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {} FROM event WHERE entity_id = ? ORDER BY seq",
            EVENT_COLUMNS
        ))?;
        let events = stmt.query_map([entity_id], row_to_event)?;
        events.collect()
    }

    /// The hole-proof contiguous tip (contiguous_seq, tip_hash) - the resume
    /// cursor and lag basis for log shipping.
    pub fn contiguous_tip(&self) -> SqlResult<(i64, String)> {
        contiguous_tip_conn(&self.conn)
    }

    /// A cheap key that changes whenever the log changes: the highest seq.
    ///
    /// EXACT for this table by construction: every statement that touches
    /// `event` is a plain `INSERT` (`append_event`, `ingest_batch`, restore) -
    /// there is no UPDATE, no DELETE and no INSERT OR REPLACE anywhere, and
    /// `seq` is the table's rowid and only ever grows, so any append moves it
    /// and a row can never change under a fixed maximum.
    ///
    /// Deliberately NOT a row count: `COUNT(*)` walks every row (about 25 ms on
    /// a 340,000 event log) and the weekly check asks this a few hundred times.
    /// `MAX(seq)` on the rowid is a single b-tree step. Not `contiguous_tip()`
    /// either: that one is hole-proof (it scans for the first gap), which is
    /// not needed here because `ingest_batch` only accepts tip+1.
    pub fn cache_fingerprint(&self) -> SqlResult<i64> {
        self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM event", [], |r| r.get(0))
    }

    /// Every event of one of `kinds` with seq > `since_seq`, in log order,
    /// bodies included. Read only. For a reader that needs the bodies of a few
    /// kinds out of a long log (the real-call corpus reads `item_served` and
    /// `gate_refused` only) without paying for every other row, and that can
    /// refresh itself later from the last seq it saw. An empty `kinds` reads
    /// nothing.
    pub fn events_of_kinds(&self, kinds: &[EventKind], since_seq: i64) -> SqlResult<Vec<Event>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; kinds.len()].join(", ");
        let sql = format!("SELECT {} FROM event WHERE seq > ? AND kind IN ({marks}) ORDER BY seq", EVENT_COLUMNS);
        let mut stmt = self.conn.prepare(&sql)?;
        let mut args: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Integer(since_seq)];
        args.extend(kinds.iter().map(|k| rusqlite::types::Value::Text(k.as_str().to_string())));
        let events = stmt.query_map(rusqlite::params_from_iter(args), row_to_event)?;
        events.collect()
    }

    /// `events_of_kinds` from seq 0, narrowed to the events written by
    /// `actor`. Read only. For a reader of one of THOR's own record kinds (the
    /// evaluation validator's records) that must not read every verification
    /// the attester ever wrote to find the few it wants.
    pub fn events_of_kinds_by_actor(&self, kinds: &[EventKind], actor: &str) -> SqlResult<Vec<Event>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; kinds.len()].join(", ");
        let sql = format!("SELECT {} FROM event WHERE actor = ? AND kind IN ({marks}) ORDER BY seq", EVENT_COLUMNS);
        let mut stmt = self.conn.prepare(&sql)?;
        let mut args: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Text(actor.to_string())];
        args.extend(kinds.iter().map(|k| rusqlite::types::Value::Text(k.as_str().to_string())));
        let events = stmt.query_map(rusqlite::params_from_iter(args), row_to_event)?;
        events.collect()
    }

    /// `events_of_kinds` from seq 0, narrowed to the events whose session_id
    /// column is `session_id`. Read only. For the Stop hook's verification of
    /// a session's own writes, which must not read every write body of the
    /// whole log at every turn.
    pub fn events_of_kinds_in_session(&self, kinds: &[EventKind], session_id: &str) -> SqlResult<Vec<Event>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(answer) = self.cached_events_in_session(kinds, session_id)? {
            return Ok(answer);
        }
        let marks = vec!["?"; kinds.len()].join(", ");
        let sql = format!("SELECT {} FROM event WHERE session_id = ? AND kind IN ({marks}) ORDER BY seq", EVENT_COLUMNS);
        let mut stmt = self.conn.prepare(&sql)?;
        let mut args: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Text(session_id.to_string())];
        args.extend(kinds.iter().map(|k| rusqlite::types::Value::Text(k.as_str().to_string())));
        let events = stmt.query_map(rusqlite::params_from_iter(args), row_to_event)?;
        events.collect()
    }

    /// The shipper's read side: every event with seq > `after_seq`, in chain
    /// order. Map with `Event::to_shipped` to ship the backlog to a replica.
    pub fn events_since(&self, after_seq: i64) -> SqlResult<Vec<Event>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {} FROM event WHERE seq > ? ORDER BY seq", EVENT_COLUMNS))?;
        let events = stmt.query_map([after_seq], row_to_event)?;
        events.collect()
    }

    /// Every event, NEWEST FIRST, handed to `visit` one at a time until it
    /// returns false. Read only. For a reader that wants the recent end of
    /// the log only - the events of the last hour or week - and must not read
    /// every row of a long log to find them: rows are read lazily, so a visit
    /// that stops early stops the read too.
    pub fn visit_newest_first(&self, mut visit: impl FnMut(&Event) -> bool) -> SqlResult<()> {
        let mut stmt = self.conn.prepare(&format!("SELECT {} FROM event ORDER BY seq DESC", EVENT_COLUMNS))?;
        let mut rows = stmt.query_map([], row_to_event)?;
        for row in rows.by_ref() {
            if !visit(&row?) {
                break;
            }
        }
        Ok(())
    }
}
