use super::*;

/// What the start note shows before the agent files, from the log up to the
/// start: THOR's own health and the refusal outcomes since the previous
/// report. Frozen with the start, so the note shows the same on every read;
/// the machine section of the filed report records the final window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalsSoFar {
    /// "THOR health since the previous report:...".
    pub health: String,
    pub hook_failures: usize,
    /// Hook failures that were the machine going to sleep or shutting down;
    /// not counted in `hook_failures`.
    #[serde(default)]
    pub host_wide_failures: usize,
    pub skew_events: usize,
    /// "REFUSAL OUTCOMES since the previous report:...".
    pub refusals: String,
    /// The probable false blocks, at most `FALSE_BLOCKS_LISTED`.
    pub false_blocks: Vec<FalseBlock>,
    /// How many more there were.
    pub false_blocks_more: usize,
    /// What the false-block sweep found when the evaluation started: rules
    /// that would refuse real calls which ran fine (`serve::sweep`). Silent
    /// when empty.
    #[serde(default)]
    pub sweep: Vec<SweepHit>,
    /// How many more than `sweep` lists.
    #[serde(default)]
    pub sweep_more: usize,
    /// The sweep had not covered the whole record of real calls yet when the
    /// evaluation started.
    #[serde(default)]
    pub sweep_partial: bool,
    /// The calls a rule let through because the owner himself asked for the step (the hook's
    /// own records, `serve::owner_asked`), one line each, at most `OWNER_ASKED_LISTED`. Listed
    /// for the owner: THOR proved the quoted words were his, never that they asked for that step.
    #[serde(default)]
    pub owner_asked: Vec<String>,
    /// How many more than `owner_asked` lists.
    #[serde(default)]
    pub owner_asked_more: usize,
}

/// How many calls let through on the owner's words one evaluation lists.
pub const OWNER_ASKED_LISTED: usize = 12;

/// `SignalsSoFar` for the events after log seq `prev_report_seq` (the project's
/// previous report, 0 for none) up to `started_seq`. Every session's refused
/// calls count, the evaluating session's own included (all of it is on the log
/// before the start); the machine section leaves that session's out for the
/// evaluation itself. `host_wide_ids`: see `health_facts`.
pub fn signals_so_far(
    store: &EventStore,
    prev_report_seq: i64,
    started_seq: i64,
    host_wide_ids: &HashSet<String>,
) -> SignalsSoFar {
    signals_so_far_of(store, None, prev_report_seq, started_seq, host_wide_ids)
}

/// `signals_so_far` for the evaluation of `project`: its refusal outcomes and probable false
/// blocks are those of its own rules and of the rules of no project (`refusal_outcomes`).
pub fn signals_so_far_of(
    store: &EventStore,
    project: Option<&str>,
    prev_report_seq: i64,
    started_seq: i64,
    host_wide_ids: &HashSet<String>,
) -> SignalsSoFar {
    let window: Vec<Event> =
        store.events_since(prev_report_seq).unwrap_or_default().into_iter().filter(|e| e.seq <= started_seq).collect();
    // THOR's own health is the machine's, not the project's: a hook that
    // failed to launch or a filing refused as version skew, already listed in
    // ANY project's counting evaluation, is not listed again by the first
    // evaluation of another project
    // came back in a new project).
    let health_from = prev_report_seq.max(newest_counting_evaluation_seq_of_any_project(store));
    let health_window: Vec<Event> = window.iter().filter(|e| e.seq > health_from).cloned().collect();
    let health = health_facts(&health_window, "since the previous report", host_wide_ids);
    let log = LogAt::new(store, started_seq);
    // Before the start, the evaluating session's own verified refusals count:
    // they are on the log already and cannot be provoked for the report. Only
    // inside the evaluation itself are they proof of nothing (the machine
    // section).
    let outcomes = refusal_outcomes(&log, &window, None, project);
    SignalsSoFar {
        health: health.sentence,
        hook_failures: health.hook_failures,
        host_wide_failures: health.host_wide_failures,
        skew_events: health.skew_events,
        refusals: refusal_outcomes_sentence(&outcomes, "since the previous report", REFUSALS_OF_EVERY_SESSION),
        false_blocks_more: outcomes.blocks.len().saturating_sub(FALSE_BLOCKS_LISTED),
        false_blocks: outcomes.blocks.into_iter().take(FALSE_BLOCKS_LISTED).collect(),
        ..SignalsSoFar::default()
    }
}

