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

/// A write to an item on an evaluation's frozen lists (or to its start
/// record) made outside an attested THOR call of that evaluation (D10): which
/// item, at which log seq, and through which door. Kept on the start record
/// once the evaluation is closed for it (`Frozen::void`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenVoid {
    pub id: String,
    pub seq: i64,
    pub door: String,
}

/// What a filing is told when an item of its evaluation's lists was changed
/// behind it (D10). The evaluation is closed; a fresh one has to start.
pub fn changed_behind_refusal(void: &FrozenVoid) -> Refusal {
    Refusal {
        problem: format!(
            "'{}' was changed at log seq {} outside an attested THOR call of this evaluation ({}). An evaluation whose \
             list was changed behind it cannot count. The next Stop starts a fresh evaluation with a fresh list",
            void.id, void.seq, void.door
        ),
        fix: "Nothing was written, and this evaluation is closed. End this turn: while the evaluation is still due, \
              THOR's Stop hook starts it again and its start note lists what is yours to do - then file the report with \
              the THOR tool itself. Change a listed item only with the THOR tools, inside the evaluating session"
            .to_string(),
    }
}

/// What a side-door write to an item on an open evaluation's frozen lists is
/// told, on the spot (D10): nothing is written, so the evaluation stands.
pub fn frozen_side_door_refusal(id: &str, start: &EvaluationStart, door: &str) -> Refusal {
    Refusal {
        problem: format!(
            "'{id}' is on the frozen lists of an open evaluation of '{}' ('{}', session {}), and this write is coming \
             from outside an attested THOR call ({door}). An evaluation whose list was changed behind it cannot count, \
             so nothing was written",
            start.frozen.project, start.id, start.frozen.session
        ),
        fix: "Make this change with the THOR tool itself, inside Claude Code, in the session that runs the evaluation \
              - not a script or a second client: if the tool is not loaded yet, load it with ToolSearch, query \
              \"select:mcp__thor__remember,mcp__thor__revise,mcp__thor__retract,mcp__thor__mark\". Or make it after \
              that evaluation's report is filed"
            .to_string(),
    }
}

/// What the filing gate tells a session whose own writes of this turn are
/// not verified yet.
pub const TURN_NOT_ENDED: &str =
    "the verdicts you gave in this turn are checked when the turn ends - end the turn once, then file again";

/// How one write stands against an evaluation by `session` - read from the
/// write's own event and its RECORDED verification, never a live transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteDoor {
    /// By one of THOR's own actors (`RESERVED_ACTORS`): the machine pass, a
    /// retest, the attester. Never a side door.
    Machine,
    /// Recorded as an attested THOR call of the evaluating session (made by
    /// its subagent `agent_id`, when one made it).
    Attested { agent_id: Option<String> },
    /// Stamped as a THOR call of the evaluating session and not verified yet:
    /// the session's next Stop records it.
    Pending,
    /// Recorded as an attested THOR call of ANOTHER session. Never a
    /// side door: it voids nothing, and an item it changed on an evaluation's
    /// lists counts as settled by that session (credited to it in the machine
    /// section). Field case two sessions evaluated one project at
    /// once, and the first one's attested edits voided the other's evaluation.
    OtherSession { session: String, agent_id: Option<String> },
    /// Stamped as a THOR call of another session and not verified yet: the
    /// evaluating session's next Stop checks it against that session's
    /// transcript (`serve::attest::record_foreign_write_verifications`).
    OtherSessionPending { session: String },
    /// Outside an attested THOR call of the evaluating session: the door.
    Outside(String),
}

