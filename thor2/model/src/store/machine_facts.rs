use super::*;

/// What a filing's receipt says about its machine section, in numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineSummary {
    /// N: where the evaluation started.
    pub started_seq: i64,
    /// F: the log's tip the section was derived at.
    pub filed_seq: i64,
    /// How many items the frozen judgement list held.
    pub listed: usize,
    pub useful: usize,
    pub noise: usize,
    /// No verdict from this evaluation: skipped with a reason on the report.
    pub skipped: usize,
    /// Retracted, archived or moved to a Report by an attested call.
    pub gone: usize,
    /// Pinned since the start: owes no verdict.
    pub pinned: usize,
    /// How many rules the frozen batch and A4 list held together.
    pub teeth_listed: usize,
    /// Writes in the window outside an attested THOR call.
    pub side_doors: usize,
    /// Writes in the window whose check is still to come.
    pub unverified: usize,
    /// Rules whose check an agent cleared, moved or changed in the window.
    pub checks_weakened: usize,
    /// Judgement items another session's attested THOR call changed in the
    /// window: settled by that session, credited to it.
    pub credited: usize,
}

/// One line of machine-section text out of words some writer chose (an id, a
/// reason, a door): plain ASCII on one line, at most 200 characters. A
/// character outside printable ASCII is written as its code point, so the
/// section never carries a glyph, a line break or a control character.
pub(super) fn plain(text: &str) -> String {
    plain_to(text, 200)
}

/// `plain`, cut at `limit` characters instead of 200.
pub(super) fn plain_to(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c == ' ' || c.is_ascii_graphic() {
            out.push(c);
        } else if c.is_whitespace() || c.is_control() {
            out.push(' ');
        } else {
            out.push_str(&format!("U+{:04X}", c as u32));
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > limit {
        format!("{}...", collapsed.chars().take(limit).collect::<String>())
    } else {
        collapsed
    }
}

/// Who made an attested write: the main session, or one of its subagents.
pub(super) fn by_whom(agent_id: &Option<String>) -> String {
    match agent_id {
        Some(agent) => format!("agent {}", plain(agent)),
        None => "the main session".to_string(),
    }
}

/// The door of a write, in words for the machine section.
pub(super) fn door_words(door: &WriteDoor) -> String {
    match door {
        WriteDoor::Machine => "THOR itself".to_string(),
        WriteDoor::Attested { agent_id } => format!("an attested THOR call of {}", by_whom(agent_id)),
        WriteDoor::Pending => "a THOR call of this session, checked at the end of this turn".to_string(),
        WriteDoor::OtherSession { session, .. } => {
            format!("an attested THOR call of another session, {} (credited to that session)", plain(session))
        }
        WriteDoor::OtherSessionPending { session } => {
            format!("a THOR call of another session, {}, not checked yet", plain(session))
        }
        // The reason often reads "written by 'x' with no stamp..." and every line
        // that names a door already says "by": no second "by".
        WriteDoor::Outside(door) => {
            let door = plain(door);
            door.strip_prefix("written by ").map(str::to_string).unwrap_or(door)
        }
    }
}

/// A severity in words.
pub(super) fn severity_name(severity: Option<Severity>) -> &'static str {
    match severity {
        Some(Severity::Irreversible) => "irreversible",
        Some(Severity::Costly) => "costly",
        Some(Severity::HouseStyle) => "house_style",
        None => "none",
    }
}

/// The log as it stood at log seq `until`: each entity's own events, read
/// once (indexed) and truncated there.
pub(super) struct LogAt<'a> {
    pub(super) store: &'a EventStore,
    pub(super) until: i64,
    pub(super) entities: std::cell::RefCell<HashMap<String, std::rc::Rc<Vec<Event>>>>,
}

impl<'a> LogAt<'a> {
    pub(super) fn new(store: &'a EventStore, until: i64) -> Self {
        LogAt { store, until, entities: std::cell::RefCell::new(HashMap::new()) }
    }

