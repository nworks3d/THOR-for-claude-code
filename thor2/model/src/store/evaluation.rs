use super::*;

/// The id of the start record of `project`'s evaluation starting at log
/// position `n`: the project folded to lower-case ASCII letters, digits and
/// single hyphens, so any project name gives a plain, greppable id.
pub fn evaluation_start_id(project: &str, n: i64) -> String {
    format!("{EVALUATION_START_PREFIX}{}-{n}", slug(project, "project"))
}

/// `body` with the trailing key `"frozen":{...}` spliced on, byte for byte
/// the way `body_with_because` splices `because`. Public so a test can write
/// a start record raw (a test holds no THOR actor token).
pub fn body_with_frozen(body: &str, frozen: &Frozen) -> Result<String, serde_json::Error> {
    let frozen = serde_json::to_string(frozen)?;
    debug_assert!(body.ends_with('}'), "every event body written here is a JSON object");
    Ok(format!("{},\"frozen\":{frozen}}}", &body[..body.len() - 1]))
}

/// The frozen lists an event body carries, if any.
pub fn frozen_of(body: &str) -> Option<Frozen> {
    let value = serde_json::from_str::<serde_json::Value>(body).ok()?;
    serde_json::from_value(value.get("frozen")?.clone()).ok()
}

/// The start record `event` is, when it is one: a `fact_created` by
/// `eval-machine` on an `evaluation-start-` id whose body carries `frozen`.
/// Anything else - an event by another actor included, which the fence
/// never lets through - is not a start.
pub(super) fn start_of_event(event: &Event) -> Option<EvaluationStart> {
    if event.kind != EventKind::FactCreated
        || event.actor != EVAL_MACHINE_ACTOR
        || !event.entity_id.starts_with(EVALUATION_START_PREFIX)
    {
        return None;
    }
    Some(EvaluationStart { id: event.entity_id.clone(), seq: event.seq, frozen: frozen_of(&event.body)?, batch_seq: None })
}


/// The one current head of the start record `id` as read in `events`. The
/// closing writes pass it as the parent of their revise, so a writer that got in
/// between the read and the write turns the call into a conflict instead of a
/// second batch or close stacked silently on top.
pub(super) fn single_head(events: &[Event], id: &str) -> Result<String, WriteError> {
    let heads = thor_core::cas::compute_head_sets(events);
    let set = heads.get(id).filter(|set| set.heads.len() == 1);
    set.and_then(|set| set.heads.iter().next().cloned())
        .ok_or_else(|| WriteError::Store(anyhow::anyhow!("'{id}' has no single current head on this log")))
}
/// The revise that batches, voids or supersedes a start record, written on the head the
/// caller read: a writer that got in since is a conflict, never a second revise on top.
pub(super) fn append_closing(store: &mut EventStore, actor: &str, session: &str, id: &str, head_seen: &str, body: &str) -> Result<Event, WriteError> {
    store.append_mutate_checked(session, session, actor, EventKind::FactRevised, id, Some(head_seen), body).map_err(WriteError::Store)
}

/// Every start record in `events` (created and revised events of start
/// records, in log order), each with the lists its record holds NOW: a later
/// `fact_revised` by `eval-machine` on the same record - the batch record, or
/// the one that closes it as void - replaces the frozen lists the start
/// wrote, and is the only thing that can.
pub(super) fn starts_in(events: &[Event]) -> Vec<EvaluationStart> {
    let mut starts: Vec<EvaluationStart> = Vec::new();
    for event in events {
        if let Some(start) = start_of_event(event) {
            starts.push(start);
            continue;
        }
        let revised = event.kind == EventKind::FactRevised
            && event.actor == EVAL_MACHINE_ACTOR
            && event.entity_id.starts_with(EVALUATION_START_PREFIX);
        if !revised {
            continue;
        }
        let Some(frozen) = frozen_of(&event.body) else { continue };
        if let Some(start) = starts.iter_mut().find(|s| s.id == event.entity_id) {
            // The batch record is the revise that ADDS the batch; a later
            // one (the void mark) leaves its seq alone.
            if !start.frozen.decided() && frozen.decided() {
                start.batch_seq = Some(event.seq);
            }
            start.frozen = frozen;
        }
    }
    starts
}

