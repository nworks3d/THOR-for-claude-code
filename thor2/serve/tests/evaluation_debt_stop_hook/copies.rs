use super::*;

/// The reply a replica connector gives a queued write, word for word.
pub(crate) fn queued_reply(tool: &str, capture: &str) -> String {
    format!(
        "queued for the main machine ({tool}, capture {capture}). This connector is a replica: it never writes to the log \
         directly, so the item does not exist here yet and will not turn up in lookup here. It is applied on the next \
         drain, and the write gate runs there - a refusal shows up in that drain's report, not here."
    )
}

/// A copy of the project `fxp` that is due for its weekly check: the store, the
/// marker (`connector` as given: `None` is a copy whose connector is added in
/// claude.ai and stored nowhere), two turns of work in the transcript.
pub(crate) fn due_copy(sandbox: &Sandbox, connector: Option<&str>, session: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", session, 30, 1);
    let now = serve::time::now_unix();
    serve::attest::fixture::work_in(&transcripts(sandbox), session, &fxp, now - 40 * 60, 10);
    serve::attest::fixture::work_in(&transcripts(sandbox), session, &fxp, now - 20 * 60, 10);
    let marker = thor_core::copy_mode::Marker { connector: connector.map(str::to_string), ..Default::default() };
    thor_core::copy_mode::write_marker(&db, &marker).unwrap();
    (dir, db, fxp)
}

/// The session used a THOR tool earlier: a verdict, queued by the connector.
pub(crate) fn session_used_the_connector(sandbox: &Sandbox, session: &str) {
    serve::attest::fixture::main_transcript(&transcripts(sandbox), session)
        .let_through("toolu_mark", "mcp__claude_ai_Thor__mark", &serde_json::json!({"id": "some-note"}), "x", &queued_reply("mark", "cap-m"))
        .write();
}

pub(crate) fn filing_input(text: &str) -> serde_json::Value {
    serde_json::json!({"id": "eval-fxp-2026-10-26", "kind": "report", "project": "fxp", "tags": ["evaluation-report"], "text": text})
}

/// The report filing, as the session's transcript holds it once the connector
/// has queued it.
pub(crate) fn session_filed_the_report(sandbox: &Sandbox, session: &str, input: &serde_json::Value, capture: &str) {
    let reply = format!(
        "{} This is a weekly-check report: it counts once the main machine has its proof.",
        queued_reply("remember", capture)
    );
    serve::attest::fixture::main_transcript(&transcripts(sandbox), session).let_through("toolu_file", "mcp__claude_ai_Thor__remember", input, "x", &reply).write();
}

/// The proof call a hold hands the session, read the way the session reads it:
/// the arguments of the `remember` it names.
pub(crate) fn proof_call(out: &str) -> serde_json::Value {
    let reason = serde_json::from_str::<serde_json::Value>(out).unwrap()["reason"].as_str().unwrap().to_string();
    let field = |name: &str| reason.lines().find_map(|l| l.strip_prefix(&format!("{name}: "))).unwrap_or_else(|| panic!("{name} in the hold: {reason}")).to_string();
    let unquote = |v: String| v.trim_matches('"').to_string();
    serde_json::json!({
        "id": unquote(field("id")),
        "kind": unquote(field("kind")),
        "project": unquote(field("project")),
        "tags": [unquote(field("tags").trim_start_matches('[').trim_end_matches(']').to_string())],
        "text": field("text"),
    })
}

/// R-copy-1: a copy whose session has the connector's tools - shown by the
/// session's own transcript, no address anywhere - is asked the weekly check at
/// its Stop, with the copy's own instructions, and nothing on the copy's log
/// changes.
#[test]
fn a_copy_stop_asks_the_weekly_check_when_the_session_has_the_connector() {
    let sandbox = Sandbox::new();
    let s = uuid(90);
    let (_dir, db, fxp) = due_copy(&sandbox, None, &s);
    session_used_the_connector(&sandbox, &s);
    let before = EventStore::open_read_only(&db).unwrap().event_kinds().unwrap().len();

    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);

    assert!(is_block(&out), "a due copy whose session has the connector is held: {out}");
    assert!(out.contains("read-only copy of the memory") && out.contains("mcp__thor__remember"), "the copy's own ask: {out}");
    assert!(out.contains("eval-fxp-"), "it names the report id to use: {out}");
    assert!(out.contains("one more call to make"), "it says the proof comes next: {out}");
    let after = EventStore::open_read_only(&db).unwrap().event_kinds().unwrap().len();
    assert_eq!(before, after, "the copy's log is untouched");
}