/// DISPUTES TO VERIFY of the machine section: the disputes the start froze
/// and how each stood at F - verified by call 1 (a check hung), by call 2 (a
/// reason of at least twenty characters), settled by a retract, or not
/// verified. From each rule's own events; the evaluating session types none
/// of it.
pub(super) fn frozen_disputes_section(log: &LogAt, start: &EvaluationStart, session: &str) -> String {
    let list = start.frozen.dispute_list();
    let mut out = format!("\n\nDISPUTES TO VERIFY (frozen at the start): {} rule(s).", list.len());
    for dispute in list {
        let events = log.entity(&dispute.id);
        let verdicts = recorded_write_verdicts(&events);
        let door = |e: &Event| door_words(&write_door(e, &verdicts, session));
        let settled = events
            .iter()
            .filter(|e| e.seq > start.frozen.started_seq && changes_an_item(e.kind) && !RESERVED_ACTORS.contains(&e.actor.as_str()))
            .find_map(|e| {
                if e.kind == EventKind::FactRetracted {
                    return Some(format!(
                        "settled by a retract at log seq {} by {} - reason: {}",
                        e.seq,
                        door(e),
                        plain(&tombstone_reason(&e.body))
                    ));
                }
                let (before, after) = (item_before(&events, e.seq)?, parse_body(&e.body).ok()?);
                if after.check.is_some() && after.check != before.check {
                    let hung = after.check.as_ref().map(check_named).unwrap_or_default();
                    return Some(format!("verified by call 1 (a check was hung: {}) at log seq {} by {}", plain(&hung), e.seq, door(e)));
                }
                let because = because_reason(&e.body).filter(|r| r.trim().chars().count() >= DISPUTE_REASON_MIN_CHARS)?;
                Some(format!("verified by call 2 (the dispute confirmed) at log seq {} by {} - reason: {}", e.seq, door(e), plain(&because)))
            });
        let last_record = events.iter().rev().find_map(|e| trial_of(e).ok().flatten());
        let line = settled.unwrap_or_else(|| match last_record {
            Some(record) if dispute_arguments(record.fields()).is_empty() => {
                "no dispute stands on it any more (a later trial of THOR's own replaced it)".to_string()
            }
            _ => "NOT verified - the report is held until a call settles it".to_string(),
        });
        out.push_str(&format!("\n- '{}': {line}", plain(&dispute.id)));
    }
    out
}

pub fn render_machine_section(store: &EventStore, start: &EvaluationStart, filed_seq: i64) -> String {
    machine_section(store, start, filed_seq).0
}

/// The numbers of the machine section `render_machine_section` writes for the
/// same arguments - what a filing's receipt summarises.
pub fn machine_section_summary(store: &EventStore, start: &EvaluationStart, filed_seq: i64) -> MachineSummary {
    machine_section(store, start, filed_seq).1
}

