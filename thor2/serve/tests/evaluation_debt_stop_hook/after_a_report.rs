use super::*;

/// A report seen today, with accrued work since it well past `EVAL_FIRST_
/// WORK_MINUTES` but nowhere near `EVAL_REPEAT_WORK_MINUTES`, must stay
/// silent - the first threshold simply does not apply any more once today's
/// report already exists.
#[test]
fn a_report_seen_today_with_90_minutes_accrued_since_stays_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", recently_covered(), "eval-thor-fixture-covering");
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "well past the first threshold but nowhere near the repeat one must stay silent: {out}");
}

/// The 3-hour re-ask is gone (part G): 181 minutes of work after a report seen
/// today, with untested edits, still asks nothing
/// - end to end, through the real hook binary.
#[test]
fn a_report_seen_today_with_three_hours_and_a_risk_no_longer_fires_a_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", recently_covered(), "eval-thor-fixture-2026-09-17");
    seed_session_work_with_risk(
        &db,
        Some("thor-fixture"),
        "s1",
        181,
        serve::usefulness::EVAL_REPEAT_MIN_UNTESTED_EDITS,
        true,
    );

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "no repeat ask after a few hours, whatever the risk: {out}");
}

/// THE CENTRAL CASE THE SIXTH REWRITE EXISTS FOR (owner's decision,
/// The identical fixture as the test just above, MINUS any
/// risk, must now stay silent - end to end, through the real hook binary.
#[test]
fn three_hours_accrued_with_no_risk_at_all_stays_silent_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", recently_covered(), "eval-thor-fixture-2026-09-17");
    seed_session_work(&db, Some("thor-fixture"), "s1", 181);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(out.trim().is_empty(), "three hours accrued with no code change and no summary must stay silent: {out}");
}

/// Case named in the build brief: subagent edits count toward the risk
/// counter, but a subagent Stop never blocks - proven with the SAME
/// three-hours-plus-a-report fixture the "fires" test above uses, so a
/// version of the code that forgot the risk gate entirely would be caught
/// here too. `agent_id` marks every payload below as coming from a
/// Task-tool subagent, the identical signal `subagent_pretooluse_payload`/
/// `subagent_stop_payload` already use.
#[test]
fn subagent_untested_edits_count_toward_the_risk_counter_but_a_subagent_stop_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    seed_valid_report(&db, "thor-fixture", recently_covered(), "eval-thor-fixture-2026-09-17");
    seed_session_work(&db, Some("thor-fixture"), "sub1", 181);

    for _ in 0..serve::usefulness::EVAL_REPEAT_MIN_UNTESTED_EDITS {
        let payload = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": "sub1",
            "cwd": project_dir.to_string_lossy(),
            "agent_id": "a1dca2c0feb7f44fb",
            "agent_type": "general-purpose",
            "tool_name": "Edit",
            "tool_input": { "file_path": "fixture.rs" },
        })
        .to_string();
        let out = run_hook(&db, &payload, &sandbox);
        assert!(out.trim().is_empty(), "PreToolUse never blocks for this debt, subagent or not: {out}");
    }

    let edits = serve::usefulness::project_eval_state(&db, Some("thor-fixture"))
        .sessions
        .get("sub1")
        .expect("a subagent's own PreToolUse must still record its own session's accrual")
        .edits_since_test;
    assert_eq!(
        edits, serve::usefulness::EVAL_REPEAT_MIN_UNTESTED_EDITS,
        "a subagent's own untested edits must still count toward the risk counter"
    );

    let out = run_hook(&db, &subagent_stop_payload("sub1", &project_dir), &sandbox);
    assert!(
        out.trim().is_empty(),
        "a subagent's Stop must never be held for the evaluation debt, however large its risk counter has grown: {out}"
    );
}

/// Case named in the build brief: a new evaluation-report Report for the
/// project silences it - the whole point of this debt: filing the report is
/// what tells THOR the evaluation happened. Uses the REAL production
/// detection path (a report declared in the store, read back through a real
/// Stop) rather than a hand-seeded sidecar.
#[test]
fn a_new_evaluation_report_for_the_project_silences_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    let owed_ids = declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let first = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&first).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {first}"));
    assert_eq!(v["decision"], "block", "fixture sanity, before the report is filed: {first}");

    // File the evaluation report through the store directly - the same
    // shape `eval-command.example.md`'s own final step files with
    // `remember`: kind Report, this project, tagged `evaluation-report`.
    // The judgement debt fixture sanity just proved above must be settled
    // FIRST - see `pay_down_judgement_debt`'s own doc comment - a real
    // evaluation pays it down before it ever files the report too.
    let mut store = EventStore::open_existing(&db).unwrap();
    pay_down_judgement_debt(&mut store, &owed_ids);
    declare_report(&mut store, "eval-thor-fixture-2026-09-17", "thor-fixture");
    // A fresh session, so a stale minutes-worked timestamp is not what is
    // silencing the second call - it must clear the "served this project"
    // gate on its own too.
    seed_session_work(&db, Some("thor-fixture"), "s2", 90);
    drop(store);

    let second = run_hook(&db, &stop_payload("s2", &project_dir), &sandbox);
    assert!(second.trim().is_empty(), "a newly filed evaluation report must silence the obligation: {second}");
}

/// Why: a clock fed by ANY
/// verdict that applied to a checkout - global items included - reset
/// itself from unrelated activity elsewhere. `last_evaluation_seen`
/// structurally cannot regress the same way: `update_eval_debt_state` only
/// ever stamps it from a live Report tagged `evaluation-report`, never from
/// a plain `mark`. Marking a handful of totally unrelated global facts must
/// not silence this project's own obligation.
#[test]
fn regression_verdicts_on_unrelated_global_items_never_silence_this() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    // Verdicts on OTHER global items - none of these apply to the backlog
    // under test, and none carry the `evaluation-report` tag; they exist
    // only to prove a plain `mark` never masquerades as a filed report.
    for i in 0..6 {
        let id = format!("unrelated-global-{i}");
        let item = Item {
            id: id.clone(),
            kind: Kind::Rule,
            text: format!("an unrelated global fixture fact number {i}"),
            bindings: vec![Binding::Always],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("this stops being true".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "fixture", "fixture", "fixture", &item).unwrap();
        serve::mark::record_useful(&mut store, "s", "s", "t", "2026-09-08T00:00:00Z", &id, None).unwrap();
    }
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("unrelated global verdicts must never silence this: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("Run the THOR evaluation"), "{reason}");
}

// --------------------------------------------- silences: no project at all
//
// A checkout that resolves to NO project at all can never file the Report
// that silences this debt (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`),
// so it must never be asked, and the sidecar update must never even run,
// regardless of how long the session has worked or what a pre-existing
// sidecar entry happens to carry.
