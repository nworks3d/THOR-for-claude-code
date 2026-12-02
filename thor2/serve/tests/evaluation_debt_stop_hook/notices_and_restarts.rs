use super::*;

/// A Stop answer that carries text for the model: it makes Claude Code start
/// another model turn, so it is a hold whatever its exit code says.
pub(crate) fn wakes_the_model(out: &str) -> bool {
    out.contains("additionalContext") || out.contains("\"decision\"")
}

/// The notice reached the owner as a plain system message.
pub(crate) fn system_message(out: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(out).unwrap_or_else(|e| panic!("not JSON: {out:?}: {e}"));
    v["systemMessage"].as_str().unwrap_or_else(|| panic!("no systemMessage: {out}")).to_string()
}

/// `s` has an evaluation of `fxp` that was started by the first Stop and then
/// closed as void by a side door, with the session doing nothing since.
pub(crate) fn voided_start_without_new_work(db: &Path, sandbox: &Sandbox, fxp: &Path, s: &str) -> String {
    drop(EventStore::new(db).unwrap());
    seed_session_work(db, Some("fxp"), s, 90);
    let first = run_hook(db, &stop_payload(s, fxp), sandbox);
    assert!(is_block(&first), "{first}");
    let mut store = EventStore::new(db).unwrap();
    let open = model::store::open_evaluation_start(&store, s, "fxp").expect("the ask started one");
    served_in(&mut store, "fxp", "fixture", 0);
    let outside = model::store::FrozenVoid { id: "fx-active-fxp".to_string(), seq: 1, door: "an attested THOR call of another session".to_string() };
    serve::eval_session::void(&mut store, &open, &outside).expect("void");
    open.id
}

/// THE FIELD CASE: a voided start, the session did nothing new, the same
/// Stop arrives again and again. The notice is shown once, as a system
/// message, never as something the model has to answer; the Stops after it
/// say nothing. And the next turn's first Stop still starts the fresh
/// evaluation the notice promised.
#[test]
fn a_void_notice_is_shown_once_and_never_wakes_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(70);
    let voided = voided_start_without_new_work(&db, &sandbox, &fxp, &s);

    let first = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!wakes_the_model(&first), "a notice that does not hold the turn must not wake the model: {first}");
    assert!(system_message(&first).contains(&format!("('{voided}') was closed as void")), "{first}");
    for round in 0..4 {
        let again = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
        assert!(!wakes_the_model(&again), "round {round}: {again}");
        assert!(!again.contains("closed as void"), "round {round}: the notice is shown once, not on every Stop: {again}");
    }

    // The next turn's first Stop (no stop_hook_active) starts the fresh one.
    let next_turn = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&next_turn) && next_turn.contains("[THOR] The evaluation of 'fxp' started"), "{next_turn}");
    let store = EventStore::new(&db).unwrap();
    let fresh = model::store::open_evaluation_start(&store, &s, "fxp").expect("a fresh evaluation is open");
    assert_ne!(fresh.id, voided);
}

/// The same, while another session's evaluation of the project is active:
/// one line saying who runs it, as a system message, once - never a hold.
#[test]
fn a_running_elsewhere_notice_after_a_void_is_one_line_and_never_wakes_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let (s, other) = (uuid(71), uuid(72));
    let voided = voided_start_without_new_work(&db, &sandbox, &fxp, &s);
    {
        // The other session's evaluation is open and it was active a moment
        // ago; this session then does something, so its Stop looks again.
        let mut store = EventStore::new(&db).unwrap();
        serve::attest::fixture::quiet_start_at(&mut store, &other, "fxp", serve::time::now_unix() - 40 * 60);
        let at = serve::time::iso8601_from_unix(serve::time::now_unix());
        serve::mark::record_useful(&mut store, &other, "mcp", "mcp", &at, "fx-active-fxp", None).unwrap();
        served_in(&mut store, "fxp", &s, 0);
    }
    let first = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!wakes_the_model(&first), "{first}");
    let line = system_message(&first);
    assert!(line.contains(&format!("('{voided}') was closed as void")) && line.contains(&format!("running in session {other}")), "{line}");
    for round in 0..3 {
        let again = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
        assert!(!wakes_the_model(&again) && !again.contains("closed as void"), "round {round}: {again}");
    }
}

/// An evaluation still open and unfiled, nothing done since the last hold:
/// the line says so, and says it as a system message only.
#[test]
fn the_report_still_owed_line_never_wakes_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(73);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);
    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first), "{first}");
    let retry = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!wakes_the_model(&retry), "{retry}");
    assert!(system_message(&retry).contains("is still open and its report is not filed"), "{retry}");
}

