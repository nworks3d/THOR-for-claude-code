use super::*;

pub(crate) const EVENT_COLUMNS: &str = "seq, event_uuid, session_id, lineage_id, actor, kind, entity_id, \
                             parent_rev, body, body_ch, prev_hash, this_hash";

pub(crate) fn row_to_event(row: &rusqlite::Row) -> rusqlite::Result<Event> {
    // `kind` is read through `get_ref` (a borrowed `&str` straight off the
    // column, no allocation) instead of `get::<_, String>` - the column value
    // exists only to be matched against `EventKind::from_name` and thrown away
    // immediately after, so the allocation `get::<_, String>` would do on
    // EVERY row (this runs once per row of the whole log, not just the head
    // set) was pure waste. Every other field is returned to the caller, so it
    // still needs its own owned `String`.
    let kind_str: &str = row.get_ref(5)?.as_str()?;
    Ok(Event {
        seq: row.get(0)?,
        event_uuid: row.get(1)?,
        session_id: row.get(2)?,
        lineage_id: row.get(3)?,
        actor: row.get(4)?,
        kind: EventKind::from_name(kind_str).ok_or(rusqlite::Error::InvalidQuery)?,
        entity_id: row.get(6)?,
        parent_rev: row.get(7)?,
        body: row.get(8)?,
        body_ch: row.get(9)?,
        prev_hash: row.get(10)?,
        this_hash: row.get(11)?,
    })
}

/// One row the binding projection (`item_binding`) wants out of an item
/// body: which shape (`moment`/`target`/`always`), the moment's action string
/// or the target's raw value, and the target's own kind when there is one.
pub(crate) struct BindingRow {
    pub(crate) kind: &'static str,
    pub(crate) value: Option<String>,
    pub(crate) target_kind: Option<String>,
}

/// Pull every binding row out of an item body, generically - `core` never
/// depends on crate `model` (the reverse dependency runs the other way), so
/// this reads the JSON structurally instead of through `model::item::Binding`.
/// Mirrors that type's own (default, externally-tagged) wire shape exactly:
/// `"always"` (a bare string), `{"moment":"<action>"}`, or
/// `{"target":{"kind":"<kind>","value":"<value>"}}` - pinned against the real
/// shape by `model`'s own round-trip tests (`model/src/item/tests.rs`) and by this
/// module's `item_binding_rows_match_the_real_wire_shape` test below. A body
/// with no `bindings` array, or one that does not parse at all, yields no
/// rows rather than an error - this is a read path, not a write path, same as
/// every other reader on this boundary.
pub(crate) fn extract_binding_rows(body: &str) -> Vec<BindingRow> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else { return Vec::new() };
    let Some(bindings) = value.get("bindings").and_then(|b| b.as_array()) else { return Vec::new() };
    let mut out = Vec::new();
    for binding in bindings {
        if let Some(s) = binding.as_str() {
            if s == "always" {
                out.push(BindingRow { kind: "always", value: None, target_kind: None });
            }
            continue;
        }
        let Some(obj) = binding.as_object() else { continue };
        if let Some(action) = obj.get("moment").and_then(|m| m.as_str()) {
            out.push(BindingRow { kind: "moment", value: Some(action.to_string()), target_kind: None });
            continue;
        }
        if let Some(target) = obj.get("target").and_then(|t| t.as_object()) {
            let tk = target.get("kind").and_then(|k| k.as_str()).map(str::to_string);
            let val = target.get("value").and_then(|v| v.as_str()).map(str::to_string);
            if let Some(tk) = tk {
                out.push(BindingRow { kind: "target", value: val, target_kind: Some(tk) });
            }
        }
    }
    out
}

pub(crate) fn next_seq(conn: &Connection) -> SqlResult<i64> {
    conn.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM event", [], |row| row.get(0))
}

