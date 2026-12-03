use super::*;

/// A write to an item on an evaluation's frozen lists (or to its start
/// record) made outside an attested THOR call of that evaluation: which
/// item, at which log seq, and through which door. Kept on the start record
/// once the evaluation is closed for it (`Frozen::void`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenVoid {
    pub id: String,
    pub seq: i64,
    pub door: String,
}

/// What a filing is told when an item of its evaluation's lists was changed
/// behind it. The evaluation is closed; a fresh one has to start.
pub fn changed_behind_refusal(void: &FrozenVoid) -> Refusal {
    Refusal {
        kind: Default::default(),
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
/// told, on the spot: nothing is written, so the evaluation stands.
pub fn frozen_side_door_refusal(id: &str, start: &EvaluationStart, door: &str) -> Refusal {
    Refusal {
        kind: Default::default(),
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
    /// Recorded as an attested THOR call of ANOTHER session. It is not a side door:
    /// it voids nothing, and an item it changed on an evaluation's lists counts as
    /// settled by that session (credited to it in the machine section), so two
    /// sessions evaluating one project at the same time do not void each other.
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

/// The kinds of event that change an item: the ones counted as a write to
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
    /// each one voids it.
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
/// never the whole log. An id whose events cannot be read is an error: an
/// empty answer would read as "no side door".
pub fn frozen_writes_in_window(store: &EventStore, start: &EvaluationStart, until: Option<i64>) -> anyhow::Result<FrozenWrites> {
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
) -> anyhow::Result<FrozenWrites> {
    let session = start.frozen.session.as_str();
    let mut found = FrozenWrites::default();
    let mut ids = frozen_ids(start);
    ids.push(start.id.clone());
    for id in ids {
        let events = store.get_events_by_entity(&id)?;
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
    Ok(found)
}

/// The other session whose attested THOR call last changed `id` in `start`'s
/// window, with that write's log seq - the session an item on the lists is
/// credited to. `None` when no other session's attested write
/// changed it, or when this session changed it again after that.
pub fn credited_to_other_session(store: &EventStore, start: &EvaluationStart, id: &str) -> anyhow::Result<Option<(String, i64)>> {
    let events = store.get_events_by_entity(id)?;
    Ok(credited_in(&events, start.frozen.started_seq, &start.frozen.session))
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