/// Claude Code overrides a Stop hook after 9 blocks in a row. A session that
/// does something between every Stop is held again at most `REHOLD_MAX`
/// times: the first hold and the re-holds together stay well under 9.
#[test]
fn a_held_turn_is_held_again_at_most_four_times() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(74);
    drop(EventStore::new(&db).unwrap());
    seed_session_work(&db, Some("fxp"), &s, 90);
    let first = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&first), "{first}");
    let mut blocks = 1;
    for _ in 0..9 {
        {
            let mut store = EventStore::new(&db).unwrap();
            served_in(&mut store, "fxp", &s, 0);
        }
        let out = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
        if is_block(&out) {
            blocks += 1;
        } else {
            assert!(!wakes_the_model(&out), "{out}");
        }
    }
    assert_eq!(blocks, 5, "the first hold plus four re-holds, never more");
}

/// FIELD TEST 13, D2: after a filing of THIS session was refused as version
/// skew, the Stop must not start a fresh evaluation and hold the turn for it
/// (the second report would be dead the same way, and the hold left no other
/// way out). It says one plain line instead, until the session's transcript
/// shows it started again - then it is asked normally.
#[test]
fn after_a_skew_refusal_the_stop_says_restart_and_does_not_hold_until_the_session_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");
    let session = uuid(7);
    let mut store = EventStore::new(&db).unwrap();
    let report = serve::eval_filing::fixture::report("eval-thor-fixture-2026-10-08", "thor-fixture", "TLDR: all fine.");
    let body = model::store::canonical_body(&report).unwrap();
    let filing = store.append_event(&session, &session, "mcp", EventKind::FactCreated, &report.id, None, &body).unwrap();
    let filed_at = serve::time::iso8601_from_unix(serve::time::now_unix() - 600);
    let skew = model::store::EvaluationValidation {
        valid: false,
        why: format!("{}: its machine section was rendered by format 5, this checker reads format 7 - restart Claude", model::store::SKEW_WHY),
        drift: false,
        report: report.id.clone(),
        report_seq: filing.seq,
        project: Some("thor-fixture".to_string()),
        session: session.clone(),
        agent: None,
        started_seq: None,
        filed_seq: None,
        filed_at: Some(filed_at.clone()),
        machine_sha256: None,
        verdicts: model::store::VerdictShares::default(),
        carry: Vec::new(),
    };
    let record = serde_json::to_string(&skew).unwrap();
    store.append_event(&session, &session, model::store::EVAL_VALIDATOR_ACTOR, EventKind::GateStoodAside, &report.id, None, &record).unwrap();
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), &session, 90);
    let transcript = transcripts(&sandbox).join("C--fixture").join(format!("{session}.jsonl"));
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    let line = |name: &str, at: String| {
        serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": name, "hookEvent": "SessionStart", "exitCode": 0},
            "timestamp": at,
            "sessionId": session,
        })
        .to_string()
    };
    std::fs::write(&transcript, line("SessionStart:startup", serve::time::iso8601_from_unix(serve::time::now_unix() - 7200)) + "\n").unwrap();

    let out = run_hook(&db, &stop_payload(&session, &project_dir), &sandbox);
    assert!(!is_block(&out), "no hold while the tool server is the old build: {out}");
    assert!(out.contains("Restart Claude; the evaluation is asked again after the restart"), "{out}");
    let store = EventStore::open_existing(&db).unwrap();
    assert!(model::store::evaluation_starts_of_session(&store, &session).is_empty(), "no fresh evaluation was started");
    drop(store);

    // The session starts again (Claude restarted, same session id): asked normally.
    let mut file = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
    writeln!(file, "{}", line("SessionStart:resume", serve::time::iso8601_from_unix(serve::time::now_unix() - 60))).unwrap();
    drop(file);
    let out = run_hook(&db, &stop_payload(&session, &project_dir), &sandbox);
    assert!(is_block(&out), "after the restart the ask holds the turn as usual: {out}");
    assert!(out.contains("the report 'eval-thor-fixture-2026-10-08'") || out.contains("eval-thor-fixture-2026-10-08"), "{out}");
}