pub(crate) fn last_hash(conn: &Connection) -> SqlResult<String> {
    // "" is the genesis prev_hash and is returned ONLY for a genuinely empty
    // log. Every other error (BUSY, IO error, corruption) propagates: mapping
    // it to "" would durably commit a forged chain break.
    let result = conn.query_row(
        "SELECT this_hash FROM event ORDER BY seq DESC LIMIT 1",
        [],
        |row| row.get::<_, String>(0),
    );
    match result {
        Ok(hash) => Ok(hash),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// The hole-proof "contiguous tip": (contiguous_seq, tip_hash) where
/// contiguous_seq is the highest N such that EVERY seq 1..=N is present (never
/// MAX(seq) - a gap above a hole must not be reported as reached), and tip_hash
/// is the this_hash at that seq. (0, "") for an empty log or a gap from the very
/// start. The predicate `e.seq == COUNT(x.seq <= e.seq)` holds exactly when the
/// prefix 1..=e.seq is dense; MAX over those rows is the contiguous frontier.
pub(crate) fn contiguous_tip_conn(conn: &Connection) -> SqlResult<(i64, String)> {
    // contiguous_seq = the highest N such that every seq 1..=N is present.
    // Robust against an externally-injected non-positive seq: a seq <= 0 must
    // NEITHER mask a real hole above it NOR sink a clean 1..K prefix to 0, so the
    // whole computation is scoped to seq >= 1. Fast on the healthy path: when the
    // positive seqs are already dense from 1 (MAX == COUNT over seq >= 1) the
    // frontier is just MAX (index-only); only a genuine hole falls through to the
    // first-gap scan, which MIN short-circuits at the lowest gap (so it is cheap
    // exactly when a low hole would make a COUNT(x.seq <= e.seq) form quadratic).
    let cseq: i64 = conn.query_row(
        "SELECT CASE \
           WHEN NOT EXISTS (SELECT 1 FROM event WHERE seq = 1) THEN 0 \
           WHEN (SELECT MAX(seq) FROM event WHERE seq >= 1) \
              = (SELECT COUNT(*) FROM event WHERE seq >= 1) \
             THEN (SELECT MAX(seq) FROM event WHERE seq >= 1) \
           ELSE (SELECT MIN(e.seq) FROM event e WHERE e.seq >= 1 \
                 AND NOT EXISTS (SELECT 1 FROM event n WHERE n.seq = e.seq + 1)) \
         END",
        [],
        |r| r.get(0),
    )?;
    if cseq == 0 {
        return Ok((0, String::new()));
    }
    let hash: String =
        conn.query_row("SELECT this_hash FROM event WHERE seq = ?", [cseq], |r| r.get(0))?;
    Ok((cseq, hash))
}

pub(crate) fn this_hash_at(conn: &Connection, seq: i64) -> SqlResult<Option<String>> {
    match conn.query_row("SELECT this_hash FROM event WHERE seq = ?", [seq], |r| {
        r.get::<_, String>(0)
    }) {
        Ok(h) => Ok(Some(h)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn query_all_events(conn: &Connection) -> SqlResult<Vec<Event>> {
    let mut stmt = conn.prepare(&format!("SELECT {} FROM event ORDER BY seq", EVENT_COLUMNS))?;
    let events = stmt.query_map([], row_to_event)?;
    events.collect()
}

pub(crate) fn query_events_by_entity(conn: &Connection, entity_id: &str) -> SqlResult<Vec<Event>> {
    let mut stmt = conn
        .prepare(&format!("SELECT {} FROM event WHERE entity_id = ? ORDER BY seq", EVENT_COLUMNS))?;
    let events = stmt.query_map([entity_id], row_to_event)?;
    events.collect()
}

/// Insert one event on a handle that ALREADY holds the immediate (RESERVED)
/// write lock. seq and prev_hash are read on that same handle, inside the
/// transaction: two writers can therefore never observe the same
/// MAX(seq)/last hash and race each other. The caller commits.
// Each argument is a different input of one operation, passed as they are by its 6 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_event(
    conn: &Connection,
    session_id: &str,
    lineage_id: &str,
    actor: &str,
    kind: EventKind,
    entity_id: &str,
    parent_rev: Option<&str>,
    body: &str,
) -> anyhow::Result<Event> {
    let event_uuid = Uuid::new_v4().to_string();
    let body_ch = canonicalize_body(body);

    // Normalize an empty parent_rev to "no parent": an empty string is not a
    // valid rev (revs are 64-hex sha256 hashes), and leaving Some("") around
    // would alias with None in the canonical (both frame to "0:"). Coercing it
    // here keeps the empty-parent state unrepresentable end to end (stored NULL,
    // hashed as no-parent), so None and Some("") can never denote two events.
    let parent_rev = parent_rev.filter(|p| !p.is_empty());

    let seq = next_seq(conn)?;
    let prev_hash = last_hash(conn)?;

    let canonical = canonical_repr_parts(kind, entity_id, parent_rev, &body_ch);
    let this_hash = hash_event(&prev_hash, &canonical);

    conn.execute(
        "INSERT INTO event (seq, event_uuid, session_id, lineage_id, actor, kind, entity_id,
         parent_rev, body, body_ch, prev_hash, this_hash) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            seq,
            &event_uuid,
            session_id,
            lineage_id,
            actor,
            kind.as_str(),
            entity_id,
            parent_rev,
            body,
            &body_ch,
            &prev_hash,
            &this_hash
        ],
    )?;

    // Recall projection, SAME transaction as the append: the FTS index can
    // never be more or less current than the log it indexes.
    conn.execute(
        "INSERT INTO event_fts(rowid, body_ch) VALUES (?, ?)",
        params![seq, &body_ch],
    )?;

    // Heads projection (M2), SAME transaction. Incremental when the
    // projection is exactly one event behind; any gap (fresh table, a store
    // written by a pre-M2 binary, a bulk path that bypassed append) triggers
    // a full in-transaction rebuild - amortized once, and the projection can
    // never advance from a wrong base.
    let tip: i64 = conn
        .query_row("SELECT v FROM projection_meta WHERE k = 'tip_seq'", [], |r| r.get(0))
        .unwrap_or(0);
    if tip == seq - 1 {
        EventStore::apply_projection_delta(
            conn, seq, kind, entity_id, parent_rev, body, &this_hash,
        )?;
        conn.execute(
            "INSERT INTO projection_meta (k, v) VALUES ('tip_seq', ?)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![seq],
        )?;
    } else {
        EventStore::rebuild_projection(conn)?;
    }

    Ok(Event {
        seq,
        event_uuid,
        session_id: session_id.to_string(),
        lineage_id: lineage_id.to_string(),
        actor: actor.to_string(),
        kind,
        entity_id: entity_id.to_string(),
        parent_rev: parent_rev.map(|s| s.to_string()),
        body: body.to_string(),
        body_ch,
        prev_hash,
        this_hash,
    })
}
