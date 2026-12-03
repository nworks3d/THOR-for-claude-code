#![cfg(test)]

use super::*;
use model::item::{Binding, Item, Kind};

fn declare(store: &mut EventStore, id: &str, project: Option<&str>) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("something worth knowing about {id}"),
        bindings: vec![Binding::Moment(intent::Action::Commit)],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
}

/// Served under `ASSISTANT_DELIVERY_ACTOR`, same reason as
/// `judgement_debt_counting_tests`'s own `serve_n`: `owe` below claims to
/// build a real judgement-debt backlog, and only an assistant-attributed
/// firing counts as one any more.
fn serve_n(store: &mut EventStore, id: &str, times: usize) {
    for i in 0..times {
        crate::deliver::record_delivery(store, &crate::deliver::nth_session("s", i), "s", ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
    }
}

/// A live evaluation-report Report, correctly tagged and scoped: the write
/// gate (`model::gate`) refuses a Report with no project at all except one
/// exempt id, so every fixture Report here needs a real project.
fn declare_report(store: &mut EventStore, id: &str, project: &str, tags: &[&str]) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: format!("fixture evaluation report {id}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    if model::gate::is_evaluation_report(&item) {
        // An evaluation report is filed only through a THOR tool call and
        // counts only once the Stop validated it: the shared fixture files it
        // for a quiet evaluation of the project, the way Claude Code files one,
        // and validates it.
        let transcripts = tempfile::tempdir().unwrap();
        let session = crate::attest::fixture::SESSION;
        crate::eval_filing::fixture::valid_filing(store, transcripts.path(), session, &item, &format!("toolu_{id}"));
    } else {
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }
}

fn owe(store: &mut EventStore, n: usize, project: Option<&str>) {
    for i in 0..n {
        let id = format!("owed-{}-{i}", project.unwrap_or("global"));
        declare(store, &id, project);
        serve_n(store, &id, JUDGEMENT_DEBT_AFTER);
    }
}

// ----------------------------------------------------------- round trip

#[test]
fn a_missing_sidecar_reads_as_the_all_default_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    assert_eq!(project_eval_state(&db, Some("thor")), ProjectEvalState::default());
}

#[test]
fn ten_hooks_updating_the_sidecar_at_once_lose_no_update_and_leave_valid_json() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(10));
    let handles: Vec<_> = (0..10)
        .map(|n| {
            let (db, barrier) = (db.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                record_eval_debt_asked(&db, Some("thor"), 1_800_000_000 + n);
                record_main_stop(&db, Some("thor"), &format!("session-{n}"), 1_800_000_000 + n);
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let text = std::fs::read_to_string(eval_debt_state_path(&db)).unwrap();
    let all: EvalDebtState = serde_json::from_str(&text).expect("the sidecar is whole JSON");
    let entry = &all["thor"];
    assert_eq!(entry.asked_count, 10, "every ask is counted");
    assert_eq!(entry.sessions.len(), 10, "every session is there");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(!leftovers.iter().any(|n| n.ends_with(".tmp") || n.ends_with(".lock")), "{leftovers:?}");
}

/// A sidecar that does not parse will never parse again, so keeping it froze the work clock
/// for good (the weekly check then never came). It is set aside for a look and the clock
/// starts again from nothing.
#[test]
fn a_sidecar_that_cannot_be_parsed_is_set_aside_and_the_clock_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    std::fs::write(eval_debt_state_path(&db), "{ this is not json").unwrap();
    record_eval_debt_asked(&db, Some("thor"), 1_800_000_000);
    record_main_stop(&db, Some("thor"), "s1", 1_800_000_000);
    let aside = eval_debt_state_path(&db).with_file_name("eval-debt-state.json.corrupt");
    assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ this is not json", "the broken file is kept beside it");
    let all: EvalDebtState = serde_json::from_str(&std::fs::read_to_string(eval_debt_state_path(&db)).unwrap()).unwrap();
    assert!(all["thor"].sessions.contains_key("s1"), "and the updates are written again");
}

#[test]
fn a_corrupt_sidecar_reads_as_the_all_default_state_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    std::fs::write(eval_debt_state_path(&db), "{ this is not json").unwrap();
    assert_eq!(project_eval_state(&db, Some("thor")), ProjectEvalState::default());
}

#[test]
fn a_written_state_reads_back_identical() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    let written = update_eval_debt_state(&store, &db, None, 1_800_000_000);
    let read_back = project_eval_state(&db, None);
    assert_eq!(written, read_back);
    assert_eq!(read_back.tracking_since, Some(1_800_000_000));
}

