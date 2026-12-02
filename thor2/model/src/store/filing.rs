use super::*;

/// Every live item, current single head, not a retraction tombstone, body
/// parses as a valid `Item` - as `(id, item)` pairs, in NO particular order
/// (unlike `live_items_from_projection`/`live_items_from_fold`'s own id-
/// sorted contract: nothing below needs that order, and sorting here would
/// only be paid for and thrown away).
///
/// FAILS OPEN: an unreadable log reads back as "no live items" rather than
/// an error. Deliberately, and differently from `declare`'s other store-
/// level checks (`find_near_duplicate`/`find_opposing_check`/`capacity`,
/// all of which propagate a read failure as `WriteError::Store` and refuse
/// the write): every condition built on this helper exists to stop a report
/// from being filed while real work sits undone, and a store this cannot
/// even read is not evidence that the work is undone - refusing on that
/// account would trade a maintenance question for a permanently wedged
/// project no evaluation could ever again be filed for. See this section's
/// own top-of-file doc comment.
pub(super) fn all_live_items(store: &EventStore) -> Vec<(String, Item)> {
    let read = if store.heads_projection_current() {
        live_items_from_projection(store)
    } else {
        live_items_from_fold(store)
    };
    read.unwrap_or_default()
}

/// Mirrors `serve::project::applies_to` exactly (an item with no project of
/// its own is global and applies everywhere; one that names a project
/// applies only inside it) - reimplemented rather than imported for the
/// identical reason every other function in this section is.
pub(super) fn project_applies_to(item_project: Option<&str>, checkout_project: Option<&str>) -> bool {
    item_project.is_none() || item_project == checkout_project
}

/// The trigger a serving carries at the session start block (`serve session-start`).
pub const SESSION_START_TRIGGER: &str = "session start";

/// The log seq of the last write that CHANGED the bindings of the item whose
/// events are `events` (oldest first), 0 when they never changed. Two writes
/// with the same bindings (a revise of the text or the falsifier) are no
/// change, however the list is ordered.
pub(super) fn bindings_changed_at(events: &[Event]) -> i64 {
    let key = |item: &Item| {
        let mut parts: Vec<String> = item.bindings.iter().filter_map(|b| serde_json::to_string(b).ok()).collect();
        parts.sort();
        parts
    };
    let mut last = 0;
    let mut before: Option<Vec<String>> = None;
    for event in events.iter().filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised)) {
        let Ok(item) = parse_body(&event.body) else { continue };
        let now = key(&item);
        if before.as_ref().is_some_and(|b| *b != now) {
            last = event.seq;
        }
        before = Some(now);
    }
    last
}

/// THE SESSIONS A FIRING COUNTS FROM TOWARD THE VERDICT DEBT. `servings` are
/// the (log seq, session) of the item's assistant firings since its last
/// attested verdict. A firing counts only while the place it fired at is still
/// a place the item is bound to, and nobody can judge one that is not
/// reports, four in one week: an item listed for a verdict because of
/// session-start firings although it was no longer pinned).
///
/// What the serving record holds decides how exactly that can be told. It holds
/// the trigger text only (a command, a file path, "session start" or nothing),
/// not which binding matched it, so:
/// - PRECISE where the record is enough: a session-start firing counts only
///   while the item is still pinned (an `Always` binding);
/// - FALLBACK for every other firing: one from before the item's last change
///   of bindings does not count (`bindings_changed_at`).
///   A revise that leaves the bindings as they are changes nothing here, so it
///   is no way to dodge a verdict. An item with fewer than `JUDGEMENT_DEBT_AFTER`
///   sessions is returned as it is: it cannot reach the debt either way.
pub fn counted_sessions(store: &EventStore, id: &str, servings: &[(i64, String)]) -> HashSet<String> {
    let all: HashSet<String> = servings.iter().map(|(_, s)| s.clone()).collect();
    if all.len() < JUDGEMENT_DEBT_AFTER {
        return all;
    }
    let Ok(events) = store.get_events_by_entity(id) else { return all };
    let changed = bindings_changed_at(&events);
    let pinned = show(store, id).is_ok_and(|item| item.bindings.iter().any(|b| matches!(b, Binding::Always)));
    let at_session_start: HashSet<i64> = events
        .iter()
        .filter(|e| e.kind == EventKind::ItemServed)
        .filter(|e| {
            serde_json::from_str::<crate::served::ItemServed>(&e.body).ok().and_then(|b| b.trigger).as_deref() == Some(SESSION_START_TRIGGER)
        })
        .map(|e| e.seq)
        .collect();
    servings
        .iter()
        .filter(|(seq, _)| *seq >= changed && (pinned || !at_session_start.contains(seq)))
        .map(|(_, session)| session.clone())
        .collect()
}

