use super::*;

pub(crate) fn validator() -> SystemActor {
    SystemActor::new(model::store::EVAL_VALIDATOR_ACTOR)
}

/// Record `record`, once per filing (`model::store::record_evaluation_validation`).
pub fn record_validation(store: &mut EventStore, record: &EvaluationValidation) -> Option<Event> {
    model::store::record_evaluation_validation(store, validator(), record).ok().flatten()
}

/// Every live evaluation report on the log, as (id, project).
pub(crate) fn live_evaluation_reports(store: &EventStore) -> anyhow::Result<Vec<(String, Option<String>)>> {
    Ok(crate::live::live_items(store)?
        .into_iter()
        .filter(|li| model::gate::is_evaluation_report(&li.item))
        .map(|li| (li.id, li.item.project))
        .collect())
}

/// THE STOP'S HALF (`record_validation` of every live evaluation report whose
/// current filing has no validator record yet): validated once, against the
/// transcripts under `root`, and recorded. A filing that cannot be decided
/// yet is left for a later Stop. Returns the records written.
///
/// WHOSE STOP. A filing that is a THOR tool call at all (a stamp, a tool call
/// id, a Claude Code session) is validated at a main-session Stop of its OWN
/// session `session`: that Stop has just recorded the verifications of the
/// session's writes, and every line of the filing call is on disk by then.
/// Another session's Stop could run while the call's tool_use line is not
/// written yet (Claude Code writes it late at times) and record a false
/// "not in the transcript" for good. A filing that is no THOR call at all is
/// decided by any main-session Stop: nothing on disk can change that answer.
pub fn validate_new_reports(store: &mut EventStore, root: Option<&Path>, session: &str) -> Vec<EvaluationValidation> {
    let mut written = Vec::new();
    // A log that cannot be read validates nothing now; the next Stop tries again.
    let Ok(reports) = live_evaluation_reports(store) else { return written };
    for (id, _) in reports {
        let Some((event, _)) = filing_event(store, &id) else { continue };
        if model::store::evaluation_validation_of(store, &id, event.seq).is_some() {
            continue;
        }
        if event.session_id != session && attest::claim_of(&event).is_ok() {
            continue;
        }
        let Some(record) = check(store, &id, root).record else { continue };
        if record_validation(store, &record).is_some() {
            // A report that counts moves the cursor of what the owner said.
            if record.valid {
                crate::said::advance_for_valid(store, &record);
            }
            written.push(record);
        }
    }
    written
}

/// The validator's record of `report`'s CURRENT filing, when there is one.
pub fn current_validation(store: &EventStore, report: &str) -> Option<EvaluationValidation> {
    let (event, _) = filing_event(store, report)?;
    model::store::evaluation_validation_of(store, report, event.seq)
}

/// THE ONE READER OF "THIS PROJECT'S EVALUATION" (replaces the sidecar's own
/// sighting of a new report id): the newest VALID validator record of
/// `project` whose report is still live, is still an evaluation report of
/// that project, still files at the same event, and whose machine block
/// still has the digest the validator recorded - so a later typo fix below
/// the block keeps it, and anything that changes the block drops it.
pub fn newest_valid_evaluation(store: &EventStore, project: Option<&str>) -> Option<EvaluationValidation> {
    model::store::newest_valid_evaluation(store, project)
}

/// Every live evaluation report of `project` with its current filing's
/// validator record (`None`: not validated yet), newest filing first.
pub fn reports_of_project(store: &EventStore, project: &str) -> Vec<(String, i64, Option<EvaluationValidation>)> {
    // A log that cannot be read lists no report; every reader that decides something reads the
    // log itself and says why it cannot.
    let Ok(reports) = live_evaluation_reports(store) else { return Vec::new() };
    let mut out: Vec<(String, i64, Option<EvaluationValidation>)> = reports
        .into_iter()
        .filter(|(_, p)| p.as_deref() == Some(project))
        .filter_map(|(id, _)| {
            let (event, _) = filing_event(store, &id)?;
            let validation = model::store::evaluation_validation_of(store, &id, event.seq);
            Some((id, event.seq, validation))
        })
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// A report of `project` that is FILED but not yet judged by the validator, from an evaluation
/// that started within `EVALUATION_OPEN_HOURS` and newer than the newest report that counts: its
/// id. The validator runs at a Stop of the filing session (and is skipped when that Stop's upkeep
/// time is spent), so for a while after a filing the log still shows the older evaluation as the
/// newest one that counts. Asking for a new evaluation in that gap opened a second one minutes
/// after the first and froze the same window of the owner's messages again. Bounded by the
/// evaluation's own age, so a filing that is never validated quiets the ask for 16 hours at most.
pub fn report_awaiting_validation(store: &EventStore, project: &str, now_unix: i64) -> Option<String> {
    let valid_seq = newest_valid_evaluation(store, Some(project)).map_or(0, |v| v.report_seq);
    reports_of_project(store, project)
        .into_iter()
        .filter(|(_, seq, validation)| *seq > valid_seq && validation.is_none())
        .find(|(id, seq, _)| {
            let Some((event, _)) = filing_event(store, id) else { return false };
            model::store::evaluation_starts_of_session(store, &event.session_id)
                .into_iter()
                .filter(|s| s.frozen.project == project && s.seq < *seq)
                .max_by_key(|s| s.seq)
                .is_some_and(|s| now_unix - s.frozen.started_unix <= model::store::EVALUATION_OPEN_HOURS * 3600)
        })
        .map(|(id, _, _)| id)
}

/// The newest report of `project` that is on file but does NOT count, when
/// it is newer than the newest one that does - what the evaluation ask names
/// first: (id, why).
pub fn newest_invalid_report(store: &EventStore, project: Option<&str>) -> Option<(String, String)> {
    let project = project?;
    let valid_seq = newest_valid_evaluation(store, Some(project)).map_or(0, |v| v.report_seq);
    reports_of_project(store, project)
        .into_iter()
        .filter(|(_, seq, _)| *seq > valid_seq)
        .find_map(|(id, _, v)| v.filter(|v| !v.valid).map(|v| (id, why_in_words(store, &v))))
}

/// What the evaluation ask says about the project's reports
/// C2): the id of the newest report that COUNTS (`None` when none does), and
/// every report on file after it that does not, newest first, each with the
/// validator's reason. `newest_invalid_report` names only the newest dead one,
/// so an agent took an older dead report for a counted one.
pub fn reports_not_counted(store: &EventStore, project: &str) -> (Option<String>, Vec<(String, String)>) {
    let valid = newest_valid_evaluation(store, Some(project));
    let valid_seq = valid.as_ref().map_or(0, |v| v.report_seq);
    let dead = reports_of_project(store, project)
        .into_iter()
        .filter(|(_, seq, _)| *seq > valid_seq)
        .filter_map(|(id, _, v)| v.filter(|v| !v.valid).map(|v| (id, why_in_words(store, &v))))
        .collect();
    (valid.map(|v| v.report), dead)
}