    /// Every event on `id` at or before `until`, oldest first.
    pub(super) fn entity(&self, id: &str) -> std::rc::Rc<Vec<Event>> {
        if let Some(found) = self.entities.borrow().get(id) {
            return found.clone();
        }
        let events: Vec<Event> =
            self.store.get_events_by_entity(id).unwrap_or_default().into_iter().filter(|e| e.seq <= self.until).collect();
        let events = std::rc::Rc::new(events);
        self.entities.borrow_mut().insert(id.to_string(), events.clone());
        events
    }
}

/// The item `events` (one entity's, oldest first) held just before log seq
/// `before`: the body of its last write that parses as one. `None` when it
/// had none, or its last write then was a retraction.
pub(super) fn item_before(events: &[Event], before: i64) -> Option<Item> {
    let last = events.iter().rfind(|e| e.seq < before && changes_an_item(e.kind))?;
    if last.kind == EventKind::FactRetracted {
        return None;
    }
    events.iter().filter(|e| e.seq <= last.seq && changes_an_item(e.kind)).filter_map(|e| parse_body(&e.body).ok()).next_back()
}

/// How one rule on the frozen batch or A4 list stood at F, from its own
/// events alone.
pub(super) fn settled_how(events: &[Event], started_seq: i64, session: &str) -> String {
    let verdicts = recorded_write_verdicts(events);
    let window: Vec<&Event> = events.iter().filter(|e| e.seq > started_seq && changes_an_item(e.kind)).collect();
    let door = |e: &Event| door_words(&write_door(e, &verdicts, session));
    if let Some(gone) = window.iter().rev().find(|e| e.kind == EventKind::FactRetracted) {
        if events.iter().rfind(|e| changes_an_item(e.kind)).is_some_and(|last| last.seq == gone.seq) {
            return format!("retracted at log seq {} by {} - reason: {}", gone.seq, door(gone), plain(&tombstone_reason(&gone.body)));
        }
    }
    let now = item_before(events, i64::MAX);
    if let Some(item) = now.as_ref().filter(|item| !item.kind.can_fire()) {
        let seq = window.last().map(|e| e.seq).unwrap_or(0);
        let door = window.last().map(|e| door(e)).unwrap_or_default();
        return format!("taken off the rule track at log seq {seq} by {door} (now a {:?})", item.kind);
    }
    let tried = window.iter().rev().find_map(|e| match trial_of(e) {
        Ok(Some(record)) => Some((*e, record)),
        _ => None,
    });
    match (tried, now) {
        (Some((event, record)), Some(item)) if record.fields().fingerprint == fingerprint(&item) => {
            let verdict = match record.fields().verdict {
                RecordedVerdict::RuleProven => "a rule (proven)",
                RecordedVerdict::RuleWired => "a rule (wired, not proven)",
                RecordedVerdict::Note => "a note",
            };
            format!("{verdict} by THOR's trial at log seq {}, written by {}", event.seq, door(event))
        }
        (Some((event, _)), _) => format!("tried at log seq {} and rewritten since - no verdict stands for it at the filing", event.seq),
        _ => "settled without a write - its check already holds in the registered working copy; nothing to do".to_string(),
    }
}

