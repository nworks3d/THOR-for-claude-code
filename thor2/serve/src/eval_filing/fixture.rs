use super::*;

/// `attest::fixture::attested_filing` of `report` by `session` (a
/// UUID-shaped id - only such a session has a transcript), then this
/// module's validation against the transcripts under `root`, recorded.
/// Returns the validator's record of it; panics when the filing is
/// refused or the record is not valid, naming why.
pub fn valid_filing(store: &mut EventStore, root: &Path, session: &str, report: &Item, tool_use_id: &str) -> EvaluationValidation {
    let report = &skipping_the_list(store, session, report);
    attest::fixture::attested_filing(store, root, session, report, tool_use_id)
        .unwrap_or_else(|e| panic!("the fixture filing of '{}' was refused: {e}", report.id));
    validated(store, root, session, report)
}

/// `valid_filing`, filed at unix time `at` as far as the transcript
/// tells - the time the report's coverage is measured from.
pub fn valid_filing_at(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
    at: i64,
) -> EvaluationValidation {
    let report = &skipping_the_list(store, session, report);
    let stamp = crate::time::iso8601_from_unix(at);
    attest::fixture::attested_filing_unverified_at(store, root, session, report, tool_use_id, &stamp)
        .unwrap_or_else(|e| panic!("the fixture filing of '{}' was refused: {e}", report.id));
    attest::record_write_verifications_in(store, session, Some(root));
    validated(store, root, session, report)
}

/// `report` plus a not-judgeable tag for every item the verdict list of an
/// evaluation starting now would hold it to: a fixture that only needs a
/// report that COUNTS gives no verdicts.
fn skipping_the_list(store: &EventStore, session: &str, report: &Item) -> Item {
    let mut report = report.clone();
    if let Some(project) = report.project.clone() {
        let frozen = model::store::frozen_now(store, session, &project, "skill", crate::time::now_unix());
        for id in frozen.map(|f| f.judgement).unwrap_or_default() {
            report.tags.push(format!("{}{id}:the fixture gives no verdicts", model::store::NOT_JUDGEABLE_TAG_PREFIX));
        }
    }
    report
}

fn validated(store: &mut EventStore, root: &Path, session: &str, report: &Item) -> EvaluationValidation {
    validate_new_reports(store, Some(root), session);
    let record = current_validation(store, &report.id).expect("the Stop validated the filing");
    assert!(record.valid, "the fixture filing of '{}' does not count: {}", report.id, record.why);
    record
}

/// Close THOR's own open point `id` the way the machine pass closes one
/// whose subject settled (`eval-machine`, with a derived reason).
pub fn close_point(store: &mut EventStore, session: &str, id: &str) {
    let machine = SystemActor::new(model::store::EVAL_MACHINE_ACTOR);
    model::store::retract_machine_point(store, machine, session, id, "fixture: its subject settled")
        .expect("the fixture point closes");
}

/// An evaluation report of `project` with `text` as its TLDR.
pub fn report(id: &str, project: &str, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: model::item::Kind::Report,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}
