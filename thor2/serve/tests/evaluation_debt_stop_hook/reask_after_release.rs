use super::*;

// A turn held for the open evaluation is released once when nothing was done since
// the hold, with the promise "the next turn's first Stop asks for it again". The next
// turn may begin with a background-task notification, and its Stop may have no
// upkeep time left (the budget is 5 s); the evaluation ask is never one of the
// steps the budget cuts, so the promise holds.

/// A Stop of the next turn run with an upkeep budget that is already spent.
fn run_with_spent_budget(db: &Path, payload: &str, sandbox: &Sandbox) -> String {
    hook::hook_program(isolated_serve(), db)
        .configure(|cmd| {
            sandbox.apply(cmd);
            cmd.env(serve::stop_budget::TEST_LIMIT_ENV, "0");
        })
        .run(payload)
        .stdout_clean()
}

/// The transcript line that starts a turn: a typed prompt, or the text of a
/// background-task notification (a user line the owner did not type).
fn turn_start_line(session: &str, text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "message": {"role": "user", "content": text},
        "timestamp": serve::time::iso8601_from_unix(serve::time::now_unix()),
        "sessionId": session,
    })
    .to_string()
}

/// Hold, text-only answer, released; then a next turn that `starts_with` begins:
/// its first Stop must hold for the open evaluation although its budget is spent.
fn reask_after_a_release(seed: u32, starts_with: &str) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(seed);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);

    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first), "{first}");
    let store = EventStore::new(&db).unwrap();
    let open = model::store::open_evaluation_start(&store, &s, "fxp").expect("the first Stop started an evaluation");
    drop(store);

    // The session answered with text only: released once, with the promise.
    let retry = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&retry), "nothing was done since the hold: {retry}");
    assert!(retry.contains("the next turn's first Stop asks for it again"), "{retry}");

    // The next turn starts (a task notification or a typed prompt) and its Stop
    // has no upkeep time left.
    let transcript = transcripts(&sandbox).join("C--fixture").join(format!("{s}.jsonl"));
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(&transcript, turn_start_line(&s, starts_with) + "\n").unwrap();
    let next = run_with_spent_budget(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&next), "the promise holds: the next turn's first Stop asks again: {next}");
    assert!(next.contains("evaluation of 'fxp' is still open"), "it is the open evaluation: {next}");
    let store = EventStore::new(&db).unwrap();
    assert_eq!(model::store::open_evaluation_start(&store, &s, "fxp").map(|o| o.id), Some(open.id), "no second evaluation was started");
}

#[test]
fn the_next_turn_started_by_a_task_notification_is_asked_again_even_with_no_budget_left() {
    reask_after_a_release(201, "<task-notification><task-id>b1</task-id><status>completed</status></task-notification>");
}

#[test]
fn the_next_turn_started_by_an_owner_prompt_is_asked_again_even_with_no_budget_left() {
    reask_after_a_release(202, "waarom doe je niet wat thor vraagt?");
}
