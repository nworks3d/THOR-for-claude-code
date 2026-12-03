use super::*;

#[test]
fn is_silent_for_a_subagent_payload_on_the_same_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let out = run_hook(&db, &subagent_stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "a subagent's Stop must never be held for the evaluation debt: {out}");
}

/// Subagent `PreToolUse` events accrue work for their own session
/// (`usefulness::record_hook_event` runs for a subagent too), but a subagent
/// `Stop` never blocks, however much that accrual has grown: the sidecar is
/// read after the `PreToolUse`, then a `Stop` for the same session is silent.
#[test]
fn subagent_pretooluse_events_accrue_work_but_a_subagent_stop_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), "sub1", 90);

    let out = run_hook(&db, &subagent_pretooluse_payload("sub1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "PreToolUse never blocks for this debt, subagent or not: {out}");
    let accrued_after_pretooluse = serve::usefulness::project_eval_state(&db, Some("thor-fixture"))
        .sessions
        .get("sub1")
        .expect("a subagent's own PreToolUse must still record its own session's accrual")
        .accrued_secs;
    assert!(
        accrued_after_pretooluse >= 90 * 60,
        "the seeded 90 minutes must still be there, not reset by being a subagent event: {accrued_after_pretooluse}"
    );

    let out = run_hook(&db, &subagent_stop_payload("sub1", &project_dir), &sandbox);
    assert!(
        out.trim().is_empty(),
        "a subagent's Stop must never be held for the evaluation debt, however much it has accrued: {out}"
    );
}

/// With zero items owed, THOR still settles the evaluation once enough time
/// has been worked: the item count is message context, never a condition.
/// Deliberately no `declare_owed_items` call at all.
#[test]
fn zero_items_owed_is_settled_by_thor_once_worked_long_enough() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let store = EventStore::new(&db).unwrap();
    seed_session_work_bare(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    // Nothing on any list: THOR settles the evaluation itself, no turn is held.
    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(!is_block(&out), "a zero-item evaluation is settled by THOR: {out}");
    let store = EventStore::new(&db).unwrap();
    assert!(model::store::newest_valid_evaluation(&store, Some("thor-fixture")).is_some(), "its report counts");
}

/// A read-only COPY of the memory cannot start or file an evaluation (no
/// writable store, no write tools), so its Stop must never hold the turn for
/// one - the same store, session and work that hold a normal Stop above.
#[test]
fn a_copy_never_holds_the_turn_for_an_evaluation() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let store = EventStore::new(&db).unwrap();
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.contains("\"block\""), "control: without the copy marker the same Stop is held: {out}");

    thor_core::copy_mode::write_marker(&db, &Default::default()).unwrap();
    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(!out.contains("block"), "a copy must not hold the turn for an evaluation: {out}");
    assert!(!out.contains("evaluation"), "and must not nag about one: {out}");
}

/// A session that worked here less than an hour is not asked, however long
/// this project has gone without a report.
#[test]
fn is_silent_when_the_session_has_worked_here_less_than_an_hour() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 30);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "less than an hour worked here must never speak: {out}");
}

/// 59 minutes worked is one minute under the floor: silent, however long this
/// project has gone without a report.
#[test]
fn is_silent_at_fifty_nine_minutes_worked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 59);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "59 minutes must not yet be enough: {out}");
}

/// A session with no accrued work yet is silent: a session that has done
/// nothing here is not pulled into the evaluation. This is also what a
/// session's very first hook event in a project looks like:
/// `usefulness::accrue_session_work` resets a never-seen (project, session)
/// pair's accrual to zero.
#[test]
fn is_silent_for_a_session_with_no_accrued_work_yet() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    // Deliberately no `seed_session_work` call: this is "s1"'s very first
    // hook event ever seen in this project.
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "a session with no accrued work yet must not be hijacked into the evaluation: {out}");
}

/// A report that still covers silences the ask for as long as it covers,
/// across two separate turns and not only the Stop right after the report.
#[test]
fn a_recently_seen_report_silences_it_for_as_long_as_it_covers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", recently_covered(), "eval-thor-fixture-covering");
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let first = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(first.trim().is_empty(), "a report that still covers must silence the first turn: {first}");
    let second = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(second.trim().is_empty(), "and every turn after it, for as long as it keeps covering: {second}");
}

/// A report outside the coverage window does not silence the ask.
#[test]
fn a_report_outside_the_coverage_window_does_not_silence_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", no_longer_covered(), "eval-thor-fixture-covering");
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("a report outside the coverage window must not buy silence: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
}

/// Two days after a report, however long the work goes on (59 minutes
/// or 10 hours), a small plan is not asked again: the rhythm is one
/// evaluation per week.
#[test]
fn two_days_after_a_report_nothing_is_asked_however_long_the_work() {
    for minutes in [59, 61, 600] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let sandbox = Sandbox::new();
        let project_dir = sandbox.project_dir("thor-fixture");

        let mut store = EventStore::new(&db).unwrap();
        declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
        drop(store);
        seed_valid_report(&db, "thor-fixture", serve::time::now_unix() - 2 * 86400, "eval-thor-fixture-covering");
        seed_session_work(&db, Some("thor-fixture"), "s1", minutes);
        let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
        assert!(out.trim().is_empty(), "{minutes} minutes, two days after a report, must be silent on a small plan: {out}");
    }
}

/// A week and an hour after a report the project is owed its evaluation
/// again, and the ask says the rhythm in one line.
#[test]
fn a_week_after_a_report_the_ask_comes_and_names_the_rhythm() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", no_longer_covered(), "eval-thor-fixture-covering");
    seed_session_work(&db, Some("thor-fixture"), "s1", 61);
    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("a week-old report must be asked about again: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("The last evaluation report ('eval-thor-fixture-covering') was filed 7 days ago"), "{reason}");
    assert!(reason.contains("your plan is a smaller one, so this check runs once a week at most"), "{reason}");
}

/// The plan decides: the same store with a Max plan on record and rot (a
/// later report that does not count) is asked after two days, and the ask
/// says it is daily. A backlog of owed verdicts alone is no rot: see `a_backlog_of_verdicts_alone_keeps_max_on_weekly`.
#[test]
fn on_max_rot_brings_the_ask_back_after_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    serve::plan::write(&db, serve::plan::Plan::Max, serve::plan::PlanSource::Confirmed).unwrap();
    seed_valid_report(&db, "thor-fixture", serve::time::now_unix() - 2 * 86400, "eval-thor-fixture-covering");
    // Something is wrong: a report filed after it that does not count.
    let mut store = EventStore::open_existing(&db).unwrap();
    let dead = serve::eval_filing::fixture::report("eval-thor-fixture-dead", "thor-fixture", "TLDR: all fine.");
    let body = model::store::canonical_body(&dead).unwrap();
    store.append_event("mcp", "mcp", "mcp", EventKind::FactCreated, &dead.id, None, &body).unwrap();
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), "s1", 61);
    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("Max with rot must be asked after a day: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("your plan is Max and something is wrong in this project, so the check runs daily"), "{reason}");
}