/// THE MACHINE SECTION of an evaluation report (see this section's banner),
/// as text: `gate::machine_section_begin(N, F)` first, then the header line,
/// JUDGEMENT, TEETH, OPEN POINTS, REFUSED and SIDE DOORS. Pure: the same
/// `start` and `filed_seq` on the same log give the same bytes, whatever was
/// appended after `filed_seq`.
/// The machine section's line for each earlier round of `start`'s project
/// A start before it, of the same project, that started within
/// `EVALUATION_OPEN_HOURS` before it and was closed as void or superseded on
/// the log at F - with its session's attested verdicts and edits between its
/// own N and this start's N. Pure, from the log up to F.
pub(super) fn earlier_rounds(store: &EventStore, log: &LogAt, start: &EvaluationStart, filed_seq: i64) -> Vec<String> {
    let frozen = &start.frozen;
    let Ok(events) = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised], 0) else { return Vec::new() };
    let events: Vec<Event> = events.into_iter().filter(|e| e.seq <= filed_seq).collect();
    let from_unix = frozen.started_unix - EVALUATION_OPEN_HOURS * 3600;
    let mut lines = Vec::new();
    for round in starts_in(&events) {
        let closed = round.frozen.is_void() || round.frozen.is_superseded();
        if round.frozen.project != frozen.project || round.seq >= start.seq || round.frozen.started_unix < from_unix || !closed {
            continue;
        }
        let session = round.frozen.session.as_str();
        let how = match (&round.frozen.void, &round.frozen.superseded) {
            (Some(void), _) => format!("closed as void: '{}' was changed at log seq {}", plain(&void.id), void.seq),
            (None, Some(sup)) => format!("superseded by session {}", plain(&sup.by_session)),
            (None, None) => continue,
        };
        let (mut useful, mut noise, mut edits) = (0usize, 0usize, 0usize);
        let range = store.events_since(round.frozen.started_seq).unwrap_or_default();
        for event in range.iter().filter(|e| e.seq <= frozen.started_seq) {
            let verdict = matches!(event.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise);
            if !verdict && !changes_an_item(event.kind) {
                continue;
            }
            if event.entity_id.starts_with(EVALUATION_START_PREFIX) {
                continue;
            }
            let entity = log.entity(&event.entity_id);
            let verdicts = recorded_write_verdicts(&entity);
            if !matches!(write_door(event, &verdicts, session), WriteDoor::Attested { .. }) {
                continue;
            }
            match event.kind {
                EventKind::ItemMarkedUseful => useful += 1,
                EventKind::ItemMarkedNoise => noise += 1,
                _ => edits += 1,
            }
        }
        lines.push(format!(
            "\n- '{}' by session {} ({how}): {} verdict(s) ({useful} useful, {noise} noise) and {edits} edit(s) by that \
             session between log seq {} and {}.",
            plain(&round.id),
            plain(session),
            useful + noise,
            round.frozen.started_seq,
            frozen.started_seq
        ));
    }
    lines
}

/// THE DISPUTES OF THE WINDOW, from the log, one line per item: every note by
/// dispute and every rule kept with accept_refusing written between the start
/// and the filing, with the argument, the calls or spans it names and the
/// writer's own reason ("no reason recorded" when there is none - a dispute
/// from before a reason was required, or a call that gave none). When the
/// agent revised the rule with a reason afterwards, the line says so: that is
/// the dispute verified. The evaluating session types none of it.
pub(super) fn disputes_in_window(window: &[Event], log: &LogAt, project: Option<&str>, session: &str) -> String {
    let mut disputes: Vec<String> = Vec::new();
    let mut accepted: Vec<String> = Vec::new();
    for event in window.iter().filter(|e| matches!(e.kind, EventKind::FactRevised | EventKind::FactCreated)) {
        let (Some(item), Ok(Some(record))) = (parse_body(&event.body).ok(), trial_of(event)) else { continue };
        if !project_applies_to(item.project.as_deref(), project) {
            continue;
        }
        let fields = record.fields();
        let by_dispute =
            fields.verdict == RecordedVerdict::Note && (!fields.disputes.legitimate_calls.is_empty() || !fields.disputes.may_change.is_empty());
        let kept = !fields.accept_refusing.is_empty();
        if !by_dispute && !kept {
            continue;
        }
        let events = log.entity(&event.entity_id);
        let verdicts = recorded_write_verdicts(&events);
        let door = door_words(&write_door(event, &verdicts, session));
        let reason = dispute_reason(&events, event.seq).map(|r| plain(&r)).unwrap_or_else(|| "no reason recorded".to_string());
        let verified = dispute_answered_since(&events, event.seq)
            .map(|e| {
                format!(
                    " - since then verified at log seq {} by {}: {}",
                    e.seq,
                    door_words(&write_door(e, &verdicts, session)),
                    plain(&because_reason(&e.body).unwrap_or_default())
                )
            })
            .unwrap_or_default();
        let id = plain(&event.entity_id);
        let named = |names: &[&str]| {
            let used: Vec<(String, Vec<String>)> =
                dispute_arguments(fields).into_iter().filter(|(name, _)| names.contains(&name.as_str())).collect();
            dispute_in_words(&used)
        };
        if by_dispute {
            let what = named(&["legitimate_calls", "may_change"]);
            disputes.push(format!("\n- '{id}' at log seq {} by {door}: {what} - because: {reason}{verified}", event.seq));
        }
        if kept {
            let what = named(&["accept_refusing"]);
            accepted.push(format!("\n- '{id}' at log seq {} by {door}: {what} - because: {reason}{verified}", event.seq));
        }
    }
    let mut out = format!("\nnotes by dispute written in the window: {}.", disputes.len());
    disputes.iter().for_each(|line| out.push_str(line));
    out.push_str(&format!("\nrules kept with accept_refusing written in the window: {}.", accepted.len()));
    accepted.iter().for_each(|line| out.push_str(line));
    out
}

