use super::*;

#[test]
fn fires_for_a_main_session_and_names_the_real_eval_path_when_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    sandbox.seed_eval_command();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("[THOR]"), "{reason}");
    assert!(reason.contains("This project has not had an evaluation yet"), "{reason}");
    assert!(reason.contains("This session has worked here for"), "{reason}");
    let listed = model::store::EVALUATION_JUDGEMENT_LIST_MIN;
    assert!(reason.contains(&format!("{listed} item(s) will be on this evaluation's verdict list")), "{reason}");
    assert!(
        reason.contains(&format!("{} more item(s) of this project owe a verdict but are not on this list", OWED_CONTEXT_COUNT - listed)),
        "{reason}"
    );
    assert!(reason.contains("It has been asked 1 time(s)"), "{reason}");
    // Only items to judge are on the lists: the short path gives the steps and
    // does not send the session to the routine file.
    let expected_path = sandbox.eval_command_path();
    assert!(reason.contains("THIS EVALUATION IS SHORT"), "{reason}");
    assert!(!reason.contains(&expected_path.display().to_string()), "the short path must not name the routine file: {reason}");
    assert!(reason.contains("A turn cannot end until the evaluation report for this project is filed"), "{reason}");
    assert!(reason.contains("After that it is quiet for 7 day(s)"), "{reason}");
}

#[test]
fn falls_back_to_the_generic_note_when_no_eval_file_exists() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    // Deliberately no `seed_eval_command()` call: the sandbox HOME exists,
    // but nothing lives at `.claude/commands/thor-eval.md` under it.
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("[THOR]"), "{reason}");
    assert!(
        !reason.contains(&sandbox.home.path().display().to_string()),
        "must never claim a path that does not exist: {reason}"
    );
    // Only items to judge are on the lists: the short path needs no routine
    // file, so nothing is said about one being missing.
    assert!(reason.contains("THIS EVALUATION IS SHORT"), "{reason}");
    assert!(!reason.contains("no evaluation routine is installed"), "{reason}");
}

/// Case named in the build brief: a store where BOTH the evaluation and the
/// judgement debt are due shows the evaluation first - since an evaluation
/// settles the judgement debt anyway. Every owed item is served under the
/// real session here, on purpose - unlike every other test in this file -
/// so the judgement debt's own `seen` filter (`bin/serve.rs`'s `judgement_
/// debt`) would genuinely also fire were it ever reached.
#[test]
fn both_debts_due_shows_the_evaluation_first() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    let ids = declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    for id in &ids {
        serve::deliver::record_delivery(&mut store, "s1", "fixture", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(id));
    }
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("Run the THOR evaluation"), "the evaluation debt must speak first: {reason}");
    assert!(!reason.contains("Judge ALL"), "the judgement debt's own per-item text must not also appear: {reason}");
}

/// Case named in the build brief: "blocks on the Stop of a new turn again
/// and again while no report exists" - three separate, fresh turns (each
/// its own `stop_hook_active: false` payload) with no report ever filed
/// must ALL block, each naming one more ask than the last - the
/// once-per-session wall does not apply to this debt.
#[test]
fn blocks_on_the_stop_of_a_new_turn_again_and_again_while_no_report_exists() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    for turn in 1..=3 {
        let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
        let v: serde_json::Value =
            serde_json::from_str(&out).unwrap_or_else(|e| panic!("turn {turn}: expected a decision JSON: {e}: {out}"));
        assert_eq!(v["decision"], "block", "turn {turn} must still block: {out}");
        let reason = v["reason"].as_str().unwrap();
        // The first hold carries the whole ask; the holds after it the short form.
        let counted = if turn == 1 { format!("It has been asked {turn} time(s)") } else { format!("asked {turn} time(s)") };
        assert!(reason.contains(&counted), "turn {turn}: {reason}");
    }
}