/// What an evaluation of `project` by `session` starting now freezes FIRST,
/// computed from the log alone: the judgement list
/// (`evaluation_judgement_list`, attested verdicts only) and the project's
/// open points. N is the log's tip. The batch, the A4 list and the machine's
/// decisions are not in it: THOR's machine pass writes them after the start
/// record is on the log (`record_evaluation_batch`). Pure: nothing is written. `None` when the
/// log cannot be read: no evaluation starts on a log nobody can read.
pub fn frozen_now(store: &EventStore, session: &str, project: &str, started_by: &str, started_unix: i64) -> Option<Frozen> {
    let started_seq = store.log_tip().ok()?;
    let outranked = outranked_places(store, project).ok()?;
    let judged = evaluation_judgement_candidates(store, Some(project), session, started_seq).ok()?;
    let listed = judgement_list_cap(judged.ids.len());
    let judgement: Vec<String> = judged.ids.iter().take(listed).cloned().collect();
    let reread = evaluation_reread_list(store, Some(project), started_unix, started_seq).ok()?;
    // The project's own points, then THOR's store-wide one, which every
    // project's evaluation holds the rules with no project by.
    let open_points: Vec<String> = open_points(store, Some(project))
        .ok()?
        .into_iter()
        .chain(open_points(store, None).ok()?.into_iter().filter(|p| p.machine))
        .map(|p| p.id)
        .collect();
    let mut fired = session_firings(store, session, &judgement, started_seq).ok()?;
    // An item on the list that this session never saw fire: where it fired
    // in the project's other sessions, so it can be judged with context.
    let elsewhere: Vec<String> = judgement.iter().filter(|id| !fired.contains_key(*id)).cloned().collect();
    fired.extend(other_session_firings(store, session, project, &elsewhere, started_seq).ok()?);
    if judgement.len() > FIRED_FULL_LIST_MAX {
        fired.values_mut().for_each(|f| f.triggers.truncate(1));
    }
    Some(Frozen {
        session: session.to_string(),
        project: project.to_string(),
        started_seq,
        started_by: started_by.to_string(),
        started_unix,
        prev_report_seq: newest_counting_evaluation_seq(store, Some(project)),
        judgement_later: judged.ids.len() - listed.min(judged.ids.len()),
        judgement,
        reread,
        batch: None,
        batch_later: 0,
        a4_list: None,
        open_points,
        machine: None,
        void: None,
        superseded: None,
        fired,
        outranked,
        report_id: String::new(),
        said: None,
    })
}

/// Append the start record: one `fact_created`, straight onto the log - not
/// through `declare` (a start is THOR's own record, not a claim for the write
/// gate to judge). Only `eval-machine` writes one; `item` must be a Report on
/// an `evaluation-start-` id carrying `EVALUATION_START_TAG`, and the id must
/// not exist yet (two starts racing for the same N: one lands, the other is
/// refused and reads the one that landed).
pub fn record_evaluation_start(
    store: &mut EventStore,
    actor: SystemActor,
    item: &Item,
    frozen: &Frozen,
) -> Result<EvaluationStart, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation start is recorded by THOR's eval-machine only, not by '{}'", actor.name()),
            fix: "let the hook start the evaluation (serve::eval_session::start)".to_string(),
        }));
    }
    let shaped = item.id.starts_with(EVALUATION_START_PREFIX)
        && item.kind == Kind::Report
        && item.tags.iter().any(|t| t == EVALUATION_START_TAG);
    if !shaped {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{}' is not shaped like an evaluation start record", item.id),
            fix: format!("write a Report on an id beginning with '{EVALUATION_START_PREFIX}' tagged '{EVALUATION_START_TAG}'"),
        }));
    }
    let name = fence(store, actor.into(), &item.id)?;
    let body = canonical_body(&normalized(item)).map_err(WriteError::Serialize)?;
    let body = body_with_frozen(&body, frozen).map_err(WriteError::Serialize)?;
    let event = store
        .append_created_unique(&frozen.session, &frozen.session, name, &item.id, &body, |_, _, _| false)
        .map_err(WriteError::Store)?;
    Ok(EvaluationStart { id: item.id.clone(), seq: event.seq, frozen: frozen.clone(), batch_seq: None })
}

