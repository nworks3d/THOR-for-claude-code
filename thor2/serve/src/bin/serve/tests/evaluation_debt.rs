use super::*;
use model::item::{Binding, Item, Kind};
use usefulness::JUDGEMENT_DEBT_AFTER;

/// The evaluation ask for `work` as the project's clock, or `None` when none is due: the test
/// door to the project half of the Stop's decision (`usefulness::project_due`).
pub(super) fn evaluation_debt(
    store: &EventStore,
    db_path: &Path,
    current_project: Option<&str>,
    work: &usefulness::SessionWorkState,
) -> Option<String> {
    let project = current_project?;
    let state = usefulness::project_eval_state(db_path, Some(project));
    let by_floor = usefulness::project_due(store, &state, project, work, time::now_unix(), usefulness::cadence_in(db_path))?;
    let clock = usefulness::EvalClock { work: work.clone(), own_minutes: work.accrued_secs / 60, by_floor };
    Some(evaluation_ask(store, db_path, project, &clock, Some(project), "test-session"))
}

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

fn declare_report(store: &mut EventStore, id: &str, project: &str) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: "fixture evaluation report".to_string(),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec!["evaluation-report".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    // Filed through THOR's remember tool, the way Claude Code files one
    // And validated the way the next Stop validates it (step
    // 16) - by the shared fixture.
    let transcripts = tempfile::tempdir().unwrap();
    let session = serve::attest::fixture::SESSION;
    serve::eval_filing::fixture::valid_filing(store, transcripts.path(), session, &item, "toolu_fixture_report");
}