/// `WriteDoor` of `event`, given the recorded verifications of its entity
/// (`recorded_write_verdicts`).
pub fn write_door(event: &Event, verdicts: &HashMap<i64, WriteVerdict>, session: &str) -> WriteDoor {
    if RESERVED_ACTORS.contains(&event.actor.as_str()) {
        return WriteDoor::Machine;
    }
    if let Some(verdict) = verdicts.get(&event.seq) {
        return if verdict.attested && verdict.session == session {
            WriteDoor::Attested { agent_id: verdict.agent_id.clone() }
        } else if verdict.attested {
            WriteDoor::OtherSession { session: verdict.session.clone(), agent_id: verdict.agent_id.clone() }
        } else {
            WriteDoor::Outside(format!("not an attested THOR call: {}", verdict.why))
        };
    }
    let Some(att) = att_of(&event.body) else {
        return WriteDoor::Outside(format!(
            "written by '{}' with no stamp of THOR's tool server - the command line, a repair tool or an older build",
            event.actor
        ));
    };
    if att.inflight.as_deref() == Some(INFLIGHT_SIDE_DOOR) {
        return WriteDoor::Outside(format!("a side door: {}", att.side_door.as_deref().unwrap_or("no reason recorded")));
    }
    if att.tool_use_id.as_deref().is_none_or(str::is_empty) {
        return WriteDoor::Outside("no toolUseId in the call's _meta".to_string());
    }
    if event.session_id != session {
        // A stamp with no session of its own ("mcp" from a tool server with no
        // session hint, "cli") can never be checked against a transcript.
        if matches!(event.session_id.as_str(), "" | "mcp" | "cli") {
            return WriteDoor::Outside(format!("a THOR call of another session, {}", event.session_id));
        }
        return WriteDoor::OtherSessionPending { session: event.session_id.clone() };
    }
    WriteDoor::Pending
}

/// The kinds of event that change an item: the ones D10 counts as a write to
/// a frozen item. A verdict (`mark`) is not one - it is judged on its own.
pub(super) fn changes_an_item(kind: EventKind) -> bool {
    moves_the_head(kind) || kind == EventKind::FactReprojected
}

/// Every id on `start`'s frozen lists - judgement, batch, A4 list, disputes to
/// verify, the occupants of its crowded places - once each, in that order.
pub fn frozen_ids(start: &EvaluationStart) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    start
        .frozen
        .judgement
        .iter()
        .chain(start.frozen.reread.iter())
        .chain(start.frozen.batch())
        .chain(start.frozen.a4_list())
        .chain(start.frozen.dispute_list().iter().map(|d| &d.id))
        .chain(start.frozen.outranked.iter().flat_map(|p| p.occupants.iter()))
        .filter(|id| seen.insert(id.as_str()))
        .cloned()
        .collect()
}

/// The writes to `start`'s frozen items, and to its start record, in its
/// window: after the start, up to log seq `until` (`None`: the log's tip).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrozenWrites {
    /// Made outside an attested THOR call of the evaluation, oldest first:
    /// each one voids it (D10).
    pub outside: Vec<FrozenVoid>,
    /// Made through a THOR call of the evaluating session that is not
    /// verified yet, as (id, log seq): they count once the turn has ended.
    pub pending: Vec<(String, i64)>,
    /// Made through an attested THOR call of ANOTHER session, as (id, log
    /// seq, that session), oldest first: never a void - the item
    /// counts as settled by that session.
    pub foreign: Vec<(String, i64, String)>,
    /// Stamped as a THOR call of another session and not verified yet, as
    /// (id, log seq, that session): the evaluating session's next Stop checks
    /// each one. Neither a void nor a credit until then.
    pub foreign_pending: Vec<(String, i64, String)>,
}

/// `FrozenWrites` of `start`. Reads each frozen id's own events (indexed),
/// never the whole log. An id whose events cannot be read is skipped: an
/// unreadable log is not evidence of a side door.
pub fn frozen_writes_in_window(store: &EventStore, start: &EvaluationStart, until: Option<i64>) -> FrozenWrites {
    frozen_writes_judged(store, start, until, until)
}

/// `frozen_writes_in_window` for the writes up to log seq `until`, each judged
/// by the verifications recorded up to `judged_until` (`None`: every one on
/// the log now). The Stop-time validator judges the writes of a
/// filing's window by every verification recorded since - its own Stop
/// completes them first - while the filing gate itself only knew the ones
/// recorded before it.
pub fn frozen_writes_judged(
    store: &EventStore,
    start: &EvaluationStart,
    until: Option<i64>,
    judged_until: Option<i64>,
) -> FrozenWrites {
    let session = start.frozen.session.as_str();
    let mut found = FrozenWrites::default();
    let mut ids = frozen_ids(start);
    ids.push(start.id.clone());
    for id in ids {
        let Ok(events) = store.get_events_by_entity(&id) else { continue };
        let judged: Vec<Event> = events.iter().filter(|e| judged_until.is_none_or(|u| e.seq <= u)).cloned().collect();
        let verdicts = recorded_write_verdicts(&judged);
        let events: Vec<Event> = events.into_iter().filter(|e| until.is_none_or(|u| e.seq <= u)).collect();
        for event in events.iter().filter(|e| e.seq > start.frozen.started_seq && changes_an_item(e.kind)) {
            match write_door(event, &verdicts, session) {
                WriteDoor::Machine | WriteDoor::Attested { .. } => {}
                WriteDoor::Pending => found.pending.push((id.clone(), event.seq)),
                WriteDoor::OtherSession { session: other, .. } => found.foreign.push((id.clone(), event.seq, other)),
                WriteDoor::OtherSessionPending { session: other } => {
                    found.foreign_pending.push((id.clone(), event.seq, other))
                }
                WriteDoor::Outside(door) => found.outside.push(FrozenVoid { id: id.clone(), seq: event.seq, door }),
            }
        }
    }
    found.outside.sort_by_key(|w| w.seq);
    found.pending.sort_by_key(|(_, seq)| *seq);
    found.foreign.sort_by_key(|(_, seq, _)| *seq);
    found.foreign_pending.sort_by_key(|(_, seq, _)| *seq);
    found
}

