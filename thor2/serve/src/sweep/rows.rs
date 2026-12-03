use super::*;

pub(crate) fn excerpt(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        format!("{}...", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

/// A call as an example shows it: the command, the file, or the tool.
pub fn call_excerpt(row: &CallRow) -> String {
    let named = |field: &str| row.input.get(field).and_then(|v| v.as_str()).map(str::to_string);
    let what = named("command")
        .or_else(|| named("file_path").map(|f| format!("{} {f}", row.tool)))
        .or_else(|| named("prompt").map(|p| format!("{}: {p}", row.tool)))
        .unwrap_or_else(|| format!("{} {}", row.tool, row.input));
    excerpt(&what, CALL_EXCERPT)
}

pub(crate) fn call_key(row: &CallRow) -> String {
    fnv(&format!("{}\u{1}{}\u{1}{}", row.tool, row.cwd, row.input))
}

pub(crate) fn short_id(id: &str) -> String {
    let n = id.chars().count();
    id.chars().skip(n.saturating_sub(8)).collect()
}

pub(crate) fn occ_of(row: &CallRow) -> Occ {
    Occ { id: short_id(&row.id), t: row.t, s: row.s.clone(), r: row.r.clone(), ok: row.ok, b: row.b.clone() }
}

/// Add one occurrence to a hit (once per call id), keeping the latest.
pub(crate) fn add_occ(hit: &mut Hit, occ: Occ) {
    if hit.occ.iter().any(|o| o.id == occ.id) {
        return;
    }
    hit.n += 1;
    hit.occ.push(occ);
    hit.occ.sort_by_key(|o| o.t);
    if hit.occ.len() > OCC_KEPT {
        hit.occ.remove(0);
    }
}

// ------------------------------------------------------------- the sweep run

/// How a run is bounded and what it is allowed to do.
#[derive(Debug, Clone)]
pub struct Opts {
    pub budget: Duration,
    /// Start over: forget what was swept.
    pub full: bool,
    pub now: i64,
}

impl Opts {
    pub fn new(budget: Duration) -> Self {
        Opts { budget, full: false, now: crate::time::now_unix() }
    }
}

/// The refusing rules of the store by id, with their fingerprints.
pub(crate) fn refusing_rules_of(store: &EventStore) -> anyhow::Result<BTreeMap<String, (String, bool)>> {
    Ok(crate::live::live_items(store)?
        .into_iter()
        .filter(|li| can_refuse(&li.item))
        .map(|li| (li.id, (fingerprint(&li.item), is_owner_approval(&li.item))))
        .collect())
}

/// What a run covered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covered {
    pub calls_replayed: u64,
    pub replies_replayed: u64,
    pub rules_replayed: usize,
    /// Everything the run set out to do was done.
    pub complete: bool,
}

/// A run's whole answer.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub calls: Vec<RuleLine>,
    pub answers: Vec<RuleLine>,
    pub rows: u64,
    pub reply_rows: u64,
    /// The user switched recording off (`install --set-recording off`): the
    /// corpus is not being kept, so an empty report means no data, not no finding.
    pub recording_off: bool,
    /// Why this run could not keep its state (another run holds it, it cannot be read or
    /// written): the lines are the state as it stood on disk, and this run's work is lost.
    pub state_error: Option<String>,
    pub covered: Covered,
    pub took_ms: u128,
}

impl Report {
    pub fn flagged_rules(&self) -> Vec<&RuleLine> {
        self.calls.iter().filter(|l| l.flagged()).collect()
    }

    pub fn flagged_answers(&self) -> Vec<&RuleLine> {
        self.answers.iter().filter(|l| l.flagged()).collect()
    }
}

/// One rule's (or answer-rulebook entry's) result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLine {
    pub id: String,
    /// Distinct calls (replies) it would refuse (fire on).
    pub refuses: usize,
    /// How many corpus rows were tried.
    pub of: u64,
    /// How many of the refused ran fine (see the module doc).
    pub ran_fine: usize,
    /// How many of them THOR's hook refused at the time too.
    pub refused_then: usize,
    pub owner_approval: bool,
    /// How many of the refused ran fine too, but before the rule stood last,
    /// or in a session no hook was alive in: not evidence, so not counted.
    pub uncounted: usize,
    /// When the rule last changed (unix seconds), when the log can tell.
    pub changed: Option<i64>,
    /// One line per example, those that ran fine first.
    pub examples: Vec<String>,
}

impl RuleLine {
    pub fn flagged(&self) -> bool {
        self.ran_fine > 0 && !self.owner_approval
    }
}

/// The unix time a log position was written, read off the nearest earlier
/// event that carries a time (a serving, a refusal or a stand-aside). An
/// event has no time of its own. `None` when none is near.
pub fn time_of_seq(store: &EventStore, seq: i64) -> Option<i64> {
    for s in (seq.saturating_sub(400)..=seq).rev() {
        let Ok(Some(event)) = store.get_event_by_seq(s) else { continue };
        if !matches!(event.kind, EventKind::ItemServed | EventKind::GateRefused | EventKind::GateStoodAside) {
            continue;
        }
        let body = serde_json::from_str::<Value>(&event.body).unwrap_or(Value::Null);
        let when = body.get("served_at").or_else(|| body.get("at")).and_then(|v| v.as_str());
        if let Some(t) = when.and_then(crate::time::unix_from_iso8601) {
            return Some(t);
        }
    }
    None
}

/// When the rule was last REVISED: the time of its newest revised event, its
/// creation not counted. `None` when it was never revised or cannot be told.
pub fn last_revised_at(store: &EventStore, id: &str) -> Option<i64> {
    let events = store.get_events_by_entity(id).ok()?;
    let last = events.iter().rev().find(|e| e.kind == EventKind::FactRevised)?;
    time_of_seq(store, last.seq)
}

/// When the rule last changed: the time of its newest created or revised
/// event. `None` when it cannot be told.
pub fn rule_changed_at(store: &EventStore, id: &str) -> Option<i64> {
    let events = store.get_events_by_entity(id).ok()?;
    let last = events.iter().rev().find(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised))?;
    time_of_seq(store, last.seq)
}