/// Field test 14, C2: the ask names every report on file that does not
/// count, each with its reason, and the last one that does - an agent took
/// a dead report for a counted one when only the newest dead one was named.
#[test]
fn the_ask_names_every_dead_report_and_the_last_one_that_counts() {
    let (dir, _db, mut store) = new_store();
    assert_eq!(not_counted_words(&store, "thor"), "", "nothing on file, nothing to say");
    declare_report(&mut store, "eval-thor-2026-10-01", "thor");
    assert_eq!(not_counted_words(&store, "thor"), "", "every report on file counts");
    for id in ["eval-thor-2026-10-02", "eval-thor-2026-10-03"] {
        let dead = serve::eval_filing::fixture::report(id, "thor", "TLDR: written past the tools.");
        let body = model::store::canonical_body(&dead).unwrap();
        store.append_event("mcp", "mcp", "mcp", thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
    }
    let root = dir.path().join("transcripts");
    serve::eval_filing::validate_new_reports(&mut store, Some(&root), serve::attest::fixture::SESSION);
    let text = not_counted_words(&store, "thor");
    assert!(text.starts_with("[THOR] The report 'eval-thor-2026-10-03' is on file but does not count as this project's evaluation: "), "{text}");
    assert!(text.contains("'eval-thor-2026-10-02' (on file, did not count: "), "the older dead one is named too: {text}");
    assert!(text.contains("The last report that counts: 'eval-thor-2026-10-01'."), "{text}");
    assert!(text.ends_with("The evaluation is still owed.\n\n"), "{text}");
}

/// Field test 15, collect 19b: the ask counts what the evaluation can list
/// (what fired in the asked session or in another session of the project)
/// apart from what is owed but not on the list, and says which is which.
#[test]
fn the_ask_counts_the_verdict_list_apart_from_what_is_owed_but_not_listed() {
    let (_dir, _db, mut store) = new_store();
    owe_project(&mut store, 2, Some("thor"));
    // The fixture serves each item in sessions s0..: session "s0" saw both.
    let on_list = "(the items that fired in this session or in another session of this project, and owe a verdict)";
    let seen = verdict_list_words(&store, "thor", "s0");
    assert_eq!(seen, format!("2 item(s) will be on this evaluation's verdict list {on_list}."));
    // A session that never saw them fire: they fired in other sessions of
    // the project, so they are on the list all the same.
    let elsewhere = verdict_list_words(&store, "thor", "never-in-the-room");
    assert_eq!(elsewhere, format!("2 item(s) will be on this evaluation's verdict list {on_list}."));

    // Past the cap the rest is owed but not on the list, and says so.
    let (_dir, _db, mut store) = new_store();
    owe_project(&mut store, 7, Some("thor"));
    let capped = verdict_list_words(&store, "thor", "never-in-the-room");
    assert!(capped.starts_with("5 item(s) will be on this evaluation's verdict list"), "{capped}");
    assert!(capped.contains("2 more item(s) of this project owe a verdict but are not on this list"), "{capped}");
    assert!(capped.ends_with("need nothing from you now."), "{capped}");

    // Global items that fired only in sessions that never worked in the
    // project are not reachable from its evaluation.
    let (_dir, _db, mut store) = new_store();
    owe_project(&mut store, 3, None);
    let unreachable = verdict_list_words(&store, "thor", "never-in-the-room");
    assert!(unreachable.starts_with("No item is on this evaluation's verdict list"), "{unreachable}");
    assert!(unreachable.contains("3 more item(s) of this project owe a verdict but are not on this list"), "{unreachable}");
}

/// Field test 14, C5: a line is said to a session once, then not again
/// until the line itself changes.
#[test]
fn a_line_is_said_once_per_session_until_it_changes() {
    let (_dir, db, _store) = new_store();
    let line = "[THOR] The report 'a' is on file but does not count.".to_string();
    assert_eq!(said_once(&db, "s1", line.clone()), Some(line.clone()), "the first Stop says it");
    assert_eq!(said_once(&db, "s1", line.clone()), None, "the second stays quiet");
    assert_eq!(said_once(&db, "s1", line.clone()), None);
    assert_eq!(said_once(&db, "s2", line.clone()), Some(line.clone()), "another session is told");
    let changed = "[THOR] The report 'b' is on file but does not count.".to_string();
    assert_eq!(said_once(&db, "s1", changed.clone()), Some(changed), "a new report is said again");
}

/// Served under `usefulness::ASSISTANT_DELIVERY_ACTOR`, same
/// reason as `judgement_debt_tests`'s own `serve_as`: `owe` below claims
/// to build real judgement debt for the context line's own count, and
/// only an assistant-attributed firing counts as one any more.
///
/// One firing per session: the debt counts sessions, so `times`
/// sessions are served the item.
fn serve_it(store: &mut EventStore, id: &str, times: usize) {
    for i in 0..times {
        let session = format!("s{i}");
        deliver::record_delivery_with_trigger(store, &session, &session, usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-08-07T00:00:00Z", &[id.to_string()], Some("git push origin main"));
    }
}

/// Declares `n` never-judged global items and serves each one enough
/// times to sit in this checkout's own judgement debt, under the fixed
/// fixture session "s" - never the real session id a test under this
/// module uses (`serve_marker_minutes_ago` below), so these never also
/// answer "has THIS session worked here". Only feeds the message's own
/// "N item(s) currently owe a verdict here" context line now; no longer
/// a condition for `evaluation_debt` to speak at all.
fn owe(store: &mut EventStore, n: usize) {
    owe_project(store, n, None);
}

fn owe_project(store: &mut EventStore, n: usize, project: Option<&str>) {
    for i in 0..n {
        let id = format!("owed-{}-{i}", project.unwrap_or("global"));
        declare(store, &id, project);
        serve_it(store, &id, JUDGEMENT_DEBT_AFTER);
    }
}

/// A fresh store beside a real, throwaway db path - `evaluation_debt`
/// reads its sidecar from disk (`usefulness::project_eval_state`), so
/// `EventStore::in_memory()` (no path at all) cannot stand in for the
/// fixture here.
fn new_store() -> (tempfile::TempDir, std::path::PathBuf, EventStore) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();
    (dir, db, store)
}

/// Write the evaluation-debt sidecar directly, the same JSON shape
/// `usefulness::update_eval_debt_state` itself writes - the only way to
/// seed `last_evaluation_seen` (or `asked_count`/`first_asked_since_
/// report`) at an exact, controllable instant, since `evaluation_debt`
/// itself always reads the real wall clock (`time::now_unix`), never a
/// fixture instant, and `update_eval_debt_state` only ever stamps `now`
/// on a genuinely new report rather than an arbitrary past one. Mirrors
/// `ops::health`'s own test-only `seed_eval_debt_state` helper.
fn seed_eval_state(db: &Path, project: Option<&str>, state: usefulness::ProjectEvalState) {
    let mut all: usefulness::EvalDebtState = Default::default();
    all.insert(project.unwrap_or("").to_string(), state);
    std::fs::write(usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// An instant `usefulness::eval_report_covers` will always agree still
/// covers, relative to the real "now" - replaces the retired
/// `start_of_today_utc` (seventh rewrite the UTC-calendar-
/// day rule it measured against is gone, and reusing it under the new
/// rolling window would be wrong at least once a day, whenever the test
/// suite happened to run within `usefulness::EVAL_REPORT_COVERS_HOURS`
/// of real UTC midnight). One hour ago is comfortably inside the window
/// regardless of wall-clock time.
fn recently_covered() -> i64 {
    time::now_unix() - 3600
}

/// The mirror of `recently_covered` above: an instant safely OUTSIDE
/// `usefulness::EVAL_REPORT_COVERS_HOURS`, so a fixture can prove the
/// "does not cover any more" branch regardless of wall-clock time.
fn no_longer_covered() -> i64 {
    time::now_unix() - (usefulness::EVAL_WEEKLY_DAYS * 24 + 1) * 3600
}

/// A `SessionWorkState` fixture carrying `minutes` worth of accrued work
/// - `evaluation_debt` reads accrued seconds directly from this struct
///   (`usefulness`'s own "evaluation debt" section), rather than measuring
///   wall-clock elapsed time from a served item, so a test only needs to build one of these directly instead of
///   making real wall-clock time pass.
fn work_minutes(minutes: i64) -> usefulness::SessionWorkState {
    usefulness::SessionWorkState {
        anchor_unix: Some(time::now_unix()),
        accrued_secs: minutes * 60,
        last_event_unix: Some(time::now_unix()),
        ..Default::default()
    }
}

/// The identical fixture as `work_minutes` above, plus the two risk
/// counters the sixth rewrite added - see `usefulness`'s
/// own "the repeat's own risk" doc comment. Needed by every "repeat
/// fires" test below: accrued time alone is no longer enough.
fn work_minutes_with_risk(minutes: i64, edits_since_test: u32, compacted_since_anchor: bool) -> usefulness::SessionWorkState {
    usefulness::SessionWorkState { edits_since_test, compacted_since_anchor, ..work_minutes(minutes) }
}

// --------------------------------------------------------- evaluation_debt
//
// (fourth rewrite, `usefulness`'s own "evaluation
// debt" section) from a rolling 24-hour window measured against
// `tracking_since`/`last_evaluation_seen` to a UTC calendar day measured
// against `last_evaluation_seen` alone - `seed_eval_state` writes that
// field directly.: the UTC
// calendar day gave way to a rolling `usefulness::EVAL_REPORT_COVERS_
// HOURS`-hour window (`usefulness::eval_report_covers`); `recently_
// covered`/`no_longer_covered` build a fixture instant safely inside or
// outside that window, relative to the REAL wall clock this function
// reads - simpler than the retired `start_of_today_utc`, which had to
// dodge a real calendar-day boundary this rule no longer has.
// "how long has this session
// worked here" moved from a store-derived timestamp
// (`session_first_served_in_project`, retired) to `work_minutes` above,
// a plain `usefulness::SessionWorkState` fixture handed straight to
// `evaluation_debt` - the accrual mechanism itself (`accrue_session_
// work`/`record_hook_event`) has its own, separate unit tests in
// `usefulness::session_work_tests`; this module only proves what
// `evaluation_debt` does once handed a particular accrued total.
//
// EVERY "FIRES" CASE BELOW IS SCOPED TO A REAL PROJECT (`Some("thor")`):
// a checkout with no project can never file the Report that silences
// this debt (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`), so it must
// never be asked regardless of report history or time worked - see
// `is_silent_for_a_checkout_with_no_project_regardless_of_report_
// history_or_time_worked` and `the_identical_case_with_a_project_still_
// fires` below for the corrected pair: the exact same fixture, once
// proving `None` is always silent, once proving `Some("thor")` fires.

#[test]
fn fires_when_no_report_has_ever_been_seen_and_the_session_has_worked_here_long_enough() {
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 12, Some("thor"));
    let asked =
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("no report ever seen, enough time worked");
    assert!(asked.starts_with("[THOR]"), "{asked}");
    assert!(asked.contains("This project has not had an evaluation yet"), "{asked}");
    assert!(asked.contains("This session has worked here for"), "{asked}");
    assert!(asked.contains("minute(s)"), "{asked}");
    assert!(asked.contains("5 item(s) will be on this evaluation's verdict list"), "{asked}");
    assert!(asked.contains("7 more item(s) of this project owe a verdict but are not on this list"), "{asked}");
    assert!(asked.contains("It has been asked 1 time(s)"), "{asked}");
    assert!(asked.contains("A turn cannot end until the evaluation report for this project is filed"), "{asked}");
    assert!(asked.contains("After that it is quiet for 7 day(s)"), "{asked}");
}

/// The ask itself no longer carries a batch computed live - a
/// list that could name a rule the evaluation is not held to. The start
/// note that rides with it says what THOR decided itself at the start
/// and what is left for the session, from the start record alone.
#[test]
fn the_ask_carries_no_live_batch_and_the_start_note_says_what_the_machine_decided() {
    let (_dir, db, mut store) = new_store();
    let owed = model::store::EVALUATION_TEETH_BATCH + 2;
    for i in 0..owed {
        let id = format!("heavy-{i:02}");
        let item = Item {
            id: id.clone(),
            kind: Kind::Rule,
            text: format!("a heavy fixture rule {id}"),
            bindings: vec![Binding::Moment(intent::Action::Commit)],
            severity: Some(model::item::Severity::Irreversible),
            project: Some("thor".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        // Straight into the log: the write gate would ask this heavy rule
        // for a tooth or a reason, which is exactly what it still lacks.
        let body = serde_json::to_string(&item).unwrap();
        store.append_event("legacy", &id, "migration", thor_core::event_store::EventKind::FactCreated, &id, None, &body).unwrap();
        serve_it(&mut store, &id, 1);
    }
    let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("the evaluation is owed");
    assert!(!asked.contains("This report's batch of rules") && !asked.contains("heavy-00"), "no live batch in the ask: {asked}");

    let started = serve::eval_session::start(&db, &mut store, "0de7dc52-1b97-4b66-948f-61e4438043b2", "thor", "stop-ask").unwrap();
    let note = serve::eval_session::start_note(&started.start);
    assert!(note.contains(&format!("THOR tried {owed} old rule(s) of this project itself")), "{note}");
    assert!(note.contains(&format!("{owed} became a note")) && note.contains("not reached this time: 0"), "{note}");
    assert!(note.contains("a. THE BATCH - no rule needs a fix from you"), "{note}");
}

/// Case named in the build brief: zero items owed must still fire once
/// enough time has been worked - the item count is context in the
/// message now, never a condition. Deliberately no `owe_project` call
/// at all.
#[test]
fn fires_with_zero_items_owed_once_worked_long_enough_with_no_report() {
    let (_dir, db, store) = new_store();
    let asked =
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("a zero-item backlog must still owe an evaluation");
    assert!(asked.contains("No item is on this evaluation's verdict list"), "{asked}");
}

/// THE NO-PROJECT GUARD (`no evaluation is asked outside a project,
/// where no report can be filed`), proven at the pure-function level: a
/// real backlog, a report seen yesterday (never today), 90 minutes
/// accrued this session - stays silent for `None`. A checkout with no
/// project can never file the Report that would silence this (ground
/// 21, `NO_SCOPE_PROBLEM`, in `model::gate`), so it must never be asked
/// regardless of report history or how well-worked it looks.
#[test]
fn is_silent_for_a_checkout_with_no_project_regardless_of_report_history_or_time_worked() {
    let (_dir, db, mut store) = new_store();
    owe(&mut store, 12);
    seed_eval_state(&db, None, usefulness::ProjectEvalState {
        last_evaluation_seen: Some(no_longer_covered()),
        ..Default::default()
    });
    assert_eq!(
        evaluation_debt(&store, &db, None, &work_minutes(90)),
        None,
        "a checkout with no project must never be asked for the evaluation"
    );
}

/// THE CONTRAST: the identical fixture as the test just above, except
/// scoped to a real project - and this one must still fire, proving the
/// silence above is about the missing project specifically, not some
/// other accidental difference between the two fixtures.
#[test]
fn the_identical_case_with_a_project_still_fires() {
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 12, Some("thor"));
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(no_longer_covered()),
        ..Default::default()
    });
    assert!(
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
        "the identical case, scoped to a real project, must still fire"
    );
}

/// Case named in the build brief: less than an hour accrued -> silent,
/// however long this project has gone without a report.
#[test]
fn silent_when_the_session_has_worked_here_less_than_an_hour() {
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 12, Some("thor"));
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(no_longer_covered()),
        ..Default::default()
    });
    assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(30)), None);
}