/// UNLIKE THE OLD CEILING-GATED WRITE: `tracking_since` is set the very
/// first time this function ever runs for a project, regardless of how
/// large - or how small, even zero - its backlog is, so the sidecar is
/// written on this very first call rather than held back until some
/// later crossing.
#[test]
fn the_first_call_for_a_project_always_writes_the_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    update_eval_debt_state(&store, &db, None, 1_000);
    assert!(eval_debt_state_path(&db).exists(), "tracking_since is set on the very first call, so the sidecar must exist");
}

#[test]
fn a_second_call_with_nothing_new_never_rewrites_the_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    update_eval_debt_state(&store, &db, None, 1_000);
    let path = eval_debt_state_path(&db);
    let written_once = std::fs::read_to_string(&path).unwrap();
    update_eval_debt_state(&store, &db, None, 2_000);
    let written_twice = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        written_once, written_twice,
        "nothing changed (tracking_since stays, no new report), so the file must stay byte-identical"
    );
}

#[test]
fn two_projects_keep_separate_entries_in_one_sidecar_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    update_eval_debt_state(&store, &db, Some("thor"), 1_000);
    update_eval_debt_state(&store, &db, Some("acme"), 2_000);
    assert_eq!(project_eval_state(&db, Some("thor")).tracking_since, Some(1_000));
    assert_eq!(
        project_eval_state(&db, Some("acme")).tracking_since,
        Some(2_000),
        "each project's own tracking clock starts at its own first Stop, independent of the other"
    );
}

// ------------------------------------------------------- tracking_since

#[test]
fn tracking_since_is_set_on_the_first_stop_and_never_moves_after() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    let first = update_eval_debt_state(&store, &db, None, 1_000);
    assert_eq!(first.tracking_since, Some(1_000));
    let second = update_eval_debt_state(&store, &db, None, 50_000);
    assert_eq!(second.tracking_since, Some(1_000), "the clock must not restart on a later Stop in the same project");
}

/// A low debt never clears the clock: falling back under a ceiling does not
/// clear `tracking_since`. `owe` below builds a real backlog, and a verdict
/// then drops the count back to zero; `tracking_since` must not move either
/// time.
#[test]
fn a_low_or_falling_debt_never_clears_tracking_since() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let first = update_eval_debt_state(&store, &db, None, 1_000);
    assert_eq!(first.tracking_since, Some(1_000), "fixture sanity: tracking started");
    owe(&mut store, 20, None);
    let with_backlog = update_eval_debt_state(&store, &db, None, 2_000);
    assert_eq!(with_backlog.tracking_since, Some(1_000), "a real backlog appearing must not move the clock either");
    crate::mark::record_useful(&mut store, "s", "s", "t", "2026-09-08T00:00:00Z", "owed-global-0", None).unwrap();
    let dropped = update_eval_debt_state(&store, &db, None, 3_000);
    assert_eq!(dropped.tracking_since, Some(1_000), "a verdict that drops the backlog back down must not clear the clock");
}

/// An old sidecar carries over as the clock. A sidecar that carries the field
/// under its old name still supplies the same instant as `tracking_since`: the
/// `serde(alias)` on that field keeps a clock already started running under
/// the new name instead of silently resetting it to `None` on the first read.
///
/// The same sidecar, with neither `asked_count` nor
/// `first_asked_since_report` in it, still parses and reads them as their
/// all-default "nothing asked yet" values rather than as a parse failure.
#[test]
fn an_old_sidecar_field_name_carries_over_as_tracking_since() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let text = r#"{"thor":{"over_ceiling_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null}}"#;
    std::fs::write(eval_debt_state_path(&db), text).unwrap();
    let state = project_eval_state(&db, Some("thor"));
    assert_eq!(state.tracking_since, Some(1234), "the old field name must still populate tracking_since");
    assert_eq!(state.asked_count, 0, "a sidecar written before asked_count existed must default it to zero");
    assert_eq!(
        state.first_asked_since_report, None,
        "a sidecar written before first_asked_since_report existed must default it to None"
    );
}

// --------------------------------------------------- evaluation reports

/// When the valid report's filing call's result was written, read from
/// the validator's record.
fn filed_at_of(store: &EventStore, id: &str) -> i64 {
    let record = crate::eval_filing::current_validation(store, id).expect("validated");
    record.filed_at.as_deref().and_then(crate::eval_filing::unix_of_timestamp).expect("a filing time")
}