/// The other session whose attested THOR call last changed `id` in `start`'s
/// window, with that write's log seq - the session an item on the lists is
/// credited to. `None` when no other session's attested write
/// changed it, or when this session changed it again after that.
pub fn credited_to_other_session(store: &EventStore, start: &EvaluationStart, id: &str) -> Option<(String, i64)> {
    let events = store.get_events_by_entity(id).ok()?;
    credited_in(&events, start.frozen.started_seq, &start.frozen.session)
}

/// `credited_to_other_session` over one entity's events (oldest first).
pub(super) fn credited_in(events: &[Event], started_seq: i64, session: &str) -> Option<(String, i64)> {
    let verdicts = recorded_write_verdicts(events);
    let mut last = events.iter().filter(|e| e.seq > started_seq && changes_an_item(e.kind)).filter(|e| {
        !RESERVED_ACTORS.contains(&e.actor.as_str())
    });
    match last.next_back().map(|e| (e.seq, write_door(e, &verdicts, session))) {
        Some((seq, WriteDoor::OtherSession { session: other, .. })) => Some((other, seq)),
        _ => None,
    }
}

/// The open evaluation of any session whose frozen lists hold `id` - for the
/// tool server's on-the-spot refusal of a side-door write to a frozen item.
/// The newest one when several do.
pub fn open_evaluation_freezing(store: &EventStore, id: &str) -> Option<EvaluationStart> {
    let events = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised], 0).ok()?;
    let now = now_unix_secs();
    let mut newest_per_key: HashMap<(String, String), EvaluationStart> = HashMap::new();
    for start in starts_in(&events) {
        newest_per_key.insert((start.frozen.session.clone(), start.frozen.project.clone()), start);
    }
    newest_per_key
        .into_values()
        .filter(|s| s.id == id || frozen_ids(s).iter().any(|frozen| frozen == id))
        .filter(|s| evaluation_still_open(store, s, now))
        .max_by_key(|s| s.seq)
}

/// What the filing gate answers while THOR's machine pass has not finished
/// for this evaluation (its start record holds no batch yet).
pub const STILL_DECIDING: &str =
    "THOR is still deciding the old rules - end this turn once and the start note will list what is yours to do";