/// Case named in the build brief: a report that still covers silences the
/// FIRST obligation, however long the session has worked - as long as
/// accrued work has not yet also crossed the REPEAT threshold (see the
/// repeat-ask tests further below for that boundary).
#[test]
fn a_recently_seen_report_silences_it() {
    let (_dir, db, store) = new_store();
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(recently_covered()),
        ..Default::default()
    });
    assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)), None);
}

/// Case named in the build brief: a report seen more than
/// `usefulness::EVAL_REPORT_COVERS_HOURS` ago no longer covers, and does
/// not silence the obligation.
#[test]
fn a_report_outside_the_coverage_window_does_not_silence_it() {
    let (_dir, db, store) = new_store();
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(no_longer_covered()),
        ..Default::default()
    });
    assert!(
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
        "a report outside the coverage window must not buy silence"
    );
}

/// THE DELIBERATE BEHAVIOUR CHANGE from the retired `tracking_since`
/// grace period: a project THOR has NEVER tracked before (no sidecar at
/// all) now fires the very first time a session has worked here long
/// enough, exactly like any other project with no report ever seen -
/// `tracking_since` no longer gates anything (this file's own
/// "evaluation debt" section, fourth rewrite), so there is no first-day
/// grace period left to grant. Before this rewrite this fixture was
/// silent (`tracking_since` of `None` read as "not yet stale").
#[test]
fn fires_with_no_sidecar_at_all_once_enough_time_is_worked() {
    let (_dir, db, store) = new_store();
    // Deliberately no `seed_eval_state` call: this is the very first
    // Stop this project has ever been seen at.
    assert!(
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
        "no report ever seen fires immediately once enough time is worked, with no grace period"
    );
}