/// Case named in the build brief: "does not block twice in the same turn
/// (stop_hook_active)". The first Stop of a turn blocks; a RETRY of that
/// same turn (`stop_hook_active: true`, `retry_stop_payload`) must not -
/// this debt adds no loop-safety mechanism of its own, it relies entirely
/// on `hook_once`'s own top-of-`Stop`-arm handling of the flag, which never
/// even reaches this debt's own code on a retry carrying an empty message.
#[test]
fn does_not_block_twice_in_the_same_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let first = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&first).expect("the first Stop of the turn must fire");
    assert_eq!(v["decision"], "block", "fixture sanity: {first}");

    // Nothing was done since the hold: the retry never holds again (loop
    // safety). it is not silent either while the evaluation it
    // started is still owed - one line says so.
    let retry = run_hook(&db, &retry_stop_payload("s1", &project_dir), &sandbox);
    assert!(!is_block(&retry), "a retry with nothing done since the hold must never block again: {retry}");
    assert!(retry.contains("does not hold the turn again (nothing was done since the last hold)"), "{retry}");
}

/// FIELD DEFECT 2: both sessions did their evaluation work INSIDE
/// the turn the ask held, then ended it meaning to "file next turn" - and the
/// Stop of a held turn (`stop_hook_active`) let both go silently, so no next
/// turn ever came. Now the evaluation the session owes holds that Stop again
/// once the session did something since the hold, says to file in this very
/// turn, and lets go only after nothing more is done.
#[test]
fn a_turn_held_for_the_evaluation_is_held_again_until_its_report_is_filed() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(40);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);
    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first) && first.contains("[THOR] The evaluation of 'fxp' started"), "{first}");

    // The session works inside the held turn (a THOR-visible call), then
    // ends the turn without filing.
    {
        let mut store = EventStore::new(&db).unwrap();
        served_in(&mut store, "fxp", &s, 0);
    }
    let again = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&again), "the evaluation it owes holds the held turn again: {again}");
    assert!(again.contains("is still open and its report is not filed") && again.contains("file the report NOW"), "{again}");

    // Nothing more done: never a loop.
    let then = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&then), "{then}");
    assert!(then.contains("is still open and its report is not filed"), "never silent while it is owed: {then}");
}

/// the hold named `eval-<project>-<date>` also when an
/// earlier evaluation's report already held that id. It names the first FREE
/// id: the plain one while nothing holds it, `-2` once something does.
#[test]
fn the_hold_names_the_first_free_report_id() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(41);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);
    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first), "{first}");
    let started = {
        let store = EventStore::new(&db).unwrap();
        model::store::evaluation_starts_of_session(&store, &s).pop().expect("the ask started one")
    };
    let date: String = serve::time::iso8601_from_unix(started.frozen.started_unix).chars().take(10).collect();
    let plain = format!("eval-fxp-{date}");

    {
        let mut store = EventStore::new(&db).unwrap();
        served_in(&mut store, "fxp", &s, 0);
    }
    let again = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(again.contains(&format!("id {plain} and your own plain summary")), "{again}");

    // An earlier evaluation's report holds the plain id now.
    {
        let mut store = EventStore::new(&db).unwrap();
        let earlier = model::item::Item {
            id: plain.clone(),
            kind: model::item::Kind::Report,
            text: "the first evaluation of the day".to_string(),
            bindings: vec![],
            severity: None,
            project: Some("fxp".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "fixture", "fixture", "fixture", &earlier).unwrap();
        served_in(&mut store, "fxp", &s, 1);
    }
    let taken = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(taken.contains(&format!("id {plain}-2 and your own plain summary")), "{taken}");
}

/// FIELD DEFECT 2, the void half: a filing refused as void promised "the next
/// Stop starts a fresh evaluation", and the Stop of the held turn let the
/// session go silently. Now that Stop starts the fresh evaluation it promised
/// and holds the turn with its start note.
#[test]
fn a_voided_evaluation_starts_the_fresh_one_inside_the_held_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(41);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);
    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first), "{first}");
    let voided = {
        let mut store = EventStore::new(&db).unwrap();
        let open = model::store::open_evaluation_start(&store, &s, "fxp").expect("the ask started one");
        served_in(&mut store, "fxp", &s, 0);
        let outside = model::store::FrozenVoid { id: "fx-active-fxp".to_string(), seq: 1, door: "a side door in the fixture".to_string() };
        serve::eval_session::void(&mut store, &open, &outside).expect("void");
        open.id
    };
    let again = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&again), "the fresh evaluation the void promised: {again}");
    assert!(again.contains(&format!("('{voided}') was closed as void")), "{again}");
    let store = EventStore::new(&db).unwrap();
    let fresh = model::store::open_evaluation_start(&store, &s, "fxp").expect("a fresh evaluation is open");
    assert_ne!(fresh.id, voided);
    assert!(again.contains(&fresh.id), "its start note rides with the hold: {again}");
}