/// R-copy-2: after the report is filed through the connector, the next Stop
/// hands the session the exact call that sends the proof - once - and the main
/// machine's verifier accepts that proof for the queued report and refuses it
/// for a report whose text differs.
#[test]
fn a_filed_report_is_handed_the_call_that_sends_its_proof_once() {
    let sandbox = Sandbox::new();
    let s = uuid(91);
    let (_dir, db, fxp) = due_copy(&sandbox, None, &s);
    session_used_the_connector(&sandbox, &s);
    assert!(is_block(&run_hook(&db, &stop_payload(&s, &fxp), &sandbox)));

    let input = filing_input("Judged the notes I used; one was stale.");
    session_filed_the_report(&sandbox, &s, &input, "cap-91");
    let out = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out), "the proof is a call the session still has to make: {out}");
    assert!(out.contains("mcp__thor__remember") && out.contains("copy-attestation") && out.contains("id: \\\"eval-attest-cap-91\\\""), "{out}");
    assert!(out.contains("Copy the text character for character"), "{out}");
    assert!(out.contains("sending the proof of the weekly check"), "the owner is told in a plain sentence: {out}");
    assert!(out.contains("systemMessage") && out.contains("proof of this week's memory check"), "and the hook adds its own line for the person: {out}");

    let call = proof_call(&out);
    let att = serve::copy_eval::CopyAttestation::from_text(call["text"].as_str().unwrap()).unwrap();
    assert_eq!((att.session.as_str(), att.tool_use_id.as_str(), att.capture_id.as_str()), (s.as_str(), "toolu_file", "cap-91"));
    assert_eq!(serve::copy_eval::check_attestation_note(call["id"].as_str().unwrap(), call["project"].as_str(), call["text"].as_str().unwrap()), Ok(()));
    let mut queued = thor_core::inbox::InboxOp::new("remember", input.clone());
    queued.capture_id = "cap-91".to_string();
    assert_eq!(serve::copy_eval::verify(&att, &queued), Ok(()));
    let mut forged = thor_core::inbox::InboxOp::new("remember", filing_input("A different text, queued by someone else."));
    forged.capture_id = "cap-91".to_string();
    assert!(serve::copy_eval::verify(&att, &forged).is_err());

    // Held once: the session makes the call, the turn ends, and neither the
    // retry Stop nor a later Stop holds again or asks the same project again.
    serve::attest::fixture::main_transcript(&transcripts(&sandbox), &s)
        .let_through("toolu_proof", "mcp__claude_ai_Thor__remember", &call, "x", &queued_reply("remember", "cap-proof"))
        .write();
    for payload in [retry_stop_payload(&s, &fxp), stop_payload(&s, &fxp)] {
        let again = run_hook(&db, &payload, &sandbox);
        assert!(!is_block(&again), "{again}");
    }
}

/// R-copy-2b: the whole road without a second machine. The real hook hands the
/// call; the call's arguments are queued the way the connector queues them; the
/// real drain code (`copy_eval::absorb` and `settle`, which `sync drain` runs)
/// files the report on a main log, where it counts, with the machine section
/// that says what a copy covers - and the proof note itself is not kept.
#[test]
fn the_proof_the_hook_hands_out_makes_the_queued_report_count_at_the_drain() {
    let sandbox = Sandbox::new();
    let s = uuid(96);
    let (_dir, db, fxp) = due_copy(&sandbox, None, &s);
    session_used_the_connector(&sandbox, &s);
    assert!(is_block(&run_hook(&db, &stop_payload(&s, &fxp), &sandbox)));
    let input = filing_input("Judged the notes I used; one was stale.");
    session_filed_the_report(&sandbox, &s, &input, "cap-96");
    let call = proof_call(&run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox));

    let main_dir = tempfile::tempdir().unwrap();
    let main_db = main_dir.path().join("main.db");
    let mut store = EventStore::new(&main_db).unwrap();
    let mut report = thor_core::inbox::InboxOp::new("remember", input.clone());
    report.capture_id = "cap-96".to_string();
    let proof = thor_core::inbox::InboxOp::new("remember", call.clone());
    let mut pending = serve::copy_eval::Pending::default();
    for op in [&report, &proof] {
        assert!(serve::copy_eval::is_copy_report(op) || serve::copy_eval::is_copy_attestation(op));
        serve::copy_eval::absorb(&mut pending, op, serve::time::now_unix()).unwrap();
    }
    let settled = serve::copy_eval::settle(&mut store, &mut pending, serve::time::now_unix());

    assert_eq!((settled.applied, settled.not_applied), (1, 0), "{:?}", settled.lines);
    assert!(settled.lines.iter().any(|l| l.contains("COUNTS")), "{:?}", settled.lines);
    assert!(serve::eval_filing::newest_valid_evaluation(&store, Some("fxp")).is_some_and(|v| v.report == "eval-fxp-2026-10-26"));
    let item = model::store::show(&store, "eval-fxp-2026-10-26").unwrap();
    assert!(item.text.contains("COPY EVALUATION") && item.text.contains("toolu_file") && item.text.contains("Not computed for a copy evaluation"), "{}", item.text);
    assert!(model::store::show(&store, "eval-attest-cap-96").is_err(), "the proof note is read, not kept");
}