/// Case named in the build brief: a session that has accrued no work at
/// all yet is silent - `eval_debt_owed` reads zero minutes the same as
/// "not yet an hour", never as a crash or a guess. Mirrors what a
/// session's very first hook event in a project would actually hand
/// `evaluation_debt` (`usefulness::accrue_session_work`'s own "the very
/// first event is a reset to zero" behaviour).
#[test]
fn is_silent_for_a_session_with_no_accrued_work_yet() {
    let (_dir, db, store) = new_store();
    assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(0)), None);
}

/// The production detection path, not merely a hand-seeded sidecar: a
/// report freshly declared in the store, then read through the REAL
/// `update_eval_debt_state` (stamping `last_evaluation_seen` at the real
/// "now") - the exact call the Stop hook itself makes before ever
/// reaching `evaluation_debt` - must silence the very same turn.
#[test]
fn a_freshly_filed_report_silences_it_the_same_turn_via_a_real_stop() {
    let (_dir, db, mut store) = new_store();
    declare_report(&mut store, "eval-thor-2026-09-17", "thor");
    usefulness::update_eval_debt_state(&store, &db, Some("thor"), time::now_unix());
    assert_eq!(
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)),
        None,
        "a report the real detection path just saw must silence this the same turn"
    );
}

#[test]
fn a_different_projects_report_history_never_counts_toward_this_one() {
    let (_dir, db, store) = new_store();
    assert!(
        evaluation_debt(&store, &db, Some("acme"), &work_minutes(90)).is_some(),
        "fixture sanity: acme's own checkout sees it"
    );
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(recently_covered()),
        ..Default::default()
    });
    assert_eq!(
        evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)),
        None,
        "thor's own report today must silence thor, regardless of what acme's own history looks like"
    );
}