/// Write an evaluation report that THOR files itself, for an evaluation with
/// nothing on any list: one `fact_created` by `eval-machine`, in the session of
/// the evaluation, straight onto the log. A tool call can never write it (the
/// tool server's actors are refused the reserved `eval-machine` name), and the
/// validator accepts it only when it recomputes that nothing was to do
/// (`serve::eval_filing`).
pub fn record_machine_filed_report(store: &mut EventStore, actor: SystemActor, session: &str, item: &Item) -> Result<Event, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation report is filed by THOR itself through eval-machine only, not by '{}'", actor.name()),
            fix: "file it with the THOR tool, in the session that runs the evaluation".to_string(),
        }));
    }
    if !gate::is_evaluation_report(item) {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{}' is not an evaluation report", item.id),
            fix: format!("write a Report tagged '{EVALUATION_REPORT_TAG}'"),
        }));
    }
    let name = fence(store, actor.into(), &item.id)?;
    let body = canonical_body(&normalized(item)).map_err(WriteError::Serialize)?;
    store.append_created_unique(session, session, name, &item.id, &body, |_, _, _| false).map_err(WriteError::Store)
}

/// Write the batch record: ONE `fact_revised` by `eval-machine` on the start
/// record `start`, whose body is the record with `text` (the start note, now
/// naming what is the agent's to do) and the frozen lists with `batch`,
/// `a4_list`, `batch_later` and `machine` added. Everything else the start
/// froze - the session, N, the judgement list, the open points - is carried
/// over unchanged. Refused when the record already holds a batch: an
/// evaluation's lists are written once.
// Each argument is a different input of one operation, passed as they are by its 12 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn record_evaluation_batch(
    store: &mut EventStore,
    actor: SystemActor,
    start: &EvaluationStart,
    text: &str,
    batch: Vec<String>,
    batch_later: usize,
    a4_list: Vec<String>,
    machine: MachinePass,
) -> Result<EvaluationStart, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation's batch is recorded by THOR's eval-machine only, not by '{}'", actor.name()),
            fix: "let the hook run the machine pass (serve::eval_session::start)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), &start.id)?;
    let events = store.get_events_by_entity(&start.id).map_err(|e| WriteError::Store(e.into()))?;
    let head = single_head(&events, &start.id)?;
    let current = starts_in(&events).into_iter().next();
    let Some(current) = current else {
        return Err(WriteError::Store(anyhow::anyhow!("'{}' is not an evaluation start record on this log", start.id)));
    };
    if current.frozen.decided() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{}' already holds its batch (log seq {})", start.id, current.batch_seq.unwrap_or(0)),
            fix: "read the start record back (open_evaluation_start): an evaluation's lists are written once".to_string(),
        }));
    }
    if current.frozen.is_void() || current.frozen.is_superseded() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{}' is closed (void or superseded): it is no longer the evaluation running", start.id),
            fix: "start a fresh evaluation (serve::eval_session::start): a closed one is never decided".to_string(),
        }));
    }
    let mut item = show(store, &start.id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    item.text = text.to_string();
    let mut frozen = current.frozen.clone();
    frozen.batch = Some(batch);
    frozen.batch_later = batch_later;
    frozen.a4_list = Some(a4_list);
    frozen.machine = Some(machine);
    let body = canonical_body(&normalized(&item)).map_err(WriteError::Serialize)?;
    let body = body_with_frozen(&body, &frozen).map_err(WriteError::Serialize)?;
    let event = append_closing(store, name, &frozen.session, &start.id, &head, &body)?;
    Ok(EvaluationStart { id: current.id, seq: current.seq, frozen, batch_seq: Some(event.seq) })
}

/// Close the evaluation `start` records as VOID: ONE more
/// `fact_revised` by `eval-machine` on the start record, whose frozen lists
/// carry `void` - the item that was changed behind the evaluation, the log
/// seq of that write and its door - and whose text says so. Everything else
/// the record froze is carried over unchanged. A record that is void already
/// is returned as it is: an evaluation is voided once.
pub fn record_evaluation_void(
    store: &mut EventStore,
    actor: SystemActor,
    start: &EvaluationStart,
    void: &FrozenVoid,
) -> Result<EvaluationStart, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation is closed as void by THOR's eval-machine only, not by '{}'", actor.name()),
            fix: "let the tool server close it (serve::eval_session::void)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), &start.id)?;
    let events = store.get_events_by_entity(&start.id).map_err(|e| WriteError::Store(e.into()))?;
    let head = single_head(&events, &start.id)?;
    let Some(current) = starts_in(&events).into_iter().next() else {
        return Err(WriteError::Store(anyhow::anyhow!("'{}' is not an evaluation start record on this log", start.id)));
    };
    if current.frozen.is_void() {
        return Ok(current);
    }
    let mut item = show(store, &start.id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    item.text = format!("{}\n\n[THOR] THIS EVALUATION IS VOID: {}.", item.text, changed_behind_refusal(void).problem);
    let mut frozen = current.frozen.clone();
    frozen.void = Some(void.clone());
    let body = canonical_body(&normalized(&item)).map_err(WriteError::Serialize)?;
    let body = body_with_frozen(&body, &frozen).map_err(WriteError::Serialize)?;
    append_closing(store, name, &frozen.session, &start.id, &head, &body)?;
    Ok(EvaluationStart { frozen, ..current })
}