/// Mirrors `serve::usefulness::served_since_last_verdict` exactly: how many
/// times each item has fired (`ItemServed`, stamped by `ASSISTANT_DELIVERY_
/// ACTOR`) since its own last ATTESTED verdict (an `ItemMarkedUseful`/
/// `ItemMarkedNoise` resets the count to zero only when its recorded
/// verification says it was made through an attested THOR call,
/// `attested_write_seqs` - D9; from any audience - a verdict is about the
/// item, not the audience). Fails open to an empty map, the same stance
/// `all_live_items` takes and for the same reason.
pub(super) fn served_since_last_verdict_local(store: &EventStore) -> HashMap<String, usize> {
    let Ok(events) = store.firings_and_verdicts() else { return HashMap::new() };
    let attested = attested_write_seqs(store);
    // Counted once per session: the sessions served since the last
    // verdict, and only the firings that still count (`counted_sessions`).
    let mut servings: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for (seq, kind, id, actor, session) in events {
        match kind {
            EventKind::ItemServed if actor == ASSISTANT_DELIVERY_ACTOR => {
                servings.entry(id).or_default().push((seq, session));
            }
            EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise if attested.contains(&seq) => {
                servings.insert(id, Vec::new());
            }
            _ => {}
        }
    }
    servings.into_iter().map(|(id, list)| { let n = counted_sessions(store, &id, &list).len(); (id, n) }).collect()
}

/// How many live, non-pinned items THIS project owes a verdict on right now,
/// store-wide - mirrors `serve::usefulness::judgement_debt_counts`'s own
/// `in_project` half exactly (threshold, pinned exclusion, project scoping all
/// identical), reimplemented for the identical reason every other function
/// in this section is. No longer what the filing gate refuses on (see
/// `evaluation_judgement_owed` below); kept as the store-wide count the
/// filing receipt reports, so a report that files is still told how much
/// stays owed elsewhere.
pub fn judgement_debt_in_project(store: &EventStore, project: Option<&str>) -> Vec<String> {
    let served = served_since_last_verdict_local(store);
    let live = all_live_items(store);
    let live_by_id: HashMap<&str, &Item> = live.iter().map(|(id, it)| (id.as_str(), it)).collect();
    let mut owed: Vec<String> = served
        .into_iter()
        .filter(|(_, count)| *count >= JUDGEMENT_DEBT_AFTER)
        .filter_map(|(id, _)| live_by_id.get(id.as_str()).map(|it| (id, *it)))
        .filter(|(_, it)| !it.bindings.iter().any(|b| matches!(b, Binding::Always)))
        .filter(|(_, it)| project_applies_to(it.project.as_deref(), project))
        .map(|(id, _)| id)
        .collect();
    owed.sort();
    owed
}

// ------------------------------------------------ the filing context
//
// WHY A FILING NEEDS ONE. an evaluation report could be written
// by anything that could reach the store: a second JSON-RPC client, a script,
// the model CLI, an older binary. Measured on a store copy: a side-door client
// filed "eval-fxp-2026-09-28" and the receipt said no verdict was required,
// because no hook record said which session filed it. A report like that can
// never count - the Stop hook only accepts one whose
// filing call is in the evaluating session's own transcript - so the writer
// refuses it as the friendly first line.
//
// WHAT THE WRITER CAN KNOW (K21, F2). While the filing call runs, its own
// tool_result and hook attachment do not exist yet, so the writer never asks
// for them and never waits. It refuses only on POSITIVE evidence of a side
// door (`serve::attest::check_call_in_flight`), and it needs the open
// evaluation start record of the filing session and the report's project,
// read from the log. Everything the gate COUNTS - a verdict on the judgement
// list, a write to a rule on the batch or the A4 list - is judged by its
// RECORDED attestation: those calls finished earlier, and the
// session's Stop recorded each one. A write of the filing turn has no record
// yet and counts as not yet attested; the refusal says to end the turn once.