/// A copy whose report proof was handed `days_ago` days ago (`sent`), or whose
/// ask was never proven (`None`), in a project that is due again by the clock.
pub(crate) fn copy_asked_before(sent_days_ago: Option<i64>, n: u32) -> String {
    let sandbox = Sandbox::new();
    let s = uuid(n);
    let (_dir, db, fxp) = due_copy(&sandbox, None, &s);
    session_used_the_connector(&sandbox, &s);
    let now = serve::time::now_unix();
    let mut state = serve::copy_eval::CopyEvalState::default();
    let other = uuid(n + 50);
    state.asks.insert(
        "fxp".to_string(),
        serve::copy_eval::Ask {
            session: other,
            asked_unix: now - 9 * 86400,
            holds: 0,
            sent_unix: sent_days_ago.map(|d| now - d * 86400),
            report: None,
            gave_up: false,
        },
    );
    std::fs::write(serve::copy_eval::state_path(&db), serde_json::to_string(&state).unwrap()).unwrap();
    run_hook(&db, &stop_payload(&s, &fxp), &sandbox)
}

/// Field report a copy asked again one day after its report was
/// sent, while the report was still queued. A proven report holds the next ask
/// off for the weekly rhythm; one never proven is asked as before.
#[test]
fn a_copy_is_not_asked_again_before_the_weekly_rhythm_after_a_proven_report() {
    let two_days = copy_asked_before(Some(2), 60);
    assert!(!is_block(&two_days), "sent 2 days ago, not asked: {two_days}");
    let eight_days = copy_asked_before(Some(8), 61);
    assert!(is_block(&eight_days), "sent 8 days ago, asked again: {eight_days}");
    let never_proven = copy_asked_before(None, 62);
    assert!(is_block(&never_proven), "never proven, asked as before: {never_proven}");
}

/// R-copy-3: a copy with a connector marker is asked even when its session
/// shows no tools yet (the marker is the owner's word that it is wired).
#[test]
fn a_copy_with_a_connector_marker_is_asked_without_a_sign_in_the_transcript() {
    let sandbox = Sandbox::new();
    let s = uuid(92);
    let (_dir, db, fxp) = due_copy(&sandbox, Some("https://mcp.example.invalid"), &s);
    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out) && out.contains("mcp__thor__remember"), "{out}");
}

/// R-copy-3b: a copy with no sign of a connector - nothing wired, and a
/// session that never used or listed a THOR tool (the words in a prompt prove
/// nothing) - stays as it was: nothing held, nothing said.
#[test]
fn a_copy_with_no_sign_of_a_connector_is_never_held_for_the_weekly_check() {
    let sandbox = Sandbox::new();
    let s = uuid(93);
    let (_dir, db, fxp) = due_copy(&sandbox, None, &s);
    serve::attest::fixture::main_transcript(&transcripts(&sandbox), &s)
        .raw(&serde_json::json!({"type": "user", "message": {"role": "user", "content": "please use mcp__thor__remember"}}).to_string())
        .write();
    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&out) && !out.contains("connector") && !out.contains("weekly"), "{out}");
}

/// R-copy-4: the session start of a copy with a connector marker says in one
/// sentence where its writes go; one without keeps the sentence about the main
/// machine.
#[test]
fn a_connected_copy_says_at_session_start_that_writes_go_through_the_queue() {
    let sandbox = Sandbox::new();
    let s = uuid(94);
    let (_dir, db, fxp) = due_copy(&sandbox, Some("http://127.0.0.1:1"), &s);
    let out = run_hook(&db, &session_start_payload(&s, &fxp), &sandbox);
    assert!(out.contains("go through the connector's queue and land on the main machine within the hour"), "{out}");
    let (_dir2, db2, fxp2) = due_copy(&sandbox, None, &uuid(95));
    let out = run_hook(&db2, &session_start_payload(&uuid(95), &fxp2), &sandbox);
    assert!(out.contains("the weekly check runs on the main machine") && !out.contains("connector's queue"), "{out}");
}