/// Close the evaluation `start` records as SUPERSEDED: ONE more
/// `fact_revised` by `eval-machine` on the start record, whose frozen lists
/// carry `superseded` and whose text says so. Called when another session
/// starts the project's evaluation while this one's session has been idle for
/// `EVALUATION_IDLE_MINUTES` or more. Never a void: its verdicts and edits
/// stay on record. A record already closed (void or superseded) is returned
/// as it is.
pub fn record_evaluation_superseded(
    store: &mut EventStore,
    actor: SystemActor,
    start: &EvaluationStart,
    superseded: &FrozenSuperseded,
) -> Result<EvaluationStart, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation is closed as superseded by THOR's eval-machine only, not by '{}'", actor.name()),
            fix: "let the hook close it (serve::eval_session::start)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), &start.id)?;
    let events = store.get_events_by_entity(&start.id).map_err(|e| WriteError::Store(e.into()))?;
    let head = single_head(&events, &start.id)?;
    let Some(current) = starts_in(&events).into_iter().next() else {
        return Err(WriteError::Store(anyhow::anyhow!("'{}' is not an evaluation start record on this log", start.id)));
    };
    if current.frozen.is_void() || current.frozen.is_superseded() {
        return Ok(current);
    }
    let mut item = show(store, &start.id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    item.text = format!("{}\n\n[THOR] THIS EVALUATION WAS SUPERSEDED: {}.", item.text, superseded_words(superseded));
    let mut frozen = current.frozen.clone();
    frozen.superseded = Some(superseded.clone());
    let body = canonical_body(&normalized(&item)).map_err(WriteError::Serialize)?;
    let body = body_with_frozen(&body, &frozen).map_err(WriteError::Serialize)?;
    append_closing(store, name, &frozen.session, &start.id, &head, &body)?;
    Ok(EvaluationStart { frozen, ..current })
}

/// Why an evaluation was superseded, in one plain clause.
pub fn superseded_words(superseded: &FrozenSuperseded) -> String {
    let idle = match superseded.idle_minutes {
        Some(minutes) => format!("{minutes} minute(s)"),
        None => format!("more than {EVALUATION_IDLE_MINUTES} minutes"),
    };
    format!(
        "session {} started this project's evaluation at log seq {} after this evaluation's session had shown no \
         activity for {idle} - one project runs one evaluation at a time. Its verdicts and edits stay on record; only \
         its report can no longer be filed",
        superseded.by_session, superseded.at_seq
    )
}

/// The newest evaluation start of `project` written before log seq
/// `before_seq`, in any session, WHOSE MACHINE PASS FINISHED - where a machine
/// pass reads which rules the previous pass did not reach.
///
/// A start whose pass never finished (its hook was killed, its session went
/// quiet and a later start superseded it) left no record of what it reached,
/// so it is skipped for the newest one that did. Taking it instead handed the
/// next pass an empty list: the order began again at the head, and a pool of
/// rules that stay owed after being tried (a blocker, a need for the agent)
/// kept the same first rules at the head and never reached the rest.
pub fn previous_evaluation_start(store: &EventStore, project: &str, before_seq: i64) -> Option<EvaluationStart> {
    let events = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised], 0).ok()?;
    starts_in(&events)
        .into_iter()
        .filter(|s| s.frozen.project == project && s.seq < before_seq && s.frozen.machine.is_some())
        .max_by_key(|s| s.seq)
}

