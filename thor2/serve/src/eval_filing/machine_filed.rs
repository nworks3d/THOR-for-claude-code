use super::*;

/// `judge` for a report filed by `eval-machine`: valid only when the log, read
/// as it stood at the filing, shows an evaluation of that session and project
/// with nothing on any list, the machine section is the one THOR derives, the
/// text below it is exactly `MACHINE_FILED_LINE`, and nothing was changed behind
/// the evaluation.
pub(crate) fn judge_machine_filed(store: &EventStore, event: &Event, filed: &Item, record: &mut EvaluationValidation) -> Validation {
    let invalid = |why: &str| Validation::Invalid(format!("not a report THOR may file itself: {why}"));
    if event.kind != EventKind::FactCreated {
        return invalid("it was not created by THOR");
    }
    let Some(block) = model::gate::machine_block(&filed.text) else { return invalid("it carries no machine section") };
    let Some((n, f)) = model::gate::machine_section_range(&filed.text) else { return invalid("its machine section names no log positions") };
    record.started_seq = Some(n);
    record.filed_seq = Some(f);
    if !(n < f && f < event.seq) {
        return invalid("its log positions do not come before its filing");
    }
    if model::gate::agent_section(&filed.text) != format!("{MACHINE_FILED_LINE}\n") {
        return invalid("it carries text of its own below the machine section");
    }
    let project = filed.project.clone().unwrap_or_default();
    let session = event.session_id.clone();
    let Ok(at_filing) = store.truncated_copy(f) else {
        return Validation::Pending("the log could not be read as it stood at the filing".to_string());
    };
    let Some(start) = model::store::evaluation_starts_of_session(&at_filing, &session)
        .into_iter()
        .filter(|s| s.frozen.project == project && s.frozen.started_seq == n)
        .max_by_key(|s| s.seq)
    else {
        return invalid("the log holds no start record for it");
    };
    if !crate::eval_session::nothing_to_do(&start.frozen) {
        return invalid("something was on a list of its evaluation");
    }
    if start.frozen.is_void() || start.frozen.is_superseded() {
        return invalid("its evaluation is closed");
    }
    match model::store::frozen_writes_judged(store, &start, Some(f), None) {
        Ok(written) if written.outside.is_empty() => {}
        Ok(_) => return invalid("an item was changed behind its evaluation"),
        Err(error) => return Validation::Pending(format!("the writes of its window cannot be read yet ({error})")),
    }
    let digest = model::store::machine_block_digest(block);
    record.machine_sha256 = Some(digest.clone());
    let expected = format!("{}\n\n{}\n", model::store::render_machine_section(&at_filing, &start, f), model::gate::AGENT_SECTION_BEGIN);
    if block != expected {
        return invalid("its machine section is not the one THOR derives from the log");
    }
    // The log carries no time per event and THOR's own filing has no transcript call to read one
    // from, so the time of this validation stands for the filing: the report is validated by the
    // Stop that follows it.
    let filed_at = crate::time::iso8601_from_unix(crate::time::now_unix());
    record.filed_at = Some(filed_at.clone());
    record.verdicts = shares(&at_filing, &start, f, &project);
    record.carry = match carry(store, &at_filing, &start, &project, &session, None) {
        Ok(entries) => entries,
        Err(error) => return Validation::Pending(format!("the open points it held cannot be read yet ({error})")),
    };
    Validation::Valid(Valid { session, agent: None, started_seq: n, filed_seq: f, filed_at, machine_sha256: digest })
}

/// How the verdicts of the evaluation `start` split, on the log as it stood at
/// F (`log`): on the list (the machine section's own count), off the list,
/// and outside an attested THOR call.
pub(crate) fn shares(log: &EventStore, start: &EvaluationStart, filed_seq: i64, project: &str) -> VerdictShares {
    let summary = model::store::machine_section_summary(log, start, filed_seq);
    let mut shares = VerdictShares {
        useful: summary.useful,
        noise: summary.noise,
        skipped: summary.skipped,
        ..VerdictShares::default()
    };
    let session = start.frozen.session.as_str();
    let window = log.events_since(start.frozen.started_seq).unwrap_or_default();
    for event in window.iter().filter(|e| matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise)) {
        let events = log.get_events_by_entity(&event.entity_id).unwrap_or_default();
        let verdicts = model::store::recorded_write_verdicts(&events);
        match model::store::write_door(event, &verdicts, session) {
            WriteDoor::Attested { .. } => {
                if !start.frozen.judgement.contains(&event.entity_id) && !start.frozen.reread.contains(&event.entity_id) {
                    shares.off_list += 1;
                }
            }
            WriteDoor::Outside(_) => {
                let ours = event.session_id == session
                    || model::store::show(log, &event.entity_id)
                        .is_ok_and(|item| crate::project::applies_to(item.project.as_deref(), Some(project)));
                if ours {
                    shares.unattested += 1;
                }
            }
            // Another session's verdict: that session's own share,
            // never this evaluation's and never a side door.
            WriteDoor::Machine | WriteDoor::Pending | WriteDoor::OtherSession { .. } | WriteDoor::OtherSessionPending { .. } => {}
        }
    }
    shares
}

/// Every subject THOR's own open point held while this evaluation was filed
/// (B5): a point of the start's machine pass still live at F. `carried` is
/// how many valid evaluations carried it before this one.
pub(crate) fn carry(
    store: &EventStore,
    log: &EventStore,
    start: &EvaluationStart,
    project: &str,
    session: &str,
    agent: Option<&str>,
) -> anyhow::Result<Vec<CarryEntry>> {
    let points = start.frozen.machine.as_ref().map(|m| m.points.clone()).unwrap_or_default();
    let mut entries = Vec::new();
    for p in &points {
        if !model::store::is_machine_point(log, &p.id)? {
            continue;
        }
        entries.push(CarryEntry {
            subject: p.blocker.subject.clone(),
            carried: model::store::carried_by_valid_evaluations(store, project, &p.blocker.subject, i64::MAX),
            session: session.to_string(),
            agent: agent.map(str::to_string),
        });
    }
    Ok(entries)
}
