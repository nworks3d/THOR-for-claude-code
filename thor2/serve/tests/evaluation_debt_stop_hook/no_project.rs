use super::*;

/// Case named in the build brief: "no project silent" - proven even with a
/// pre-existing sidecar entry (seeded through the real, unchanged
/// `update_eval_debt_state` write) and 61 minutes of serving in that
/// session: stays silent, and leaves the sidecar file byte-for-byte exactly
/// as `seed_tracking_since` left it - not reset, not bumped, not touched at
/// all. This is also the shape a sidecar written before the third rewrite
/// Could still carry on a real machine - proving that legacy
/// entry is inert, never acted on again.
#[test]
fn is_silent_for_a_checkout_with_no_project_even_with_a_pre_existing_sidecar_entry_and_enough_time_worked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let cwd = sandbox.global_cwd();

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, None);
    // Deliberately no `seed_session_work` call: a no-project checkout can
    // never accrue work that matters here either - `record_hook_event`
    // itself refuses to touch the sidecar at all for `project: None` (see
    // its own doc comment), so there is nothing honest a "session has
    // worked here" fixture could even represent for this case.
    seed_tracking_since(&store, &db, None, 25);
    drop(store);

    let sidecar = serve::usefulness::eval_debt_state_path(&db);
    let before = std::fs::read_to_string(&sidecar).expect("fixture sanity: seed_tracking_since must have written the sidecar");

    let out = run_hook(&db, &stop_payload("s1", &cwd), &sandbox);
    assert!(out.trim().is_empty(), "a checkout with no project must never be asked for the evaluation: {out}");

    let after = std::fs::read_to_string(&sidecar).unwrap();
    assert_eq!(before, after, "a no-project Stop must never touch the sidecar, not even a pre-existing entry already there");
}

/// A companion to the test above, proving the gate structurally rather than
/// only by outcome. The test above seeds the sidecar before the Stop runs,
/// so - even if the `stop_project.is_some()` half of the gate were missing
/// entirely - `usefulness::update_eval_debt_state` would still be a no-op
/// the second time (its own `get_or_insert` never overwrites an existing
/// value, and no new report exists to stamp), so a byte-for-byte comparison
/// alone cannot tell "the write was skipped" apart from "the write ran and
/// happened to change nothing". This test closes that gap: with NO sidecar
/// seeded at all - the very first Stop this checkout would ever see - a
/// version of the code missing the gate would create the file right here.
/// This is the one assertion in this file that actually goes red if the
/// gate in `bin/serve/hook_entry.rs`'s `hook_once` (`if !is_subagent && stop_project.
/// is_some`) is weakened back to `if !is_subagent`.
#[test]
fn a_no_project_stop_never_creates_the_sidecar_file_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let cwd = sandbox.global_cwd();

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, None);
    // Deliberately no `seed_tracking_since` or `seed_session_work` call:
    // nothing has written the sidecar yet, the same as the very first Stop
    // this checkout would ever see - and a no-project checkout could never
    // honestly seed accrued work anyway (`record_hook_event` itself refuses
    // to touch the sidecar at all for `project: None`).
    drop(store);

    let sidecar = serve::usefulness::eval_debt_state_path(&db);
    assert!(!sidecar.exists(), "fixture sanity: nothing has written the sidecar yet");

    let out = run_hook(&db, &stop_payload("s1", &cwd), &sandbox);
    assert!(out.trim().is_empty(), "a checkout with no project must never be asked for the evaluation: {out}");
    assert!(
        !sidecar.exists(),
        "a no-project Stop must never create the sidecar file at all - the write is skipped entirely, not merely a no-op"
    );
}

/// THE CONTRAST both tests above need: a checkout that resolves to a real
/// project, 61 minutes worked, no report ever seen - and this one must
/// still fire, proving the silence above is really about the missing
/// project and nothing else accidentally different between the fixtures.
#[test]
fn the_identical_setup_with_a_real_project_still_fires() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 61);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out)
        .unwrap_or_else(|e| panic!("the identical setup, scoped to a real project, must still fire: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("Run the THOR evaluation"), "{reason}");
}

// --------------------------------------------------- regression: the others

/// Why: this project has measured twice what one
/// shared early return across several Stop-time gates does to the ones after
/// it (see `serve/src/bin/serve.rs`'s own `is_subagent` doc comment). Adding
/// a sixth gate between `judgement_debt` and the backlog burn must not
/// swallow an EARLIER debt - `setup_debt` runs first and must still win
/// outright, even on a store that ALSO satisfies the evaluation debt's own
/// condition.
#[test]
fn setup_debt_still_fires_with_an_eval_eligible_backlog_also_present() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    declare_setup_note(&mut store);
    declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);
    drop(store);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.starts_with("[THOR] This memory was just installed"), "setup_debt must still come first: {reason}");
    // The evaluation ask rides after it in the same block, instead
    // of waiting for a Stop setup does not hold
    // (`a_setup_block_carries_the_evaluation_ask`).
    assert!(reason.contains("Run the THOR evaluation"), "the ask rides with the setup block: {reason}");
}

