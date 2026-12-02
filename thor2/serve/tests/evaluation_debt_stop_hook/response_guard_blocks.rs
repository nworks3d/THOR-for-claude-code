use super::*;

/// A rulebook beside the store whose one rule blocks a long reply that does
/// not open with a TLDR.
pub(crate) fn seed_tldr_rulebook(db: &Path) {
    let rulebook = r#"[
  {"id":"fx-tldr-first",
   "any_of":["fixture-detail"],
   "none_of":["tldr"],
   "min_chars":400,
   "reminder":"open with a TLDR in plain language"}
]"#;
    std::fs::write(db.parent().unwrap().join("guard-response-rulebook.json"), rulebook).unwrap();
}

/// A first-pass (or, with `retry`, a retried) Stop whose reply the rulebook
/// above blocks: long, and no TLDR.
pub(crate) fn long_reply_stop(session_id: &str, cwd: &Path, retry: bool) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": retry,
        "last_assistant_message": format!("done. {}", "fixture-detail ".repeat(60)),
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

/// NEW-1, the ask: a session that is due (not its first Stop, ten minutes of
/// its own) answers long without a TLDR. The Stop holds the turn with the
/// guard's reason AND the evaluation ask with its start note, in one block;
/// the retry of that turn holds nothing.
#[test]
fn a_response_guard_block_carries_the_evaluation_ask() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_tldr_rulebook(&db);
    let s = uuid(60);
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 1);
    let out = run_hook(&db, &long_reply_stop(&s, &fxp, false), &sandbox);
    assert!(is_block(&out), "{out}");
    assert!(out.contains("TLDR"), "the guard is never skipped: {out}");
    assert!(out.contains("Run the THOR evaluation") && out.contains("The evaluation of 'fxp' started"), "the ask rides with it: {out}");
    let retry = run_hook(&db, &long_reply_stop(&s, &fxp, true), &sandbox);
    assert!(!is_block(&retry), "the retry never holds the turn again: {retry}");
    assert_eq!(serve::usefulness::project_eval_state(&db, Some("fxp")).asked_count, 1, "asked once, counted once");
}

/// NEW-1, the count: a fresh session's first Stop is held by the guard (and
/// is free of the ask, Q10) - it is still counted, so the session's next
/// Stop is its second and is asked. the guard's block left the
/// count at zero and the next Stop was "the first" again.
#[test]
fn a_stop_held_by_the_response_guard_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_tldr_rulebook(&db);
    let s = uuid(61);
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 0);
    let first = run_hook(&db, &long_reply_stop(&s, &fxp, false), &sandbox);
    assert!(is_block(&first) && first.contains("TLDR"), "{first}");
    assert!(!first.contains("Run the THOR evaluation"), "the first Stop is free of the ask: {first}");
    assert_eq!(serve::usefulness::project_eval_state(&db, Some("fxp")).sessions[&s].stops, 1, "the held Stop is counted");
    let second = run_hook(&db, &long_reply_stop(&s, &fxp, false), &sandbox);
    assert!(is_block(&second) && second.contains("TLDR") && second.contains("Run the THOR evaluation"), "{second}");
}

// ----------------------------------------------------------------
//
// C3 B2 L86: a short task session was held at its very first Stop by the
// teeth question (rules with no current verdict from THOR's trial), work it
// never touched. That hold now has the evaluation ask's own gates (F14,
// Q10): never a session's first Stop in the project, and only once the
// session has ten minutes of its own work there. And the setup, capture and
// crowding blocks no longer starve the evaluation ask: it rides with them,
// the way it rides with the Response Guard's block.

/// A main session's `SessionStart` in `cwd`: it records where the log stood,
/// the mark the crowding question reads what this session wrote by.
pub(crate) fn session_start_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "SessionStart",
        "session_id": session_id,
        "source": "startup",
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