/// FIELD DEFECT 1 through the real hook: S1 started the project's evaluation
/// 90 minutes ago and worked a minute ago. S2's Stop is due, yet it starts no
/// second evaluation - one line names S1 - however old S1's start is (the old
/// one-hour exemption let the second start happen). Once S1 has been quiet
/// for 30 minutes, S2's Stop takes the evaluation over and S1's is closed as
/// superseded, never voided.
#[test]
fn one_project_runs_one_evaluation_and_a_quiet_one_is_taken_over() {
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let (s1, s2) = (uuid(42), uuid(43));
    let now = serve::time::now_unix();
    let case = |quiet_minutes: i64| -> (String, std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        listed_item(&db, "fxp");
        {
            let mut store = EventStore::new(&db).unwrap();
            serve::attest::fixture::quiet_start_at(&mut store, &s1, "fxp", now - 90 * 60);
            served_in(&mut store, "fxp", "fixture", 0);
            let at = serve::time::iso8601_from_unix(now - quiet_minutes * 60);
            serve::mark::record_useful(&mut store, &s1, "mcp", "mcp", &at, "fx-active-fxp", None).unwrap();
        }
        seed_project_clock(&db, "fxp", 120);
        seed_own_work(&db, "fxp", &s2, 30, 1);
        let out = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
        (out, db, dir)
    };
    let (active, db, _keep) = case(1);
    assert!(!is_block(&active), "{active}");
    assert!(active.contains(&format!("is running in session {s1}")) && active.contains("since its last activity"), "{active}");
    let store = EventStore::new(&db).unwrap();
    assert!(model::store::open_evaluation_start(&store, &s2, "fxp").is_none(), "no second evaluation was started");
    drop(store);

    let (quiet, db, _keep) = case(45);
    assert!(is_block(&quiet) && quiet.contains("Run the THOR evaluation"), "{quiet}");
    let store = EventStore::new(&db).unwrap();
    assert!(model::store::open_evaluation_start(&store, &s2, "fxp").is_some(), "S2 runs it now");
    let s1_start = model::store::evaluation_starts_of_session(&store, &s1).pop().unwrap();
    assert!(model::store::open_evaluation_start(&store, &s1, "fxp").is_none(), "S1's is no longer open");
    assert_eq!(s1_start.frozen.void, None, "superseded, never voided");
}

/// Case named in the build brief: "the ask counter increments per blocked
/// turn and resets when a report is seen" - proven end to end: three fresh
/// turns each name the next count on the sidecar itself, then a filed
/// report resets `asked_count`/`first_asked_since_report` back to
/// zero/`None` (doctor reads the identical fields - see `ops::health`'s own
/// `judgement_debt_line` tests for the doctor-facing half of this).
#[test]
fn the_ask_counter_increments_per_turn_and_resets_once_a_report_is_seen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    let owed_ids = declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    for turn in 1..=3 {
        run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
        let state = serve::usefulness::project_eval_state(&db, Some("thor-fixture"));
        assert_eq!(state.asked_count, turn, "turn {turn}: the ask count must match exactly");
        assert!(state.first_asked_since_report.is_some(), "turn {turn}: the first-asked clock must be set");
    }

    // Settle the judgement debt before filing - see `pay_down_judgement_
    // debt`'s own doc comment: the filing gate now refuses otherwise.
    let mut store = EventStore::open_existing(&db).unwrap();
    pay_down_judgement_debt(&mut store, &owed_ids);
    declare_report(&mut store, "eval-thor-fixture-2026-09-17", "thor-fixture");
    seed_session_work(&db, Some("thor-fixture"), "s2", 90);
    drop(store);
    let after_report = run_hook(&db, &stop_payload("s2", &project_dir), &sandbox);
    assert!(after_report.trim().is_empty(), "a freshly filed report must silence this turn: {after_report}");

    let state = serve::usefulness::project_eval_state(&db, Some("thor-fixture"));
    assert_eq!(state.asked_count, 0, "a newly filed report must reset the ask counter");
    assert_eq!(state.first_asked_since_report, None, "and clear the first-asked clock");
}

// ------------------------------------------------------------- silences