/// What a write that files an evaluation report brings. Built only by the
/// tool server's remember and revise (and, by the validator
/// that recomputes the filing). A write with none - the model CLI, a replica's
/// drain, a one-off binary, a call that is a side door - is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingContext {
    /// What the tool server saw of the filing call while it ran:
    /// `INFLIGHT_SEEN` or `INFLIGHT_UNSEEN`. Never a side door.
    pub inflight: String,
    /// The open evaluation start record of the filing session and the
    /// report's project: its frozen lists are what the filing is held to.
    pub start: EvaluationStart,
    /// THOR's own open points as that start's machine pass left them: the
    /// blockers that hold rules of the project, each with its subject and the
    /// rules it holds (`Frozen::machine`). A rule held by one is settled for
    /// this evaluation and holds no filing.
    pub blockers: Vec<MachinePoint>,
    /// Whether the report must carry a `THOR-CHANGE:` line. Set by the caller
    /// that knows whether the evaluation has anything to do; `new` leaves it
    /// off.
    pub thor_change_required: bool,
}

impl FilingContext {
    /// The context of a filing call the tool server saw as `inflight`
    /// (`Att::inflight`) for the evaluation `start` records. `None` when the
    /// call is a side door: that gives no context, and the filing is refused.
    pub fn new(inflight: &str, start: EvaluationStart) -> Option<Self> {
        if inflight != INFLIGHT_SEEN && inflight != INFLIGHT_UNSEEN {
            return None;
        }
        let blockers = start.frozen.machine.as_ref().map(|m| m.points.clone()).unwrap_or_default();
        Some(FilingContext { inflight: inflight.to_string(), start, blockers, thor_change_required: false })
    }
}

impl FilingContext {
    /// This context with the `THOR-CHANGE:` line required (or not).
    pub fn requiring_thor_change(mut self, required: bool) -> Self {
        self.thor_change_required = required;
        self
    }
}

/// A refusal as the one sentence a tool prints: `REFUSED: <problem>. <fix>.`
pub fn refusal_sentence(refusal: &Refusal) -> String {
    format!("REFUSED: {}. {}.", refusal.problem, refusal.fix)
}

/// The refusal of an evaluation report that is not coming through a THOR tool
/// call Claude Code made - `why` says what gave it away. The same sentence
/// for every writer: the tool server on a side door, the model CLI, the store
/// itself for a write with no filing context.
pub fn unattested_filing_refusal(why: &str) -> Refusal {
    Refusal {
        problem: format!(
            "this evaluation report is not coming through a THOR tool call that both Claude Code and THOR's hook saw \
             ({why}), so it could never count - the Stop hook only accepts a report whose filing call is in this \
             session's own transcript. Nothing was written"
        ),
        fix: "File it with the THOR tool itself, not a script, a second client, the model CLI or an older binary: if \
              mcp__thor__remember is not loaded yet, load it with ToolSearch, query \
              \"select:mcp__thor__remember,mcp__thor__revise,mcp__thor__mark\", then call it with the same arguments"
            .to_string(),
    }
}

/// The refusal of an evaluation report for a project the filing session has
/// no evaluation open for. There is then nothing to file: a report is filed
/// for an evaluation THOR started, and is held to the lists that start froze.
pub fn no_open_evaluation_refusal(store: &EventStore, session: &str, project: &str) -> Refusal {
    let newest = evaluation_starts_of_session(store, session).into_iter().filter(|s| s.frozen.project == project).max_by_key(|s| s.seq);
    let detail = match newest {
        None => "THOR's log holds no start record for it".to_string(),
        Some(start) => match &start.frozen.void {
            Some(void) => format!(
                "its last one, '{}', is void: '{}' was changed at log seq {} outside an attested THOR call of it ({})",
                start.id, void.id, void.seq, void.door
            ),
            None if start.frozen.is_superseded() => format!(
                "its last one, '{}', was superseded: {}",
                start.id,
                start.frozen.superseded.as_ref().map(superseded_words).unwrap_or_default()
            ),
            None if own_report_filed(store, &start) => format!("its last one, '{}', already has its report on file", start.id),
            None => format!("its last one, '{}', is older than {EVALUATION_OPEN_HOURS} hours and closed", start.id),
        },
    };
    Refusal {
        problem: format!(
            "this evaluation report cannot be filed: no evaluation of '{project}' is open in this session ({detail}). A \
             report is filed for an evaluation THOR started, and is held to the lists that start froze. Nothing was written"
        ),
        fix: "There is nothing to file now, so file nothing. An evaluation starts when THOR's Stop hook asks for one at \
              the end of a turn (its ask carries the start note) or when the owner types /thor-eval; do what that start \
              note lists, then file the report in that same session"
            .to_string(),
    }
}