/// The setup block holds the turn first, and the evaluation ask - with the
/// start note of the evaluation it starts - rides in the same block. The
/// Stop is counted once.
#[test]
fn a_setup_block_carries_the_evaluation_ask() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let mut store = EventStore::new(&db).unwrap();
    declare_setup_note(&mut store);
    drop(store);
    let s = uuid(66);
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 1);

    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out), "{out}");
    let setup = out.find("First session with a new owner").unwrap_or_else(|| panic!("setup is never skipped: {out}"));
    let ask = out.find("Run the THOR evaluation").unwrap_or_else(|| panic!("the ask rides with it: {out}"));
    assert!(setup < ask && out.contains("The evaluation of 'fxp' started"), "setup first, then the ask and its start note: {out}");
    let state = serve::usefulness::project_eval_state(&db, Some("fxp"));
    assert_eq!((state.asked_count, state.sessions[&s].stops), (1, 2), "asked once, the Stop counted once");
    let retry = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&retry), "the retry never holds the turn again: {retry}");
}

/// The capture check (a durable decision the owner stated, not recorded)
/// holds the turn, and the evaluation ask rides in the same block.
#[test]
fn a_capture_block_carries_the_evaluation_ask() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    listed_item(&db, "fxp");
    let s = uuid(67);
    let prompt = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": s,
        "cwd": fxp.to_string_lossy(),
        "prompt": "from now on always run the linter first",
    })
    .to_string();
    run_hook(&db, &prompt, &sandbox);
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 1);

    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out), "{out}");
    let capture = out.find("NEW durable decision").unwrap_or_else(|| panic!("the capture check is never skipped: {out}"));
    let ask = out.find("Run the THOR evaluation").unwrap_or_else(|| panic!("the ask rides with it: {out}"));
    assert!(capture < ask && out.contains("The evaluation of 'fxp' started"), "{out}");
    let state = serve::usefulness::project_eval_state(&db, Some("fxp"));
    assert_eq!((state.asked_count, state.sessions[&s].stops), (1, 2), "asked once, the Stop counted once");
}

/// The crowding question (a fact this session stored onto a full place)
/// holds the turn, and the evaluation ask rides in the same block.
#[test]
fn a_crowding_block_carries_the_evaluation_ask() {
    const DISTINCT: [&str; 5] = [
        "a webhook retry backs off before it gives up entirely",
        "the estimator rounds a quote up to whole cents",
        "a spool label carries the batch it came from",
        "the scheduler skips a printer that is on hold",
        "an invoice number never restarts inside a year",
    ];
    let moment_rule = |id: &str, text: &str| Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Moment(intent::Action::Deploy)],
        severity: None,
        project: Some("fxp".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("{id} turns out not to matter")),
        check: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let mut store = EventStore::new(&db).unwrap();
    for i in 0..model::item::MAX_ITEMS {
        let id = format!("holder-{i}");
        model::store::declare(&mut store, "earlier", "earlier", "t", &moment_rule(&id, DISTINCT[i % DISTINCT.len()])).unwrap();
        serve::teeth::fixture::decide(&mut store, &id);
    }
    drop(store);
    let s = uuid(68);
    run_hook(&db, &session_start_payload(&s, &fxp), &sandbox);
    let mut store = EventStore::open_existing(&db).unwrap();
    let newcomer = moment_rule("newcomer", "a shipment label is printed once and never reprinted silently");
    model::store::declare(&mut store, "mcp", "mcp", "t", &newcomer).unwrap();
    serve::teeth::fixture::decide(&mut store, "newcomer");
    drop(store);
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 1);

    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out), "{out}");
    let crowding = out.find("onto a place that is already full").unwrap_or_else(|| panic!("the crowding question is never skipped: {out}"));
    let ask = out.find("Run the THOR evaluation").unwrap_or_else(|| panic!("the ask rides with it: {out}"));
    assert!(crowding < ask && out.contains("The evaluation of 'fxp' started"), "{out}");
    let state = serve::usefulness::project_eval_state(&db, Some("fxp"));
    assert_eq!((state.asked_count, state.sessions[&s].stops), (1, 2), "asked once, the Stop counted once");
}

// ---------------------------------------------------------------------------
// A notice that does not hold the turn must never wake the model.
// (session 615bdf12): the void notice said "this Stop
// does not hold the turn again" and was delivered with exit 0, yet Claude
// Code ended every Stop by answering it again, 9 times, until it overrode.
// Cause: the notice went out with `hookSpecificOutput.additionalContext`,
// which at Stop "continues the conversation" - a hold in everything but name.
// ---------------------------------------------------------------------------