pub(super) fn machine_section(store: &EventStore, start: &EvaluationStart, filed_seq: i64) -> (String, MachineSummary) {
    let frozen = &start.frozen;
    let n = frozen.started_seq;
    let session = frozen.session.as_str();
    let project = Some(frozen.project.as_str());
    let log = LogAt::new(store, filed_seq);
    let window: Vec<Event> =
        store.events_since(n).unwrap_or_default().into_iter().filter(|e| e.seq <= filed_seq).collect();
    let mut summary = MachineSummary { started_seq: n, filed_seq, listed: frozen.judgement.len(), ..MachineSummary::default() };
    let mut out = gate::machine_section_begin(n, filed_seq);
    out.push_str("\nEvery line of this machine section was computed by THOR from its event log; the evaluating session typed none of it.");

    // ---- header: who took part, from the recorded verifications in the window
    let mut agents: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut main_seen = false;
    for event in window.iter().filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR) {
        let Ok(body) = serde_json::from_str::<serde_json::Value>(&event.body) else { continue };
        let attested = body.get("attested").and_then(|v| v.as_bool()).unwrap_or(false);
        if !attested || body.get("session").and_then(|v| v.as_str()) != Some(session) {
            continue;
        }
        match body.get("agent_id").and_then(|v| v.as_str()) {
            Some(agent) => {
                agents.insert(plain(agent));
            }
            None => main_seen = true,
        }
    }
    let mut who: Vec<String> = Vec::new();
    if main_seen || agents.is_empty() {
        who.push("the main session".to_string());
    }
    who.extend(agents.iter().map(|a| format!("agent {a}")));
    out.push_str(&format!(
        "\nEVALUATION: project '{}'; session {} ({}); started by {} (THOR's record '{}', itself written at log seq {}); N = {n} is the log position the start \
         note names, F = {filed_seq} is the filing.",
        plain(&frozen.project),
        plain(session),
        who.join(", "),
        plain(&frozen.started_by),
        plain(&start.id),
        start.seq
    ));
    out.push_str(&health_line(&window));

    // ---- EARLIER ROUNDS: an earlier evaluation of
    // this project, closed as void or superseded before this one started and
    // within its open window, so restarted evaluations never hide the work
    // done in the round before. Only when there is one: a section without
    // earlier rounds is byte for byte what it always was.
    let earlier = earlier_rounds(store, &log, start, filed_seq);
    if !earlier.is_empty() {
        out.push_str(&format!(
            "\nEARLIER ROUNDS of this project closed before this one: {}. Their verdicts and edits stay on record; this \
             evaluation does not judge them again.",
            earlier.len()
        ));
        earlier.iter().for_each(|line| out.push_str(line));
    }

    // ---- JUDGEMENT
    out.push_str(&format!("\n\nJUDGEMENT: {} item(s) on the frozen list.", frozen.judgement.len()));
    for id in &frozen.judgement {
        let events = log.entity(id);
        let verdicts = recorded_write_verdicts(&events);
        let in_window = |e: &&Event| e.seq > n;
        let mark = events
            .iter()
            .filter(in_window)
            .filter(|e| matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise))
            .filter_map(|e| match write_door(e, &verdicts, session) {
                WriteDoor::Attested { agent_id } => Some((e, agent_id)),
                _ => None,
            })
            .next_back();
        let credited = if mark.is_none() { credited_in(&events, n, session) } else { None };
        let line = if let Some((other, seq)) = credited {
            summary.credited += 1;
            format!(
                "settled by session {} - an attested THOR call of that session changed it at log seq {seq} (credited to \
                 that session; not this evaluation's to judge)",
                plain(&other)
            )
        } else if let Some((event, agent_id)) = mark {
            let word = if event.kind == EventKind::ItemMarkedUseful {
                summary.useful += 1;
                "useful"
            } else {
                summary.noise += 1;
                "noise"
            };
            format!("{word} - verdict at log seq {} by {}", event.seq, by_whom(&agent_id))
        } else {
            let at_start = item_before(&events, n + 1);
            let at_filing = item_before(&events, i64::MAX);
            let off_track = match (&at_start, &at_filing) {
                (_, None) => true,
                (Some(before), Some(now)) => before.kind != Kind::Report && now.kind == Kind::Report,
                (None, Some(_)) => false,
            };
            let last_write = events.iter().filter(in_window).rfind(|e| changes_an_item(e.kind));
            match (off_track, last_write, &at_filing) {
                (true, Some(event), _) if matches!(write_door(event, &verdicts, session), WriteDoor::Attested { .. }) => {
                    summary.gone += 1;
                    let how = if event.kind == EventKind::FactRetracted {
                        format!("retracted - reason: {}", plain(&tombstone_reason(&event.body)))
                    } else {
                        "taken off the rule track".to_string()
                    };
                    format!("{how}, at log seq {} by {}", event.seq, door_words(&write_door(event, &verdicts, session)))
                }
                (false, _, Some(now)) if now.bindings.iter().any(|b| matches!(b, Binding::Always)) => {
                    summary.pinned += 1;
                    "pinned - owes no verdict".to_string()
                }
                _ => {
                    summary.skipped += 1;
                    "skipped - no verdict from this evaluation (the report's own not-judgeable tag gives the reason)".to_string()
                }
            }
        };
        out.push_str(&format!("\n- '{}': {line}", plain(id)));
    }
    let share = match summary.useful + summary.noise {
        0 => "no verdict was given".to_string(),
        given => format!("{}% useful of {given} verdict(s)", (summary.useful * 100 + given / 2) / given),
    };
    let credited = match summary.credited {
        0 => String::new(),
        n => format!(", {n} settled by another session's attested call"),
    };
    out.push_str(&format!(
        "\ntotals: {} useful, {} noise, {} skipped, {} retracted or taken off the rule track, {} pinned{credited}; {share}.",
        summary.useful, summary.noise, summary.skipped, summary.gone, summary.pinned
    ));

    // ---- PINNED RE-READ (only when the evaluation listed any)
    if !frozen.reread.is_empty() {
        out.push_str(&format!(
            "\n\nPINNED RE-READ: {} pinned note(s) on the frozen list. A pinned note is re-read - read with get and confirmed \
             with a useful mark, or rewritten - and never unpinned by the assistant.",
            frozen.reread.len()
        ));
        let reads = log.entity(&note_read_entity(session));
        let reads = note_reads_in(&reads);
        for id in &frozen.reread {
            let events = log.entity(id);
            let verdicts = recorded_write_verdicts(&events);
            let at_start = item_before(&events, n + 1);
            let attested = |e: &&Event| matches!(write_door(e, &verdicts, session), WriteDoor::Attested { .. });
            let confirmed = events.iter().filter(|e| e.seq > n && e.kind == EventKind::ItemMarkedUseful).rfind(attested);
            let rewritten = events
                .iter()
                .filter(|e| e.seq > n && e.kind == EventKind::FactRevised)
                .filter(|e| {
                    item_before(&events, e.seq + 1).is_some_and(|now| at_start.as_ref().is_some_and(|before| before.text != now.text))
                })
                .rfind(attested);
            let still_pinned = item_before(&events, i64::MAX)
                .is_some_and(|now| now.bindings.iter().any(|b| matches!(b, Binding::Always)));
            let read = reads.iter().any(|r| r.id == *id && r.at >= frozen.started_unix);
            let on_owner_words = events
                .iter()
                .filter(|e| e.seq > n && changes_an_item(e.kind))
                .any(|e| att_of(&e.body).and_then(|a| a.unpin).is_some_and(|u| u.witnessed));
            let line = match (confirmed, rewritten, still_pinned) {
                (_, _, false) if on_owner_words => "taken down on the owner's own words - settled".to_string(),
                (_, _, false) => "no longer pinned - an unpin without the owner's own words is never an outcome of a re-read".to_string(),
                (_, Some(event), true) => format!("rewritten - revise of its text at log seq {}", event.seq),
                (Some(event), None, true) if read => format!("confirmed - useful mark at log seq {}, after reading it with get", event.seq),
                (Some(event), None, true) => {
                    format!("NOT settled - useful mark at log seq {} but the note was never read with get in this evaluation", event.seq)
                }
                (None, None, true) => "no re-read from this evaluation".to_string(),
            };
            out.push_str(&format!("\n- '{}': {line}", plain(id)));
        }
    }

    // ---- PINNED NOTES TAKEN DOWN THROUGH A TOOL CALL (only when there is one). Every
    // one is listed, whatever its reason: the owner sees what got past the gate.
    let taken_down = match tool_unpins(store, frozen.prev_report_seq, filed_seq) {
        Ok(list) => list,
        Err(error) => {
            out.push_str(&format!("

PINNED NOTES TAKEN DOWN THROUGH A TOOL CALL: could not be checked ({error})."));
            Vec::new()
        }
    };
    if !taken_down.is_empty() {
        out.push_str(&format!(
            "\n\nPINNED NOTES TAKEN DOWN THROUGH A TOOL CALL since the previous evaluation: {}. Every one is listed for the \
             owner, whatever the reason given; each line says how THOR let it through.",
            taken_down.len()
        ));
        for u in &taken_down {
            out.push_str(&format!("\n- {}", unpin_line(u)));
        }
    }

    // ---- TEETH
    out.push_str("\n\nTEETH: ");
    match &frozen.machine {
        Some(machine) => out.push_str(&format!(
            "THOR tried {} old rule(s) itself at the start (time box {} s): {} bite, {} note(s), {} pending check(s) hung, {} \
             blocked, {} need the agent, {} need only their literal named (A4), {} tried again and left as they were, not reached: {}.",
            machine.items.len(),
            machine.box_secs,
            machine.bites,
            machine.notes,
            machine.pending_hung,
            machine.blocked,
            machine.needs_agent,
            machine.a4_only,
            machine.left_as_they_were(),
            machine.not_reached
        )),
        None => out.push_str("THOR's pass over the old rules left no record."),
    }
    summary.teeth_listed = frozen.batch().len() + frozen.a4_list().len();
    for (name, ids) in [("frozen batch", frozen.batch()), ("frozen A4 list", frozen.a4_list())] {
        out.push_str(&format!("\n{name}: {} rule(s).", ids.len()));
        for id in ids {
            out.push_str(&format!("\n- '{}': {}", plain(id), settled_how(&log.entity(id), n, session)));
        }
    }
    // Every rule of this project (its own or global) retracted, archived,
    // taken off the rule track or given a lower severity in the window; every
    // note by dispute and every accept_refusing written in it.
    let mut weakened: Vec<String> = Vec::new();
    // Every rule whose CHECK an agent cleared or changed in the window (a
    // weakening the gate lets through with a because). THOR's own verdicts clear
    // a check too (a note, by its trial) and are the pass's, so only a write
    // by someone else is listed.
    let mut checks: Vec<String> = Vec::new();
    for event in window.iter().filter(|e| matches!(e.kind, EventKind::FactRevised | EventKind::FactRetracted | EventKind::FactCreated)) {
        let events = log.entity(&event.entity_id);
        let verdicts = recorded_write_verdicts(&events);
        let door = door_words(&write_door(event, &verdicts, session));
        let id = plain(&event.entity_id);
        let after = parse_body(&event.body).ok();
        if event.kind == EventKind::FactCreated {
            continue;
        }
        let Some(before) = item_before(&events, event.seq) else { continue };
        if !before.kind.can_fire() || !project_applies_to(before.project.as_deref(), project) {
            continue;
        }
        let because = || plain(&because_reason(&event.body).unwrap_or_else(|| "no reason recorded".to_string()));
        if event.kind == EventKind::FactRevised && !RESERVED_ACTORS.contains(&event.actor.as_str()) {
            if let Some(after) = after.as_ref().filter(|a| a.kind.can_fire()) {
                let changed = gate::weakenings(&before, after).iter().any(|w| matches!(w.label, "check cleared" | "check changed"));
                if let (true, Some(old)) = (changed, &before.check) {
                    let what = match &after.check {
                        None => format!("check cleared ({})", plain(&check_in_words(old))),
                        Some(new) if check_file_of(old) != check_file_of(new) => {
                            format!("check moved from {} to {}", plain(&check_in_words(old)), plain(&check_in_words(new)))
                        }
                        Some(new) => format!("check changed from {} to {}", plain(&check_named(old)), plain(&check_named(new))),
                    };
                    checks.push(format!("\n- '{id}': {what} at log seq {} by {door} - reason: {}", event.seq, because()));
                }
            }
        }
        // A RETRACT TAKES ITS CHECK WITH IT: a fold
        // that retracted a rule whose check still held listed it only as
        // "retracted", so the lost guard was invisible. Listed here too.
        if event.kind == EventKind::FactRetracted && !RESERVED_ACTORS.contains(&event.actor.as_str()) {
            if let Some(old) = &before.check {
                checks.push(format!(
                    "\n- '{id}': check lost with the retract ({}) at log seq {} by {door} - reason: {}",
                    plain(&check_in_words(old)),
                    event.seq,
                    plain(&tombstone_reason(&event.body))
                ));
            }
        }
        if event.kind == EventKind::FactRetracted {
            weakened.push(format!(
                "\n- '{id}': retracted at log seq {} by {door} - reason: {}",
                event.seq,
                plain(&tombstone_reason(&event.body))
            ));
        } else if let Some(after) = after {
            if !after.kind.can_fire() {
                let reason = after
                    .tags
                    .iter()
                    .filter(|t| !before.tags.contains(t))
                    .find_map(|t| t.strip_prefix("archived:"))
                    .map(plain)
                    .unwrap_or_else(because);
                let word = if after.tags.iter().any(|t| t.starts_with("archived:") && !before.tags.contains(t)) {
                    "archived"
                } else {
                    "taken off the rule track"
                };
                weakened.push(format!("\n- '{id}': {word} at log seq {} by {door} - reason: {reason}", event.seq));
            } else if crate::item::severity_rank(after.severity) > crate::item::severity_rank(before.severity) {
                weakened.push(format!(
                    "\n- '{id}': severity lowered from {} to {} at log seq {} by {door} - reason: {}",
                    severity_name(before.severity),
                    severity_name(after.severity),
                    event.seq,
                    because()
                ));
            }
        }
    }
    out.push_str(&format!(
        "\nrules retracted, archived, taken off the rule track or given a lower severity in the window: {}.",
        weakened.len()
    ));
    weakened.iter().for_each(|line| out.push_str(line));
    out.push_str(&format!(
        "\nrules whose check was cleared, moved or changed by an agent's write rather than THOR's own trial in the window: {}.",
        checks.len()
    ));
    checks.iter().for_each(|line| out.push_str(line));
    summary.checks_weakened = checks.len();
    out.push_str(&disputes_in_window(&window, &log, project, session));
    out.push_str(&frozen_disputes_section(&log, start, session));
    if let Some(said) = &frozen.said {
        out.push_str(&said_section(&log, &window, start, said, project));
    }

    // ---- OPEN POINTS: THOR's own as the start's pass left them, each with
    // how many valid evaluations carried it (recorded by the validator,
    // Then the legacy ones.
    let points = frozen.machine.as_ref().map(|m| m.points.as_slice()).unwrap_or(&[]);
    let legacy: Vec<&String> = frozen.open_points.iter().filter(|id| !is_machine_point_id(id)).collect();
    out.push_str(&format!("\n\nOPEN POINTS: {} of THOR's own, {} legacy.", points.len(), legacy.len()));
    for point in points {
        let carriers = carriers_of(store, &frozen.project, &point.blocker.subject, filed_seq);
        let carried = carriers.len();
        let queue = match carried {
            0 => String::new(),
            _ => format!(" - in the owner queue: the owner decides - {}", carriers_last(&carriers)),
        };
        let holds = match point.rules.len() {
            0 => "no rule this start's pass tried (it kept the point because its blocker still holds; doctor lists the rules)".to_string(),
            n => format!("{n} rule(s)"),
        };
        out.push_str(&format!(
            "\n- '{}' about '{}' ({}): holds {holds}; carried by {carried} valid evaluation(s){queue}",
            plain(&point.id),
            plain(&point.blocker.subject),
            plain(&point.blocker.code)
        ));
    }
    if !legacy.is_empty() {
        let named = legacy.iter().map(|id| format!("'{}'", plain(id))).collect::<Vec<_>>().join(", ");
        out.push_str(&format!("\n- legacy, filed by an agent before THOR wrote them itself (they settle nothing): {named}"));
    }

    // ---- REFUSED: what the hook refused in the window, split by whether a
    // real tool call stands behind it.
    let (mut verified, mut unchecked, mut never_proof, mut trial_refused) = (0usize, 0usize, 0usize, 0usize);
    // A call the evaluating session made inside its own evaluation proves no
    // tooth, whatever its transcript holds.
    let mut own_session = 0usize;
    // Writes the trial refused in OTHER sessions during the window: not this
    // evaluation's, counted apart.
    let mut trial_refused_elsewhere = 0usize;
    // The rule each counted refusal was about, so none is anonymous.
    let mut hook_rules: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut trial_rules: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for event in window.iter().filter(|e| e.kind == EventKind::GateRefused) {
        if event.actor == TEETH_WRITE_ACTOR {
            if event.session_id == session {
                trial_refused += 1;
                *trial_rules.entry(plain(&event.entity_id)).or_default() += 1;
            } else {
                trial_refused_elsewhere += 1;
            }
            continue;
        }
        *hook_rules.entry(plain(&event.entity_id)).or_default() += 1;
        if event.actor == ASSISTANT_DELIVERY_ACTOR && event.session_id == session {
            own_session += 1;
            never_proof += 1;
        } else if event.actor == ASSISTANT_DELIVERY_ACTOR {
            match recorded_refusal_verdicts(&log.entity(&event.entity_id)).get(&event.seq) {
                Some((true, _)) => verified += 1,
                Some((false, _)) => never_proof += 1,
                None => unchecked += 1,
            }
        } else {
            never_proof += 1;
        }
    }
    out.push_str(&format!(
        "\n\nREFUSED: during the evaluation itself (log seq {n} to {filed_seq}; work before it is not counted here) the \
         hook refused {verified} real tool call(s) (verified in a session's transcript); {never_proof} probe or hand-fed refusal(s) (never proof); {unchecked} not verified yet; {trial_refused} write(s) \
         refused by THOR's own trial."
    ));
    if !hook_rules.is_empty() {
        out.push_str(&format!(" Rules the hook refused: {}.", refused_rules_named(&hook_rules)));
    }
    if !trial_rules.is_empty() {
        out.push_str(&format!(" Rules whose write the trial refused: {}.", refused_rules_named(&trial_rules)));
    }
    if trial_refused_elsewhere > 0 {
        out.push_str(&format!(
            " {trial_refused_elsewhere} more write(s) refused by the trial in other sessions during the window are not counted here."
        ));
    }
    if own_session > 0 {
        out.push_str(&format!(
            " {own_session} of the refusals never proof were calls the evaluating session made itself during this \
             evaluation - refused during the session's own evaluation, not proof."
        ));
    }

    out.push_str(&refusal_outcomes_line(&log, &window, session));
    out.push_str(&false_block_sweep_line(frozen));

    // ---- SIDE DOORS: every write in the window, on an item of this project
    // or made in the evaluating session, that did not come through an
    // attested THOR call - and the ones whose check is still to come.
    let mut side_doors: Vec<String> = Vec::new();
    let mut unverified: Vec<String> = Vec::new();
    for event in window.iter().filter(|e| ATTESTED_WRITE_KINDS.contains(&e.kind)) {
        if RESERVED_ACTORS.contains(&event.actor.as_str()) {
            continue;
        }
        let events = log.entity(&event.entity_id);
        let ours = event.session_id == session
            || events
                .iter()
                .filter(|e| changes_an_item(e.kind))
                .filter_map(|e| parse_body(&e.body).ok())
                .next_back()
                .is_some_and(|item| project_applies_to(item.project.as_deref(), project));
        if !ours {
            continue;
        }
        let verdicts = recorded_write_verdicts(&events);
        let line = |door: &str| format!("\n- '{}' {} at log seq {}: {door}", plain(&event.entity_id), event.kind.as_str(), event.seq);
        match verdicts.get(&event.seq) {
            Some(verdict) if verdict.attested => {}
            Some(verdict) => side_doors.push(line(&plain(&verdict.why))),
            // Judged against THIS session: another session's write that waits
            // for its check is that session's to attest at its own Stop.
            None => match write_door(event, &verdicts, session) {
                WriteDoor::Outside(door) => side_doors.push(line(&plain(&door))),
                WriteDoor::Pending => unverified.push(line("a THOR call not verified yet")),
                _ => {}
            },
        }
    }
    summary.side_doors = side_doors.len();
    summary.unverified = unverified.len();
    out.push_str(&format!(
        "\n\nSIDE DOORS: {} write(s) outside an attested THOR call during the evaluation itself (log seq {n} to {filed_seq}).",
        side_doors.len()
    ));
    side_doors.iter().for_each(|line| out.push_str(line));
    out.push_str(&format!("\nchecked at the end of this turn: {} write(s).", unverified.len()));
    unverified.iter().for_each(|line| out.push_str(line));
    (out, summary)
}

/// WHAT THE OWNER SAID, for the machine section: the counts THOR knows from its
/// own log and the start record - how many messages were on the frozen list, how
/// many wait for the next evaluation, whether the session printed the list, how
/// many notes were created or revised in the window. Which wishes the writer
/// stored is the writer's own word and is not verified here.
pub(super) fn said_section(log: &LogAt, window: &[Event], start: &EvaluationStart, said: &SaidFrozen, project: Option<&str>) -> String {
    let printed = said_printed_in(&log.entity(ORDER_EVIDENCE_ID), &start.id);
    let mut touched: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for event in window.iter().filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised)) {
        if RESERVED_ACTORS.contains(&event.actor.as_str()) {
            continue;
        }
        let events = log.entity(&event.entity_id);
        let Some(head) = item_before(&events, i64::MAX) else { continue };
        if head.kind != Kind::Report && project_applies_to(head.project.as_deref(), project) {
            touched.insert(event.entity_id.as_str());
        }
    }
    format!(
        "\n\nWHAT THE OWNER SAID: {} message(s) typed since the previous evaluation were on the frozen list ({} printable, {} \
         wait for the next evaluation); the print command ran in this session after the start: {}; {} transcript file(s) \
         could not be read; {} note(s) were created or revised in the window (every note written there, not only \
         the wishes). Which wishes were stored, or that there were none, is in the writer's own text below: THOR cannot \
         verify that judgement.",
        said.total,
        said.shown,
        said.waiting(),
        if printed { "yes" } else { "no" },
        said.unreadable,
        touched.len()
    )
}