/// Every evaluation start record written after log seq `since`, in any
/// session, oldest first, each with the lists its record holds now (the batch
/// record and a void mark included, wherever they sit on the log).
pub fn evaluation_starts_after(store: &EventStore, since: i64) -> Vec<EvaluationStart> {
    let Ok(events) = store.events_of_kinds_by_actor(&[EventKind::FactCreated, EventKind::FactRevised], EVAL_MACHINE_ACTOR) else {
        return Vec::new();
    };
    starts_in(&events).into_iter().filter(|s| s.seq > since).collect()
}

/// Every evaluation start record `session` wrote, oldest first.
pub fn evaluation_starts_of_session(store: &EventStore, session: &str) -> Vec<EvaluationStart> {
    let Ok(events) = store.events_of_kinds_in_session(&[EventKind::FactCreated, EventKind::FactRevised], session) else {
        return Vec::new();
    };
    starts_in(&events).into_iter().filter(|s| s.frozen.session == session).collect()
}

/// The id an evaluation report of `project` is filed under on `date`
/// (`YYYY-MM-DD`): `eval-<project>-<date>` when no item holds it, else
/// `eval-<project>-<date>-2`, `-3`, ... - the first one nothing holds. A second
/// evaluation of a project on the same day names the next one, so it never
/// writes over the report of the first. Every text that tells an evaluator
/// which id to use names this one.
pub fn free_evaluation_report_id(store: &EventStore, project: &str, date: &str) -> String {
    let base = format!("eval-{project}-{date}");
    let taken = |id: &str| store.get_events_by_entity(id).map(|events| !events.is_empty()).unwrap_or(false);
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .expect("an unbounded range always yields a free id")
}

/// The refusal of a filing whose id already holds an evaluation report that is
/// not the open evaluation's own: filing over it would overwrite the earlier
/// evaluation's report and never close this one. `None` when the id is free,
/// or holds the evaluating session's own report of this evaluation (a
/// correction of it stays allowed).
pub fn report_id_taken_refusal(store: &EventStore, start: &EvaluationStart, id: &str, date: &str) -> Option<Refusal> {
    match show(store, id) {
        Ok(existing) => {
            if !gate::is_evaluation_report(&existing) || filing_seq_after(store, id, start).is_some() {
                return None;
            }
        }
        // A diverged id has no single item to read, but it is held all the same
        // (`free_evaluation_report_id` counts it taken): filing under it would
        // add to a split history. Any other read failure leaves the id alone.
        Err(ReadError::Diverged(_)) => {}
        Err(_) => return None,
    }
    let free = free_evaluation_report_id(store, &start.frozen.project, date);
    Some(Refusal {
        kind: Default::default(),
        problem: format!(
            "'{id}' already holds an evaluation report that was filed before this evaluation started; filing over it would \
             overwrite that report and this evaluation would stay open"
        ),
        fix: format!("file this evaluation's report under the free id '{free}' (the same call with that id); nothing was written"),
    })
}

/// Whether the evaluation `start` records has filed its OWN report: a live
/// evaluation report of its project, created or newly tagged after the start
/// by a write whose session is the evaluating session. A report another
/// session files for the same project in parallel closes nothing here - it
/// was never this evaluation's report.
pub(super) fn own_report_filed(store: &EventStore, start: &EvaluationStart) -> bool {
    let Ok(events) = store.events_of_kinds_in_session(&[EventKind::FactCreated, EventKind::FactRevised], &start.frozen.session)
    else {
        return false;
    };
    let mut candidates: Vec<&str> = events
        .iter()
        .filter(|e| e.seq > start.seq)
        .filter(|e| parse_body(&e.body).is_ok_and(|item| is_evaluation_report_of(&item, &start.frozen.project)))
        .map(|e| e.entity_id.as_str())
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    candidates.into_iter().any(|id| {
        show(store, id).is_ok_and(|item| is_evaluation_report_of(&item, &start.frozen.project))
            && filed_by_session_after(store, id, start)
    })
}

/// Whether report `id` was FILED for `start`'s project after the start by
/// the evaluating session: the write that made it an evaluation report of
/// that project (its creation, or the revise that tagged it or moved it
/// there) came after the start, in that session. A later correction of a
/// report filed before the start - a typo fix - is not a filing.
pub(super) fn filed_by_session_after(store: &EventStore, id: &str, start: &EvaluationStart) -> bool {
    filing_seq_after(store, id, start).is_some()
}