/// FIELD TEST 14, H1: a session whose last start is older than the installed
/// tool server (`mcp` beside the checker) is told to restart, in one line,
/// before any dead report exists - and is not asked nor held. A session that
/// started after the install is asked as usual. The checker is a copy of the
/// real binary in a folder of its own, beside a fake `mcp` of a chosen age.
#[test]
fn a_session_older_than_the_installed_tool_server_is_told_to_restart_and_a_fresh_one_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let serve_copy = bin.join(format!("serve{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_serve"), &serve_copy).unwrap();
    let mcp = bin.join(format!("mcp{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&mcp, b"fake tool server").unwrap();
    let now = serve::time::now_unix();
    let installed = now - 3600;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&mcp)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(installed as u64))
        .unwrap();
    let run = |payload: &str| {
        let mut cmd = Command::new(&serve_copy);
        cmd.arg("--db").arg(&db).arg("hook").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        sandbox.apply(&mut cmd);
        let mut child = cmd.spawn().expect("spawn the serve copy");
        let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
        let out = child.wait_with_output().expect("wait serve");
        String::from_utf8(out.stdout).unwrap()
    };
    drop(EventStore::new(&db).unwrap());
    let start_line = |session: &str, at: i64| {
        serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": "SessionStart:startup", "hookEvent": "SessionStart", "exitCode": 0},
            "timestamp": serve::time::iso8601_from_unix(at),
            "sessionId": session,
        })
        .to_string()
    };
    let write_transcript = |session: &str, at: i64| {
        let path = transcripts(&sandbox).join("C--fixture").join(format!("{session}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, start_line(session, at) + "\n").unwrap();
    };

    // Started two hours ago, the tool server was replaced an hour ago.
    let old = uuid(81);
    write_transcript(&old, now - 7200);
    seed_session_work(&db, Some("thor-fixture"), &old, 90);
    let out = run(&stop_payload(&old, &project_dir));
    assert!(!is_block(&out), "no ask and no hold for a stale tool server: {out}");
    assert!(out.contains("Restart Claude; the evaluation is asked again after the restart"), "{out}");
    let store = EventStore::open_existing(&db).unwrap();
    assert!(model::store::evaluation_starts_of_session(&store, &old).is_empty(), "no evaluation was started");
    drop(store);

    // Started after the install: asked and held as usual.
    let fresh = uuid(82);
    write_transcript(&fresh, now - 600);
    seed_session_work(&db, Some("thor-fixture"), &fresh, 90);
    let out = run(&stop_payload(&fresh, &project_dir));
    assert!(is_block(&out), "a session started after the install is held normally: {out}");

    // The tool server is replaced while that evaluation is open: the retry of
    // the held turn is no longer held, it is told to restart.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&mcp)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(now as u64))
        .unwrap();
    {
        let mut store = EventStore::new(&db).unwrap();
        served_in(&mut store, "thor-fixture", &fresh, 0);
    }
    let out = run(&retry_stop_payload(&fresh, &project_dir));
    assert!(!is_block(&out), "an open evaluation is not held for once the tool server is older: {out}");
    assert!(out.contains("Restart Claude; the evaluation is asked again after the restart"), "{out}");

    // The line is said ONCE per session: the next retries of the held turn (and
    // the next turn's first Stop) stay quiet about it.
    for _ in 0..2 {
        {
            let mut store = EventStore::new(&db).unwrap();
            served_in(&mut store, "thor-fixture", &fresh, 0);
        }
        let out = run(&retry_stop_payload(&fresh, &project_dir));
        assert!(!out.contains("Restart Claude"), "said once per session, not on every Stop: {out}");
        assert!(!is_block(&out), "{out}");
    }
    let out = run(&stop_payload(&fresh, &project_dir));
    assert!(!out.contains("Restart Claude"), "a new turn's first Stop does not repeat it either: {out}");

    // The typed command starts nothing in a stale session: it says why.
    let typed = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": old,
        "cwd": project_dir.to_string_lossy(),
        "prompt": "/thor-eval",
    })
    .to_string();
    let out = run(&typed);
    assert!(out.contains("No evaluation was started in this session"), "{out}");
    assert!(out.contains("Restart Claude"), "{out}");
    let store = EventStore::open_existing(&db).unwrap();
    assert!(model::store::evaluation_starts_of_session(&store, &old).is_empty(), "the command started nothing");
}

// ------------------------------------------------- the weekly check on a copy
//
// A read-only copy in a session that has the replica connector's tools asks the
// weekly check again (`serve::copy_eval`): it holds the turn with a
// copy-specific ask, and at the next Stop hands the session the one call that
// sends the proof of the filing it read in its own transcript. The connector's
// address is stored nowhere on such a machine (a connector added in claude.ai),
// so the session's own transcript is the evidence. These run the real hook.