/// How the validator's reason begins when a filing is refused because the tool
/// server that wrote its machine section was of another renderer revision than
/// the checker (`gate::MACHINE_RENDERER_REV`) - version skew, never an edit.
pub const SKEW_WHY: &str = "written by a tool server of another build than the checker";

/// A hook of Claude Code that could not start: the one fact of
/// a `hook_non_blocking_error` record THOR keeps. Recorded by the attester at
/// the Stop of the session whose transcript holds it (`record_hook_fault`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookFault {
    pub tool_use_id: String,
    pub hook_event: String,
    pub exit_code: i64,
    /// The transcript timestamp of the record.
    pub at: String,
    /// True when a hook of ANOTHER program failed in the same transcript within
    /// a couple of seconds of this one with the same exit code: the machine was
    /// going to sleep or shut down and nothing could launch, so this one is not
    /// THOR's. Records written before this field existed read as false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_wide: bool,
    /// Exit code 66, empty stderr and under 500 ms: the shape of a process the
    /// machine killed as it stopped. One of these alone is not a THOR candidate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quick_silent: bool,
}

/// How a host-wide hook failure is worded in the evaluation's health line, the
/// start note and `doctor`.
pub const HOST_WIDE_WORDS: &str = "failed while the machine was going to sleep or shutting down - not THOR";

/// The entity a session's hook failures are recorded on.
pub fn hook_fault_entity(session_id: &str) -> String {
    format!("hook-fault:{session_id}")
}

/// Record that a hook of `session_id` could not start, once per `tool_use_id`:
/// ONE `gate_stood_aside` by the attester on `hook_fault_entity`, body
/// `{hook_fault: {...}}`. A second record of the same failure appends nothing.
pub fn record_hook_fault(
    store: &mut EventStore,
    session_id: &str,
    actor: SystemActor,
    fault: &HookFault,
) -> Result<Option<Event>, WriteError> {
    if actor.name() != ATTESTER_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("a hook failure is recorded by THOR's attester only, not by '{}'", actor.name()),
            fix: "let the Stop hook record it (serve::attest::record_hook_faults)".to_string(),
        }));
    }
    let entity = hook_fault_entity(session_id);
    let events = store.get_events_by_entity(&entity).map_err(|e| WriteError::Store(e.into()))?;
    if hook_faults_in(&events).iter().any(|f| f.tool_use_id == fault.tool_use_id) {
        return Ok(None);
    }
    let name = fence(store, actor.into(), &entity)?;
    let body = serde_json::json!({ "hook_fault": fault }).to_string();
    store
        .append_event(session_id, session_id, name, EventKind::GateStoodAside, &entity, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// Every hook failure the attester recorded in `events`.
pub fn hook_faults_in(events: &[Event]) -> Vec<HookFault> {
    events
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR)
        .filter_map(|e| serde_json::from_str::<serde_json::Value>(&e.body).ok())
        .filter_map(|body| serde_json::from_value::<HookFault>(body.get("hook_fault")?.clone()).ok())
        .collect()
}