/// The log seq of the first write that FILED report `id` for `start`'s
/// project after the start, in the evaluating session (see
/// `filed_by_session_after`), if any.
pub(super) fn filing_seq_after(store: &EventStore, id: &str, start: &EvaluationStart) -> Option<i64> {
    let events = store.get_events_by_entity(id).ok()?;
    let mut was_report = false;
    for e in events.iter().filter(|e| writes_the_item(e.kind)) {
        // A body that is no item (a resolve names heads, not fields) changes
        // nothing about what the report is.
        let Ok(item) = parse_body(&e.body) else { continue };
        let is_report = is_evaluation_report_of(&item, &start.frozen.project);
        if is_report && !was_report && e.seq > start.seq && e.session_id == start.frozen.session {
            return Some(e.seq);
        }
        was_report = is_report;
    }
    None
}

/// THE SESSION'S OWN EVALUATION AT A POINT IN THE LOG: the
/// evaluation `session` had open at log seq `seq` - its start record comes
/// before `seq`, it was not closed as void before `seq`, the session had not
/// filed its report for it before `seq`, and (when `at_unix`, the time of
/// the event at `seq`, is known) the start was not older than
/// `EVALUATION_OPEN_HOURS` then. Read from the log alone. A refusal the
/// evaluating session met inside this window is a call it made while judging
/// the very rules that refused it: it never proves a tooth.
pub fn evaluation_open_in_session_at(store: &EventStore, session: &str, seq: i64, at_unix: Option<i64>) -> Option<EvaluationStart> {
    let index = session_evaluation_index(store, session)?;
    let events = &index.events;
    let starts: Vec<EvaluationStart> = index.starts.iter().filter(|s| s.seq < seq).cloned().collect();
    starts.into_iter().rev().find(|start| {
        if at_unix.is_some_and(|at| at - start.frozen.started_unix > EVALUATION_OPEN_HOURS * 3600) {
            return false;
        }
        let voided_before = events.iter().any(|e| {
            e.entity_id == start.id
                && e.kind == EventKind::FactRevised
                && e.actor == EVAL_MACHINE_ACTOR
                && e.seq < seq
                && frozen_of(&e.body).is_some_and(|f| f.is_void() || f.is_superseded())
        });
        if voided_before {
            return false;
        }
        let mut reports: Vec<&str> = index
            .reports
            .iter()
            .filter(|(report_seq, _, project)| *report_seq > start.seq && *report_seq < seq && *project == start.frozen.project)
            .map(|(_, id, _)| id.as_str())
            .collect();
        reports.sort_unstable();
        reports.dedup();
        !reports.into_iter().any(|id| filing_seq_after(store, id, start).is_some_and(|filed| filed < seq))
    })
}

/// What `evaluation_open_in_session_at` reads of one session, worked out ONCE: the session's
/// create and revise events, its evaluation start records and which of those events file an
/// evaluation report. Asked once for every earlier refusal of every rule at the start of a weekly
/// check, the work cost about 50 ms each time (every body parsed again).
pub(super) struct SessionEvaluationIndex {
    events: Vec<Event>,
    starts: Vec<EvaluationStart>,
    /// (seq, entity id, project) of each event that files an evaluation report.
    reports: Vec<(i64, String, String)>,
}

/// The store (by address) and the log position an index was built for.
pub(super) type IndexKey = (usize, i64);

/// How many sessions' indexes one thread keeps at a time: refusals of one rule come from
/// several sessions in the order they happened, and each session must be scanned once, not once
/// per switch from one session to another.
pub(super) const SESSION_INDEXES_KEPT: usize = 16;

pub(super) type KeptIndexes = Option<(IndexKey, HashMap<String, std::rc::Rc<SessionEvaluationIndex>>)>;

thread_local! {
    /// The session indexes built on this thread, valid while the log is unchanged.
    static SESSION_EVALUATION_INDEX: std::cell::RefCell<KeptIndexes> = const { std::cell::RefCell::new(None) };
}