/// Case named in the build brief: "the ask counter increments per
/// blocked turn... and doctor shows it" - the message-building half:
/// with two asks already on record, the THIRD ask (this one) must name
/// itself as the third, not repeat "1".
#[test]
fn the_message_names_the_ask_count_including_this_ask_and_when_first_asked() {
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 3, Some("thor"));
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        asked_count: 2,
        first_asked_since_report: Some(recently_covered()),
        ..Default::default()
    });
    let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("still owed, must speak");
    assert!(asked.contains("It has been asked 3 time(s)"), "{asked}");
}

// ------------------------------------------------- evaluation_debt: rhythm
//
// Part G: ONE evaluation per week per project; on Max, daily
// while rot is found. There is no repeat ask any more, whatever the work
// or the risk after a report.

#[test]
fn a_report_seen_today_with_90_minutes_accrued_since_stays_silent() {
    let (_dir, db, store) = new_store();
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(recently_covered()),
        last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
        ..Default::default()
    });
    assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)), None);
}

/// The 3-hour re-ask is gone: hours of work, untested edits and a context
/// summary after a report, with a real backlog, still ask nothing on a
/// small plan or on Max.
#[test]
fn work_and_risk_after_a_report_never_fire_a_repeat() {
    for plan in [serve::plan::Plan::Small, serve::plan::Plan::Max] {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 5, Some("thor"));
        serve::plan::write(&db, plan, serve::plan::PlanSource::Confirmed).unwrap();
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(recently_covered()),
            last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
            ..Default::default()
        });
        let work = work_minutes_with_risk(600, usefulness::EVAL_REPEAT_MIN_UNTESTED_EDITS + 5, true);
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work), None, "{plan:?}: no repeat ask");
    }
}