/// The machine section's one line about THOR's own health in the window: the
/// hook failures recorded and the filings refused as version skew, both from
/// the log's own records so the evaluating session cannot edit them.
pub(super) fn health_line(window: &[Event]) -> String {
    format!("\n{}", health_facts(window, "in the window", &HashSet::new()).sentence)
}

/// A session id as a line shows it: its first eight characters.
pub(super) fn short_session(session: &str) -> String {
    plain(session).chars().take(8).collect()
}

/// A fault's transcript timestamp as a line shows it: to the second, in UTC.
pub(super) fn fault_time(at: &str) -> String {
    let flat = plain(at);
    match flat.get(..19) {
        Some(seconds) => format!("{seconds}Z"),
        None => flat,
    }
}

/// At most five names, then how many more.
pub(super) fn names_capped(names: Vec<String>) -> String {
    const SHOWN: usize = 5;
    let more = names.len().saturating_sub(SHOWN);
    let mut out = names.into_iter().take(SHOWN).collect::<Vec<_>>().join("; ");
    if more > 0 {
        out.push_str(&format!("; and {more} more"));
    }
    out
}

/// THOR's own health in `window`, read from the log's records: the hook
/// launch failures the attester recorded (each named by the hook event, its
/// exit code, the session whose hook failed and the time of the failure) and
/// the filings the validator refused as version skew (each named by the report
/// and the session). `host_wide_ids`: the tool call ids of recorded failures
/// that the transcript, re-read now, shows to have been the machine going to
/// sleep (a record written before THOR classified them says nothing).
pub(super) struct HealthFacts {
    pub(super) hook_failures: usize,
    pub(super) host_wide_failures: usize,
    pub(super) skew_events: usize,
    pub(super) sentence: String,
}

pub(super) fn health_facts(window: &[Event], place: &str, host_wide_ids: &HashSet<String>) -> HealthFacts {
    type Flagged = Vec<(bool, String)>;
    let (host_wide, faults): (Flagged, Flagged) = window
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR)
        .filter_map(|e| {
            let body = serde_json::from_str::<serde_json::Value>(&e.body).ok()?;
            let fault = serde_json::from_value::<HookFault>(body.get("hook_fault")?.clone()).ok()?;
            let name = format!(
                "{}, exit {}, session {}, at {}",
                plain(&fault.hook_event),
                fault.exit_code,
                short_session(&e.session_id),
                fault_time(&fault.at)
            );
            Some((fault.host_wide || host_wide_ids.contains(&fault.tool_use_id), name))
        })
        .partition(|(host_wide, _)| *host_wide);
    let faults: Vec<String> = faults.into_iter().map(|(_, name)| name).collect();
    let host_wide: Vec<String> = host_wide.into_iter().map(|(_, name)| name).collect();
    let skews: Vec<String> = window
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == EVAL_VALIDATOR_ACTOR)
        .filter_map(|e| serde_json::from_str::<EvaluationValidation>(&e.body).ok())
        .filter(|v| !v.valid && v.why.starts_with(SKEW_WHY))
        .map(|v| format!("report '{}', session {}", plain(&v.report), short_session(&v.session)))
        .collect();
    let named = |names: &[String]| if names.is_empty() { String::new() } else { format!(" ({})", names_capped(names.to_vec())) };
    // A failure the machine caused (sleep, shutdown) is said apart, after the
    // THOR numbers, and only when there is one: a window without any reads as
    // it always did.
    let apart = if host_wide.is_empty() {
        String::new()
    } else {
        format!("; also {} hook(s) {HOST_WIDE_WORDS}{}", host_wide.len(), named(&host_wide))
    };
    let sentence = format!(
        "THOR health {place}: {} hook launch failure(s){}, {} version-skew event(s){}{apart}.",
        faults.len(),
        named(&faults),
        skews.len(),
        named(&skews)
    );
    HealthFacts { hook_failures: faults.len(), host_wide_failures: host_wide.len(), skew_events: skews.len(), sentence }
}