/// How many times a session's index was built (not found kept) in this process. For the test
/// that proves the scan of one session's writes runs once, however many refusals are asked.
#[doc(hidden)]
pub static SESSION_EVALUATION_INDEX_BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(super) fn session_evaluation_index(store: &EventStore, session: &str) -> Option<std::rc::Rc<SessionEvaluationIndex>> {
    let key: IndexKey = (store as *const EventStore as usize, store.cache_fingerprint().ok()?);
    let kept = SESSION_EVALUATION_INDEX.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == key).and_then(|(_, by_session)| by_session.get(session).cloned()));
    if let Some(hit) = kept {
        return Some(hit);
    }
    SESSION_EVALUATION_INDEX_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let events = store.events_of_kinds_in_session(&[EventKind::FactCreated, EventKind::FactRevised], session).ok()?;
    let starts: Vec<EvaluationStart> = starts_in(&events).into_iter().filter(|s| s.frozen.session == session).collect();
    let reports = events
        .iter()
        .filter_map(|e| {
            let item = parse_body(&e.body).ok()?;
            let is_report = item.kind == Kind::Report && item.tags.iter().any(|t| t == EVALUATION_REPORT_TAG);
            is_report.then(|| (e.seq, e.entity_id.clone(), item.project.clone().unwrap_or_default()))
        })
        .collect();
    let index = std::rc::Rc::new(SessionEvaluationIndex { events, starts, reports });
    SESSION_EVALUATION_INDEX.with(|c| {
        let mut kept = c.borrow_mut();
        match kept.as_mut() {
            Some((k, by_session)) if *k == key => {
                if by_session.len() >= SESSION_INDEXES_KEPT {
                    by_session.clear();
                }
                by_session.insert(session.to_string(), index.clone());
            }
            _ => *kept = Some((key, HashMap::from([(session.to_string(), index.clone())]))),
        }
    });
    Some(index)
}

pub(super) fn is_evaluation_report_of(item: &Item, project: &str) -> bool {
    item.kind == Kind::Report
        && item.project.as_deref() == Some(project)
        && item.tags.iter().any(|t| t == EVALUATION_REPORT_TAG)
}

/// Whether `start` is still the evaluation running at `now_unix`: not void,
/// younger than `EVALUATION_OPEN_HOURS`, and its own report not filed yet.
pub fn evaluation_still_open(store: &EventStore, start: &EvaluationStart, now_unix: i64) -> bool {
    !start.frozen.is_void()
        && !start.frozen.is_superseded()
        && now_unix - start.frozen.started_unix <= EVALUATION_OPEN_HOURS * 3600
        && !own_report_filed(store, start)
}

pub(super) fn now_unix_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The open evaluation `session` runs for `project`, read from the log: its
/// newest start record for that project, when that one is still open
/// (`evaluation_still_open`). `None` when there is none.
pub fn open_evaluation_start(store: &EventStore, session: &str, project: &str) -> Option<EvaluationStart> {
    open_evaluation_start_at(store, session, project, now_unix_secs())
}

/// `open_evaluation_start`, at a given time.
pub fn open_evaluation_start_at(store: &EventStore, session: &str, project: &str, now_unix: i64) -> Option<EvaluationStart> {
    evaluation_starts_of_session(store, session)
        .into_iter()
        .filter(|s| s.frozen.project == project)
        .max_by_key(|s| s.seq)
        .filter(|s| evaluation_still_open(store, s, now_unix))
}

/// Every evaluation of `project` still open at `now_unix`, in any session,
/// oldest first - so a session that opens the routine while another
/// session's evaluation runs can be told where it runs.
pub fn open_evaluation_starts_of_project(store: &EventStore, project: &str, now_unix: i64) -> Vec<EvaluationStart> {
    let Ok(events) = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised], 0) else { return Vec::new() };
    let mut newest_per_session: HashMap<String, EvaluationStart> = HashMap::new();
    for start in starts_in(&events).into_iter().filter(|s| s.frozen.project == project) {
        newest_per_session.insert(start.frozen.session.clone(), start);
    }
    let mut open: Vec<EvaluationStart> =
        newest_per_session.into_values().filter(|s| evaluation_still_open(store, s, now_unix)).collect();
    open.sort_by_key(|s| s.seq);
    open
}

/// Whether the recorded verification of the write at `seq` says it was made
/// through an attested THOR call of `session` (its subagents included: their
/// writes verify under the main session, with an agent id beside it).
pub(super) fn attested_for_session(verdicts: &HashMap<i64, WriteVerdict>, seq: i64, session: &str) -> bool {
    verdicts.get(&seq).is_some_and(|v| v.attested && v.session == session)
}