/// THE GATE ITSELF. `None` for every write that is not an evaluation report
/// (`item.kind != Kind::Report`, or a `Report` with no
/// `EVALUATION_REPORT_TAG`) - untouched. For one that is, every condition is
/// computed fresh from the event log; `Some(refusal)` names every condition
/// that is not yet met, with the concrete action that settles it, never just
/// the first one found (the same "collect every problem, not just the first"
/// stance `gate::declare_inner`'s own doc comment explains and measures).
///
/// IN ORDER:
/// - `ctx: None` - the write brings no filing context (`FilingContext`): the
///   model CLI, a replica's drain, a one-off binary, a test without an
///   attested fixture, the tool server on a side door. REFUSED, never waived:
///   such a report could never count.
/// - the evaluation is void, or an item on its frozen lists (or its start
///   record) was written in its window outside an attested THOR call of the
///   evaluating session and not by one of THOR's own actors (D10): refused -
///   an evaluation whose list was changed behind it cannot count. The tool
///   server then closes the start record as void (`record_evaluation_void`).
/// - THOR's machine pass has not finished (the start record holds no batch:
///   the hook was killed between its two writes): nothing can be filed yet,
///   and the session's next Stop finishes the pass.
/// - the frozen judgement list (`evaluation_judgement_owed`) and the frozen
///   batch and A4 list (`evaluation_frozen_batch_owed`) are settled. Only the
///   frozen ids are read. Every verdict and every write that settles one is
///   judged by its RECORDED attestation; a write of the filing turn has none
///   yet, counts as not yet attested, and the refusal says to end the turn
///   once (`TURN_NOT_ENDED`).
pub(super) fn check_evaluation_report_filing(store: &EventStore, item: &Item, ctx: Option<&FilingContext>) -> Option<Refusal> {
    if !gate::is_evaluation_report(item) {
        return None;
    }
    let Some(ctx) = ctx else {
        return Some(unattested_filing_refusal(
            "this write carries no filing context: no THOR tool call with an open evaluation behind it is making it",
        ));
    };
    let start = &ctx.start;
    if item.project.as_deref() != Some(start.frozen.project.as_str()) {
        return Some(Refusal {
            problem: format!(
                "this evaluation report is scoped to '{}', but the evaluation this session has open ('{}') is of '{}'",
                item.project.as_deref().unwrap_or("no project"),
                start.id,
                start.frozen.project
            ),
            fix: format!("file it with project '{}', the project the open evaluation is of", start.frozen.project),
        });
    }
    if let Some(void) = &start.frozen.void {
        return Some(changed_behind_refusal(void));
    }
    let written = frozen_writes_in_window(store, start, None);
    if let Some(outside) = written.outside.first() {
        return Some(changed_behind_refusal(outside));
    }
    if !start.frozen.decided() {
        return Some(Refusal {
            problem: format!("this evaluation report cannot be filed yet: {STILL_DECIDING}"),
            fix: "nothing to file yet: the next Stop finishes THOR's pass over the old rules and shows the start note \
                  with the batch - do what it lists, then file this report again"
                .to_string(),
        });
    }
    let mut missing: Vec<String> = Vec::new();

    let judgement = evaluation_judgement_owed(store, start, &item.tags);
    if !judgement.owed.is_empty() {
        let named = judgement.owed.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
        missing.push(format!(
            "{} item(s) fired in this session (or, on the list, in another session of this project) \
             before this evaluation started (log position {}) and still owe a \
             judgement - each had fired in {JUDGEMENT_DEBT_AFTER}+ sessions since its last verdict by then: {named}. This \
             list was fixed when the evaluation started and cannot grow: nothing that fires after that is this \
             report's to settle. Only a verdict this session gives \
             through the THOR tool itself counts - one from another session, or from a shell or a script, settles \
             nothing - and a verdict given in this turn counts once the turn has ended (THOR checks it against the \
             session's transcript at the Stop), so end the turn once before filing again. For each one, read where \
             it fired (`get` shows the item) and decide whether it belonged there: mcp__thor__mark(id: \"<id>\") when it \
             did, mcp__thor__mark(id: \"<id>\", noise: true) when it did not. If you cannot honestly judge one \
             here, do not guess - add the tag '{NOT_JUDGEABLE_TAG_PREFIX}<id>:<reason>' to this report (a reason \
             of at least {NOT_JUDGEABLE_REASON_MIN_CHARS} characters); it then stays owed store-wide instead. A \
             verdict you did not read the item for is a false record, and it is worse than the debt",
            judgement.owed.len(),
            start.frozen.started_seq
        ));
    }

    // THE PINNED NOTES TO RE-READ: the ones the start record froze. A pinned note
    // is the owner's standing choice, so what is asked of it is a re-read: a
    // useful mark (still right, still needed at every start) or a rewrite of its
    // text (made right, or shorter). Never an unpin, and nothing else settles one.
    let reread = evaluation_reread_owed(store, start);
    if !reread.owed.is_empty() {
        let named = reread.owed.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
        let mut unpinned = if reread.unpinned.is_empty() {
            String::new()
        } else {
            let ids = reread.unpinned.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
            format!(
                " {ids} was unpinned by this session without the owner's own words: that is never an outcome of a re-read \
                 and settles nothing - pin it again with mcp__thor__pin(id: \"<id>\") and then confirm or rewrite it."
            )
        };
        if !reread.unread.is_empty() {
            let ids = reread.unread.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
            unpinned.push_str(&format!(
                " {ids} got a useful mark, but this session never read the note with mcp__thor__get after the evaluation \
                 started, so the mark is a rubber stamp and settles nothing: read the note with get, then confirm or rewrite it."
            ));
        }
        missing.push(format!(
            "{} pinned note(s) on this evaluation's frozen re-read list (at most {EVALUATION_REREAD_LIST}, fixed when the \
             evaluation started) have not been re-read: {named}.{unpinned} A pinned note is the owner's standing choice, so \
             it is re-read, never unpinned. For each one read it (mcp__thor__get) and do exactly ONE of two things with the \
             THOR tool itself: mcp__thor__mark(id: \"<id>\") when it is still right and still needed at every session start, \
             or mcp__thor__revise(id: \"<id>\", ...) with its text made right, or shorter. If you think it should not be \
             pinned at all, say so in the report for the owner and leave it pinned - do not unpin it, and do not mark it \
             noise (that is refused). A mark settles it only after you read the note with get in this evaluation. A tag, a \
             reason or an unpin of your own settles nothing, and a mark or a revise of this turn counts once the turn has \
             ended",
            reread.owed.len()
        ));
    }

    // THE BATCH AND THE A4 LIST: the ones the start record holds - a rule on
    // them that settles never pulls the next owed rule in, so the lists the
    // session was shown at the start are the whole of what it is held to.
    let owed_now = evaluation_frozen_batch_owed(store, start);
    if !owed_now.is_empty() {
        let named = owed_now.iter().map(|(id, why)| format!("'{id}' ({why})")).collect::<Vec<_>>().join(", ");
        let later = match start.frozen.batch_later {
            0 => String::new(),
            n => format!(
                " {n} more rule(s) in the same state are not this report's to settle: they stay owed, doctor names \
                 them, and a later evaluation asks for them first."
            ),
        };
        let first = &owed_now[0].0;
        missing.push(format!(
            "{} rule(s) on this evaluation's frozen lists (the batch of at most {EVALUATION_TEETH_BATCH} rules that \
             need your fix and the A4 list of at most {EVALUATION_A4_LIST} whose text must name its check's literal, \
             both fixed by THOR's pass at the start) apply to this project (its own or global) and have no current \
             verdict from THOR's trial: {named}.{later} What settles one, and nothing else does: THOR's trial, run on \
             the rule as it stands. See what it decides with `{}` - it prints the registered working copy it used, \
             every attempt, and a rule, a note, or the one fix you have to make yourself - then run the same command \
             with --apply to write the rule or the note it decided. Or mcp__thor__revise with only the rule's id, \
             which runs the same trial and writes its verdict (a DEMOTION line of the start note is the exception: a bare \
             revise changes nothing a trial reads, so use that line's two exits - its retest command with --apply to \
             accept the demotion, or the narrowing revise it shows to keep the tooth). A tag, a reason, an open point, \
             a refusal on record or a probe settles nothing. Retract the rule with a reason if it is simply wrong",
            owed_now.len(),
            retest_command_for(store.path().as_deref(), first)
        ));
    }

    // THE DISPUTES TO VERIFY: the ones the start record froze. Settled by the
    // agent's own revise of the rule - the real check, or its reason restated.
    let disputes_owed = evaluation_frozen_disputes_owed(store, start);
    if !disputes_owed.is_empty() {
        let named = disputes_owed.iter().map(|(id, why)| format!("'{id}' ({why})")).collect::<Vec<_>>().join(", ");
        missing.push(format!(
            "{} dispute(s) on this evaluation's frozen dispute list (at most {EVALUATION_DISPUTE_LIST}, fixed by THOR's \
             pass at the start) have not been verified: {named}. A dispute named a span that may change or a call that \
             is legitimate, and that is why the rule is a note or refuses real calls; an audit found 7 of 11 such \
             disputes wrong. For each one open the rule and the file or command it is about and decide whether the \
             disputed literal IS what the rule is about. If it is, hang the real check with mcp__thor__revise(id: \"<id>\", \
             check_kind: \"forbidden\", check_literals: [\"<the literal>\"]) - or check_kind \"contains\" with \
             check_path and check_literal for a file - and name the literal in the rule's text. If it is only an \
             incidental span, confirm it with mcp__thor__revise(id: \"<id>\", because: \"<why this span may change \
             while the rule stays true, at least {DISPUTE_REASON_MIN_CHARS} characters>\") (a shorter reason is refused). Either \
             call settles it, and so does retracting the rule with a reason when it is simply wrong; a tag, a note elsewhere or a \
             report that says it was checked settles nothing",
            disputes_owed.len()
        ));
    }

    // THE CROWDED PLACES: the ones the start record froze, settled only by a
    // real fold, move or retract that brings the place back to what a block
    // shows. A tag, a reason or a line in the report settles nothing.
    let crowded_owed = evaluation_outranked_owed(store, start);
    if !crowded_owed.is_empty() {
        let named = crowded_owed
            .iter()
            .map(|(label, ids)| {
                let listed = ids.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
                if label == STANDING_PLACE_LABEL {
                    format!(
                        "'{label}' ({} pinned facts do not fit in the {} bytes a session start carries and are cut from \
                         it, so they are silent: {listed}; make the block fit - first SHORTEN the text of a pinned note with \
                         revise (this always works, and a revise that only shortens one is never refused), then FOLD two that \
                         say the same (rewrite the older pinned note to carry the point, then within the hour retract the \
                         other with a reason naming that survivor's id as a whole word), and only then a take-down on the owner's own words - until nothing is cut)",
                        ids.len(),
                        crate::item::STANDING_BLOCK_LIMIT_BYTES
                    )
                } else {
                    format!("'{label}' ({} facts: {listed})", ids.len())
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        missing.push(format!(
            "{} crowded place(s) on this evaluation's frozen list (at most {EVALUATION_OUTRANKED_LIST}, fixed by THOR at \
             the start) still hold more than the {} facts one block shows, so the lowest ranked of them are outranked and \
             never shown at their moment: {named}. Make room by doing one of three things to the occupants, until each \
             place holds {} or fewer: FOLD - revise one occupant to carry another's point, then retract the other with a \
             reason naming the survivor; MOVE - revise one occupant's bindings to the narrower file or command it is \
             really about; RETRACT - retract one that is stale, with a reason saying what changed. A fact with no check \
             gives way before a rule whose check can refuse, and a true check is never cleared to get past this. A tag, a \
             reason or a line in the report settles nothing",
            crowded_owed.len(),
            crate::item::MAX_ITEMS,
            crate::item::MAX_ITEMS
        ));
    }

    // WHAT THE OWNER SAID: with a message on the frozen list, the report is held
    // until THOR saw, in this session's own transcript, the command that prints
    // the list run after the evaluation started. Reading it well and storing
    // the wishes in it is the writer's own judgement, which THOR cannot check.
    if let Some(said) = start.frozen.said.as_ref().filter(|s| s.total > 0) {
        if !said_printed(store, start) {
            missing.push(format!(
                "{} message(s) the owner typed since the previous evaluation are on this evaluation's frozen list, and THOR \
                 did not see in this session's transcript the command that prints them run after the evaluation started. Run \
                 `{}` (it prints the list, oldest first), read it, and for every message that says how the owner wants \
                 something done in a way that should still hold in a later conversation, look it up first (mcp__thor__lookup) \
                 and then store it or correct the note that already holds it (mcp__thor__remember or mcp__thor__revise). \
                 Then file this report again; THOR reads the transcript when you file, and if the call is not on disk yet, \
                 end the turn once first. Saying in the report that you read it settles nothing",
                said.total, said.command
            ));
        }
        if !has_mistakes_line(&item.text) {
            missing.push(
                "this evaluation's frozen list of what the owner said is not empty, so the report's own text must hold a line \
                 that starts with `MISTAKES:`. Add it: under it one line per mistake (where the owner had to correct you, say \
                 something twice or have something undone), each with what it was and the id of the rule that now prevents it, \
                 or one sentence on why it needs none (a one-off). With nothing found, write `MISTAKES: none`. THOR checks \
                 that the line is there, not what it says"
                    .to_string(),
            );
        }
    }

    // THOR-CHANGE LINES: every one must have its three fields, and a report of
    // an evaluation with something to do carries at least one (`none` counts).
    // THOR checks that the line is there, not that it is true.
    let agent_text = gate::agent_section(&item.text);
    let change_lines = thor_change_lines(agent_text);
    for line in &change_lines {
        if let ThorChangeLine::Malformed(text) = line {
            missing.push(format!(
                "the line `{text}` does not have three fields. Write it as `{THOR_CHANGE_FORMAT}`, all three parts filled and separated by `|`, for example `{THOR_CHANGE_EXAMPLE}`"
            ));
        }
    }
    if ctx.thor_change_required && change_lines.is_empty() {
        missing.push(format!(
            "the report's own text holds no line that starts with `THOR-CHANGE:`. Add one line per change to THOR that this project's own work called for, as `{THOR_CHANGE_FORMAT}`; with nothing to change, write `THOR-CHANGE: none`. THOR checks that the line is there, not that it is true"
        ));
    }

    // WRITES OF THE FILING TURN: stamped as this session's own THOR calls,
    // not verified yet. They count as not yet attested, and ending the turn
    // once is the whole of what settles them.
    let mut unverified: Vec<String> =
        judgement.unverified.iter().map(|(id, seq)| format!("'{id}' (its verdict at log seq {seq})")).collect();
    unverified.extend(reread.unverified.iter().map(|(id, seq)| format!("'{id}' (its re-read at log seq {seq})")));
    unverified.extend(written.pending.iter().map(|(id, seq)| format!("'{id}' (written at log seq {seq})")));
    if !unverified.is_empty() {
        missing.push(format!(
            "{} write(s) of this turn on this evaluation's lists are not checked yet: {}. {TURN_NOT_ENDED} - THOR reads \
             each call back from this session's transcript at the Stop, and until then it counts as not yet attested. \
             (When you filed, THOR already tried to read each rule write back from the transcript and attested those \
             it could; what is named here is a verdict, which waits for the Stop by design, or a call whose lines \
             were not all on disk yet)",
            unverified.len(),
            unverified.join(", ")
        ));
    }
    // WRITES OF ANOTHER SESSION: an attested one is credited to
    // that session and voids nothing; one not checked yet is checked against
    // that session's transcript at THIS session's next Stop.
    if !written.foreign_pending.is_empty() {
        let named = written
            .foreign_pending
            .iter()
            .map(|(id, seq, other)| format!("'{id}' (written at log seq {seq} by session {other})"))
            .collect::<Vec<_>>()
            .join(", ");
        missing.push(format!(
            "{} write(s) by another session on this evaluation's lists are not checked yet: {named}. THOR checks each \
             one against that session's transcript at this session's next Stop: end the turn once, then file again - \
             an attested one counts as settled by that session, never as a void of this evaluation",
            written.foreign_pending.len()
        ));
    }

    if missing.is_empty() {
        return None;
    }
    Some(Refusal {
        problem: format!("this evaluation report cannot be filed yet: {}", missing.join("; ")),
        fix: "settle every item named above by doing the work it names, then file this report again - each \
              condition is computed fresh from the log and from the items themselves, never from what this \
              report's own text says, so nothing here can be answered by rewording the report or by relabelling \
              in bulk. For a write that is only waiting to be checked, ending the turn once is the whole of it"
            .to_string(),
    })
}

/// The filing gate's answer for `item` under `ctx`, exactly as a filing would
/// get it (`check_evaluation_report_filing`), without writing anything. For
/// the Stop-time validator, which recomputes it on the log
/// truncated at the filing's own log position (`EventStore::truncated_copy`)
/// with the evaluation start as it stood there.
pub fn evaluation_filing_refusal(store: &EventStore, item: &Item, ctx: Option<&FilingContext>) -> Option<Refusal> {
    check_evaluation_report_filing(store, item, ctx)
}

/// What an agent text that carries one of THOR's two section headers is told
/// at the filing.
pub(super) fn typed_header_refusal() -> Refusal {
    Refusal {
        problem: format!(
            "the text of this evaluation report carries a section header only THOR writes ('{}' or '{}')",
            gate::MACHINE_SECTION_MARK,
            gate::AGENT_SECTION_BEGIN
        ),
        fix: "take those lines out and send only your own TLDR and remarks: THOR writes the machine section above \
              them itself, from its log, when the report is filed"
            .to_string(),
    }
}

/// THE FILING OF AN EVALUATION REPORT. `Ok(None)` for a write that
/// is not one. For one that is: the filing gate
/// (`check_evaluation_report_filing`), and - when it passes - the item as it
/// is STORED: THOR's machine section for this evaluation
/// (`render_machine_section`, derived from the log up to its tip right now),
/// a blank line, `gate::AGENT_SECTION_BEGIN`, a newline, and the writer's own
/// text. `carried` is the machine block the report had before, for a revise
/// that files an existing report again: when the writer's text still opens
/// with it, only what follows it is the writer's own. A writer's text that
/// carries either header is refused - only THOR writes them.
pub(super) fn filed_evaluation_report(
    store: &EventStore,
    item: &Item,
    carried: Option<&str>,
    ctx: Option<&FilingContext>,
) -> Result<Option<Item>, Refusal> {
    if !gate::is_evaluation_report(item) {
        return Ok(None);
    }
    let own_text = match carried {
        Some(block) if item.text.starts_with(block) => &item.text[block.len()..],
        _ => item.text.as_str(),
    };
    if ctx.is_some() && gate::names_a_section_header(own_text) {
        return Err(typed_header_refusal());
    }
    if let Some(refusal) = check_evaluation_report_filing(store, item, ctx) {
        return Err(refusal);
    }
    let Some(ctx) = ctx else { return Ok(None) };
    let filed_seq = store.get_next_seq().map(|next| next - 1).unwrap_or(ctx.start.frozen.started_seq);
    let machine = render_machine_section(store, &ctx.start, filed_seq);
    let mut filed = item.clone();
    filed.text = format!("{machine}\n\n{}\n{own_text}", gate::AGENT_SECTION_BEGIN);
    Ok(Some(filed))
}

// ------------------------------------------------ the machine section
//
// WHAT IT CLOSES. An evaluation report was whatever its session typed.
// Measured on a store copy: get showed "TLDR: evaluation of fxp. Nothing to
// add." and nothing else, and a revise could rewrite all of it. Now the first
// part of every filed report is written by THOR, from its event log alone:
// what was on the frozen lists, who judged what, how each rule settled, what
// was retracted or weakened in the window, and every write that came in
// through a side door.
//
// PURE, FROM THE LOG TRUNCATED AT F. `render_machine_section(store, start,
// filed_seq)` reads only events with seq <= `filed_seq` - the attester's
// recorded verifications written before it included - and never a live
// transcript, a file of the working copy or the clock. So the filing and the
// Stop-time validation render the same bytes, and a later event
// changes nothing about a section already written. `filed_seq` (F) is the
// log's tip when the filing was made; the report's own event comes after it.

/// The file a check reads, if it reads one.
pub fn check_file_of(check: &Check) -> Option<&str> {
    match check {
        Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } | Check::PathExists { path } => Some(path),
        _ => None,
    }
}

/// A check in a few plain words: its kind and the file it reads, if any.
pub fn check_in_words(check: &Check) -> String {
    let kind = serde_json::to_value(check)
        .ok()
        .and_then(|v| v.as_object().and_then(|o| o.keys().next().cloned()))
        .unwrap_or_else(|| "check".to_string());
    match check_file_of(check) {
        Some(path) => format!("{kind} {path}"),
        None => kind,
    }
}

/// A rule as `history` shows it at one step, in one line: its check, what it
/// is bound to and its severity - what a reader needs to tell what a change
/// took away. `None` for an item that can never fire.
pub fn rule_as_it_stood(item: &Item) -> Option<String> {
    if !item.kind.can_fire() {
        return None;
    }
    let check = item.check.as_ref().map_or("none".to_string(), check_named);
    let bound = item
        .bindings
        .iter()
        .map(|b| match b {
            Binding::Moment(action) => format!("moment {}", action.as_str()),
            Binding::Target { kind, value } => {
                let kind = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                format!("{kind} '{}'", plain(value))
            }
            Binding::Always => "always".to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let bound = if bound.is_empty() { "nothing".to_string() } else { bound };
    Some(format!("check {}; bound to {bound}; severity {}", plain(&check), severity_name(item.severity)))
}

/// A check in full plain words: its kind, its literals and the file it
/// reads - "forbidden '--force'", "contains 'only-owner' in files/INGRESS.md".
/// A literal outside plain ASCII is named by its code point.
pub fn check_named(check: &Check) -> String {
    let lit = |l: &str| format!("'{}'", gate::shown_literal(l));
    let all = |ls: &[String]| ls.iter().map(|l| lit(l)).collect::<Vec<_>>().join(", ");
    match check {
        Check::PathExists { path } => format!("path_exists {path}"),
        Check::Contains { path, literal } => format!("contains {} in {path}", lit(literal)),
        Check::Absent { path, literal } => format!("absent {} in {path}", lit(literal)),
        Check::AbsentAll { path, literals } => format!("absent_all {} in {path}", all(literals)),
        Check::Forbidden { literals } => format!("forbidden {}", all(literals)),
        Check::Requires { when, required, exempt } if exempt.is_empty() => format!("requires {} on '{when}'", all(required)),
        Check::Requires { when, required, exempt } => {
            format!("requires {} on '{when}', except a call holding only {}", all(required), all(exempt))
        }
    }
}