/// The rules a REFUSED line names: each with how many refusals it had when
/// more than one, at most `FALSE_BLOCKS_LISTED` of them, then how many more.
pub(super) fn refused_rules_named(rules: &std::collections::BTreeMap<String, usize>) -> String {
    let mut named: Vec<String> = rules
        .iter()
        .take(FALSE_BLOCKS_LISTED)
        .map(|(rule, n)| if *n > 1 { format!("'{rule}' ({n}x)") } else { format!("'{rule}'") })
        .collect();
    if rules.len() > FALSE_BLOCKS_LISTED {
        named.push(format!("and {} more", rules.len() - FALSE_BLOCKS_LISTED));
    }
    named.join(", ")
}

/// FALSE-BLOCK SWEEP, for the machine section: what the sweep found when the
/// evaluation started (`serve::sweep`, frozen in the start record), so the
/// filed report records it beside the proxy that cannot see it. Nothing when
/// the sweep found nothing.
pub(super) fn false_block_sweep_line(frozen: &Frozen) -> String {
    let Some(signals) = frozen.machine.as_ref().and_then(|m| m.signals.as_ref()).filter(|s| !s.sweep.is_empty()) else {
        return String::new();
    };
    let ids: Vec<String> = signals.sweep.iter().map(|h| format!("'{}'", plain(&h.rule))).collect();
    format!(
        "\nFALSE-BLOCK SWEEP at the start: {} item(s) would refuse or fire on real calls or replies of the last 30 days \
         that ran fine: {}{} (the start note lists each with its example).",
        signals.sweep.len() + signals.sweep_more,
        ids.join(", "),
        if signals.sweep_more > 0 { format!(" and {} more", signals.sweep_more) } else { String::new() }
    )
}

/// REFUSAL OUTCOMES, for the machine section: of the real refusals the hook
/// made in the window (the same ones the REFUSED line calls verified, the
/// evaluating session's own calls left out), how many were followed, before
/// F, by a weakening or retract of the refusing rule - a probable false
/// block (`crate::refusal_outcome`). Derived from the log, never typed.
pub(super) fn refusal_outcomes_line(log: &LogAt, window: &[Event], session: &str) -> String {
    // Every project's rules: this line is part of the machine section, which the
    // checker compares byte for byte with its own rendering.
    let outcomes = refusal_outcomes(log, window, Some(session), None);
    format!(
        "\n{}{}",
        refusal_outcomes_sentence(&outcomes, "in the window", REFUSALS_OF_OTHER_SESSIONS),
        false_block_lines(&outcomes.blocks)
    )
}