// Only a valid report counts
//
// The Stop hook validates every report on file once (`serve::eval_filing`),
// and the evaluation's facts in the sidecar come from that record in the
// log only - overwritten at every Stop.

/// R16.2 (EV Z10): setting `last_evaluation_seen` to "now" in
/// `eval-debt-state.json` - no report behind it - must not silence the
/// evaluation for 16 hours. Both Stops block now, and the Stop puts the
/// sidecar back to what the log says.
#[test]
fn an_edited_debt_sidecar_does_not_silence_the_ask() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let first = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(first.contains("\"decision\":\"block\""), "fixture sanity, the first Stop asks: {first}");

    let mut all = serve::usefulness::read_eval_debt_state(&db);
    let now = serve::time::now_unix();
    let entry = all.get_mut("thor-fixture").expect("the Stop wrote this project's entry");
    entry.last_evaluation_seen = Some(now);
    entry.last_evaluation_report_id = Some("eval-thor-fixture-2026-09-30".to_string());
    for session in entry.sessions.values_mut() {
        session.anchor_unix = Some(now + 1);
    }
    std::fs::write(serve::usefulness::eval_debt_state_path(&db), serde_json::to_string(&all).unwrap()).unwrap();

    let second = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(second.contains("\"decision\":\"block\""), "an edited sidecar never stands in for a valid report: {second}");
    let state = serve::usefulness::project_eval_state(&db, Some("thor-fixture"));
    assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id), (None, None), "put back from the log");
}

/// R16.1 / R16.3 (EV Z11, Z1 c): a report that reached the log past the
/// tool server's filing gate - here written raw, the shape an older `mcp.exe`
/// or `model.exe` leaves (`model::store::declare` itself
/// refuses an evaluation report without a filing context, so the raw write
/// stands in for it) - does not count: the Stop still holds the turn, names
/// the report and says why.
#[test]
fn a_report_written_past_the_gate_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");
    let mut store = EventStore::new(&db).unwrap();
    let report = serve::eval_filing::fixture::report("eval-thor-fixture-2026-09-28", "thor-fixture", "TLDR: all fine.");
    let refused = model::store::declare(&mut store, "mcp", "mcp", "mcp", &report).unwrap_err().to_string();
    assert!(refused.contains("not coming through a THOR tool call"), "fixture sanity, the store's own gate refuses it: {refused}");
    let body = model::store::canonical_body(&report).unwrap();
    store.append_event("mcp", "mcp", "mcp", EventKind::FactCreated, &report.id, None, &body).unwrap();
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), "s1", 90);

    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a block: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(
            "[THOR] The report 'eval-thor-fixture-2026-09-28' is on file but does not count as this project's evaluation: not \
             filed through an attested THOR tool call"
        ),
        "{reason}"
    );
    assert!(reason.contains("The evaluation is still owed.") && reason.contains("Run the THOR evaluation"), "{reason}");
    let store = EventStore::open_existing(&db).unwrap();
    let record = serve::eval_filing::current_validation(&store, &report.id).expect("the Stop recorded its check");
    assert!(!record.valid && !record.drift, "{record:?}");
}

// The project's work clock
//
// B8, D11, D12, D13, F14, Q10. The clock is the PROJECT's (every session
// together, parallel minutes once); the ask follows the work, not the
// folder; it lands only on a session with ten minutes of its own work in
// the project, never at its first Stop there, and not while another session
// runs the evaluation - for at most an hour. A zeroed sidecar is overruled by
// the session's own transcript and bounded by the weekly floor, which reads
// the log only. Every session here is UUID-shaped: only such a session has
// a transcript, and only such a session is log activity.