/// A small plan asks again only once the week is up, and the ask says
/// which rhythm applies and how long it is then quiet.
#[test]
fn a_small_plan_asks_after_a_week_and_says_it_is_weekly() {
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 5, Some("thor"));
    seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
        last_evaluation_seen: Some(no_longer_covered()),
        last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
        ..Default::default()
    });
    let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("a week-old report on a small plan is due");
    assert!(asked.contains("The last evaluation report ('eval-thor-2026-09-17') was filed 7 days ago"), "{asked}");
    assert!(asked.contains("your plan is a smaller one, so this check runs once a week at most"), "{asked}");
    assert!(asked.contains("After that it is quiet for 7 day(s)"), "{asked}");
}

/// The switch on Max: with rot (a backlog of owed verdicts) a two-day-old
/// report is due and the ask says daily; the SAME state on a small plan
/// stays quiet. (Max with no rot is weekly: see the clock tests.)
#[test]
fn rot_makes_max_daily_and_never_changes_a_small_plan() {
    let two_days_ago = time::now_unix() - 2 * 86400;
    let state = || usefulness::ProjectEvalState {
        last_evaluation_seen: Some(two_days_ago),
        last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
        ..Default::default()
    };
    let (_dir, db, mut store) = new_store();
    owe_project(&mut store, 5, Some("thor"));
    seed_eval_state(&db, Some("thor"), state());
    serve::plan::write(&db, serve::plan::Plan::Max, serve::plan::PlanSource::Detected).unwrap();
    let work = work_minutes(90);
    let asked = evaluation_debt(&store, &db, Some("thor"), &work).expect("Max with rot is due after a day");
    assert!(asked.contains("your plan is Max and something is wrong in this project, so the check runs daily"), "{asked}");
    assert!(asked.contains("After that it is quiet for 1 day(s)"), "{asked}");

    serve::plan::write(&db, serve::plan::Plan::Small, serve::plan::PlanSource::Confirmed).unwrap();
    assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work), None, "a small plan stays weekly whatever is found");
}