/// A VALID evaluation report sets `last_evaluation_seen` to the
/// time its filing call's result was written (from the validator's
/// record, never the Stop's own clock) and names its id.
#[test]
fn a_valid_evaluation_report_sets_last_evaluation_seen_from_its_filing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
    let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    assert_eq!(state.last_evaluation_seen, Some(filed_at_of(&store, "eval-thor-2026-09-01")));
    assert_eq!(state.last_evaluation_report_id.as_deref(), Some("eval-thor-2026-09-01"));
    assert!(state.known_report_ids.contains("eval-thor-2026-09-01"));
}

#[test]
fn the_same_report_seen_again_never_restamps_last_evaluation_seen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
    let first = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    let again = update_eval_debt_state(&store, &db, Some("thor"), 9_000);
    assert_eq!(again.last_evaluation_seen, first.last_evaluation_seen, "the same report never restamps the clock");
}

/// A report that is only ON FILE - written past the tool server's gate, the
/// way an older binary leaves one - sets nothing; and a hand-edited sidecar is
/// put back to what the log says at the next Stop.
#[test]
fn only_a_valid_report_sets_the_facts_and_an_edited_sidecar_is_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let old = Item {
        id: "eval-thor-2026-09-01".to_string(),
        kind: Kind::Report,
        text: "TLDR: filed by an older binary.".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("thor".to_string()),
        tags: vec!["evaluation-report".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&old).unwrap();
    store.append_event("mcp", "mcp", "mcp", thor_core::event_store::EventKind::FactCreated, &old.id, None, &body).unwrap();
    crate::eval_filing::validate_new_reports(&mut store, Some(dir.path()), crate::attest::fixture::SESSION);
    let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id.as_deref()), (None, None));
    assert!(state.known_report_ids.contains("eval-thor-2026-09-01"), "on file, recorded as such, silencing nothing");

    let mut all = read_eval_debt_state(&db);
    let entry = all.get_mut("thor").unwrap();
    entry.last_evaluation_seen = Some(9_999);
    entry.last_evaluation_report_id = Some("eval-thor-2026-09-01".to_string());
    std::fs::write(eval_debt_state_path(&db), serde_json::to_string(&all).unwrap()).unwrap();
    assert_eq!(project_eval_state(&db, Some("thor")).last_evaluation_seen, Some(9_999), "fixture sanity: edited");
    let state = update_eval_debt_state(&store, &db, Some("thor"), 10_000);
    assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id.as_deref()), (None, None), "put back from the log");
    assert_eq!(project_eval_state(&db, Some("thor")).last_evaluation_seen, None, "and written back");
}

/// The set of known report ids followed every report a project ever filed and never shrank.
/// It now holds only the reports on file.
#[test]
fn a_retracted_report_leaves_the_known_report_ids() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
    declare_report(&mut store, "eval-thor-2026-09-02", "thor", &["evaluation-report"]);
    let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    assert_eq!(state.known_report_ids.len(), 2);
    let head = store
        .get_events_by_entity("eval-thor-2026-09-01")
        .unwrap()
        .iter()
        .rev()
        .find(|e| e.kind == thor_core::event_store::EventKind::FactCreated)
        .unwrap()
        .this_hash
        .clone();
    store
        .append_mutate_checked("s", "l", "t", thor_core::event_store::EventKind::FactRetracted, "eval-thor-2026-09-01", Some(&head), "[retracted: gone]")
        .unwrap();
    let state = update_eval_debt_state(&store, &db, Some("thor"), 6_000);
    assert_eq!(state.known_report_ids.iter().map(String::as_str).collect::<Vec<_>>(), ["eval-thor-2026-09-02"]);
    assert_eq!(read_eval_debt_state(&db).get("thor").unwrap().known_report_ids.len(), 1, "and the sidecar says so");
}

#[test]
fn a_report_missing_the_tag_is_never_counted() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["some-other-tag"]);
    let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    assert_eq!(state.last_evaluation_seen, None);
}

#[test]
fn a_report_filed_for_a_different_project_never_silences_this_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-acme-2026-09-01", "acme", &["evaluation-report"]);
    let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
    assert_eq!(state.last_evaluation_seen, None, "acme's own report must not silence thor's debt");
}

// ------------------------------------------------------- the ask counter
//
// `record_eval_debt_asked` (called only when the Stop hook actually
// fires, never on every Stop the way `update_eval_debt_state` above is)
// and its own reset: the ask counter increments per blocked turn and resets
// when a report is seen.

