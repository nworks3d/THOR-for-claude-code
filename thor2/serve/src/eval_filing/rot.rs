use super::*;

/// WHAT THE LAST COUNTING EVALUATION LEFT OPEN, in words, or `None` when every
/// item of its frozen lists has its answer. It asks the very functions that hold
/// a report until each item is done (`evaluation_judgement_owed` with the
/// report's own `not-judgeable` skips, `evaluation_reread_owed`,
/// `evaluation_frozen_batch_owed`, `evaluation_frozen_disputes_owed`), so there
/// is one definition of "done". THOR's own open points (the owner's queue) are
/// not counted: no evaluation can settle them.
pub(crate) fn left_open(store: &EventStore, start: &model::store::EvaluationStart, report: &str) -> Option<String> {
    let tags = model::store::show(store, report).map(|r| r.tags).unwrap_or_default();
    left_open_in(store, start, &tags).unwrap_or_else(|error| Some(format!("what it left open could not be checked: the log cannot be read ({error})")))
}

fn left_open_in(store: &EventStore, start: &model::store::EvaluationStart, tags: &[String]) -> anyhow::Result<Option<String>> {
    let judgement = model::store::evaluation_judgement_owed(store, start, tags)?.owed;
    if let Some(id) = judgement.first() {
        return Ok(Some(format!("{} item(s) without a verdict, for example '{id}'", judgement.len())));
    }
    let reread = model::store::evaluation_reread_owed(store, start)?.owed;
    if let Some(id) = reread.first() {
        return Ok(Some(format!("{} pinned note(s) not re-read, for example '{id}'", reread.len())));
    }
    let teeth = model::store::evaluation_frozen_batch_owed(store, start)?;
    if let Some((id, why)) = teeth.first() {
        return Ok(Some(format!("{} rule(s) still undecided, for example '{id}' ({why})", teeth.len())));
    }
    let disputes = model::store::evaluation_frozen_disputes_owed(store, start)?;
    Ok(disputes.first().map(|(id, _)| format!("{} dispute(s) not verified, for example '{id}'", disputes.len())))
}

/// WHETHER `project` SHOWS ROT, for the weekly cadence, from the log
/// only: why it does, or `None` for a clean project. Rot is any of: no valid
/// evaluation at all; the newest valid evaluation left something of its frozen
/// lists open (a verdict, a re-read, a teeth batch or A4 rule, a dispute);
/// since that evaluation, a report that does not count, a write to an item
/// of the project outside an attested THOR call, a live rule of the project
/// that `settlement` calls owed, an open THOR bug candidate, or a rule of the
/// project the false-block sweep flags. The backlog of verdicts that no
/// evaluation listed is NOT rot (see below).
pub fn project_rot(store: &EventStore, project: &str) -> Option<String> {
    let Some(valid) = newest_valid_evaluation(store, Some(project)) else {
        return Some("no evaluation of it counts".to_string());
    };
    let start = model::store::evaluation_starts_of_session(store, &valid.session)
        .into_iter()
        .find(|s| s.frozen.project == project && Some(s.frozen.started_seq) == valid.started_seq);
    if let Some(open) = start.as_ref().and_then(|s| left_open(store, s, &valid.report)) {
        return Some(format!("its last evaluation ('{}') left {open}", valid.report));
    }
    if let Some((id, _)) = newest_invalid_report(store, Some(project)) {
        return Some(format!("the report '{id}' does not count"));
    }
    let Ok(ids) = crate::usefulness::items_of_project(store, project) else {
        return Some("the memory could not be read".to_string());
    };
    let writes = store.events_of_kinds(model::store::ATTESTED_WRITE_KINDS, valid.report_seq).unwrap_or_default();
    for event in writes.iter().filter(|e| ids.contains(&e.entity_id)) {
        let events = store.get_events_by_entity(&event.entity_id).unwrap_or_default();
        let verdicts = model::store::recorded_write_verdicts(&events);
        if let WriteDoor::Outside(why) = model::store::write_door(event, &verdicts, &event.session_id) {
            return Some(format!("'{}' was written at log seq {} outside an attested THOR call ({why})", event.entity_id, event.seq));
        }
    }
    let Ok(live) = crate::live::live_items(store) else { return Some("the memory could not be read".to_string()) };
    let rot = live
        .into_iter()
        .filter(|li| li.item.project.as_deref() == Some(project) && li.item.kind.can_fire())
        .find(|li| model::store::settlement(store, &li.id, None).is_owed());
    if let Some(li) = rot {
        return Some(format!("the rule '{}' has no verdict (rot)", li.id));
    }
    // THE BACKLOG OF VERDICTS IS NO ROT. An item that owes a verdict and is shown again does
    // not keep the project on the daily rhythm: an evaluation lists at most fifteen and notes
    // are shown every day, so that backlog never empties and the daily check would never go
    // back to weekly. What the last evaluation LISTED and left without a verdict is rot above
    // (`left_open`); the rest waits for the weekly check.
    //
    // THE SIGNALS THOR KEEPS BESIDE THE STORE: a THOR bug candidate waiting, or a rule of this
    // project the last false-block sweep found refusing real calls that ran fine. Both read from
    // their sidecars, never by running anything.
    let db = store.path()?;
    if let Some(line) = crate::thor_bugs::open_line(&db) {
        return Some(format!("a THOR bug candidate is open ({line})"));
    }
    crate::sweep::flagged_rule_ids(&db, store).into_iter().find(|id| ids.contains(id)).map(|id| format!("the false-block sweep flags the rule '{id}'"))
}

/// Whether the newest validator record on the log says the transcript was in
/// a shape THOR cannot read - doctor's cold read of D14.
pub fn drift_recorded(store: &EventStore) -> bool {
    model::store::evaluation_validations(store).last().is_some_and(|(_, v)| v.drift)
}

/// The one-way flag: at least this many verdicts on an evaluation's
/// list, every one the same way. A whole judgement list: an
/// evaluation lists as few as `EVALUATION_JUDGEMENT_LIST_MIN` items, so the old
/// floor of ten could not be reached by a small list and the flag would have
/// died silently.
pub const ONE_WAY_AT: usize = model::store::EVALUATION_JUDGEMENT_LIST_MIN;

/// "eval-<id>: <u> useful, <n> noise, <s> skipped (<p>% useful)" for one
/// valid evaluation - `p` rounded, and "no verdict" when none was given.
pub fn share_line(v: &EvaluationValidation) -> String {
    let given = v.verdicts.useful + v.verdicts.noise;
    let share = match given {
        0 => "no verdict".to_string(),
        _ => format!("{}% useful", (v.verdicts.useful * 100 + given / 2) / given),
    };
    format!("{}: {} useful, {} noise, {} skipped ({share})", v.report, v.verdicts.useful, v.verdicts.noise, v.verdicts.skipped)
}

/// Whether the verdicts of one valid evaluation all went one way, with at
/// least `ONE_WAY_AT` of them.
pub fn went_one_way(v: &EvaluationValidation) -> bool {
    let given = v.verdicts.useful + v.verdicts.noise;
    given >= ONE_WAY_AT && (v.verdicts.useful == 0 || v.verdicts.noise == 0)
}