#[test]
fn record_eval_debt_asked_increments_the_count_every_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_eval_debt_asked(&db, Some("thor"), 1_000);
    assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 1);
    record_eval_debt_asked(&db, Some("thor"), 2_000);
    assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 2);
    record_eval_debt_asked(&db, Some("thor"), 3_000);
    assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 3, "every call is a real, new ask");
}

#[test]
fn record_eval_debt_asked_stamps_first_asked_since_report_only_on_the_first_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_eval_debt_asked(&db, Some("thor"), 1_000);
    assert_eq!(project_eval_state(&db, Some("thor")).first_asked_since_report, Some(1_000));
    record_eval_debt_asked(&db, Some("thor"), 9_000);
    assert_eq!(
        project_eval_state(&db, Some("thor")).first_asked_since_report,
        Some(1_000),
        "a later ask must never move the first-asked clock"
    );
}

#[test]
fn two_projects_keep_separate_ask_counts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_eval_debt_asked(&db, Some("thor"), 1_000);
    record_eval_debt_asked(&db, Some("thor"), 2_000);
    record_eval_debt_asked(&db, Some("acme"), 5_000);
    assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 2);
    assert_eq!(project_eval_state(&db, Some("acme")).asked_count, 1, "a different project's own count is independent");
}

/// THE RESET: a new evaluation report silences not only `last_
/// evaluation_seen` (already proven above) but also this project's own
/// ask counter and first-asked clock, in the exact same Stop that first
/// sees it - the moment a report answers every unanswered ask since the
/// last one.
#[test]
fn a_new_live_evaluation_report_resets_the_ask_counter_and_first_asked_clock() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_eval_debt_asked(&db, Some("thor"), 1_000);
    record_eval_debt_asked(&db, Some("thor"), 2_000);
    record_eval_debt_asked(&db, Some("thor"), 3_000);
    let before = project_eval_state(&db, Some("thor"));
    assert_eq!(before.asked_count, 3, "fixture sanity: three unanswered asks so far");
    assert_eq!(before.first_asked_since_report, Some(1_000), "fixture sanity");

    let mut store = EventStore::new(&db).unwrap();
    declare_report(&mut store, "eval-thor-2026-09-16", "thor", &["evaluation-report"]);
    let after = update_eval_debt_state(&store, &db, Some("thor"), 9_000);
    assert_eq!(after.asked_count, 0, "a newly seen report must reset the ask counter to zero");
    assert_eq!(after.first_asked_since_report, None, "and clear the first-asked clock, nothing is unanswered any more");
}

/// A second Stop that sees NOTHING new (no new report) must leave an
/// already-nonzero ask counter exactly as it was - `update_eval_debt_
/// state` only ever resets it as a SIDE EFFECT of a new report, never on
/// its own as a general "nothing changed" cleanup.
#[test]
fn a_stop_with_no_new_report_never_resets_an_existing_ask_count() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    record_eval_debt_asked(&db, Some("thor"), 1_000);
    record_eval_debt_asked(&db, Some("thor"), 2_000);
    update_eval_debt_state(&store, &db, Some("thor"), 3_000);
    let state = project_eval_state(&db, Some("thor"));
    assert_eq!(state.asked_count, 2, "no new report was seen, so the count must stay exactly as it was");
    assert_eq!(state.first_asked_since_report, Some(1_000));
}

/// A sidecar written before the two untested-edit counters were removed still carries them. They
/// are ignored, every other value is kept, and the file is not set aside as damaged.
#[test]
fn a_sidecar_with_the_removed_work_counters_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let path = eval_debt_state_path(&db);
    let old = r#"{"demo": {"tracking_since": 1700000000,
        "sessions": {"s-1": {"anchor_unix": 1700000100, "accrued_secs": 600, "last_event_unix": 1700000700,
                             "edits_since_test": 4, "compacted_since_anchor": true, "stops": 2}},
        "work": {"anchor_unix": 1700000100, "accrued_secs": 900, "last_event_unix": 1700000900,
                 "edits_since_test": 1, "compacted_since_anchor": false, "stops": 3}}}"#;
    std::fs::write(&path, old).unwrap();

    let (_lock, state) = lock_and_read_eval_debt_state(&db);
    let state = state.expect("readable");
    assert!(!path.with_file_name("eval-debt-state.json.corrupt").exists(), "a valid old file is not damage");
    let demo = &state["demo"];
    assert_eq!(demo.tracking_since, Some(1_700_000_000));
    assert_eq!(demo.sessions["s-1"].accrued_secs, 600);
    assert_eq!(demo.sessions["s-1"].stops, 2);
    assert_eq!(demo.work.accrued_secs, 900);
    assert_eq!(demo.work.stops, 3);
}
