use super::*;

/// A session that typed ONE prompt and has done nothing since but read.
pub(crate) fn read_only_first_turn(sandbox: &Sandbox, session: &str) -> serve::attest::fixture::Transcript {
    let line = |value: serde_json::Value| value.to_string();
    let mut transcript = serve::attest::fixture::main_transcript(&transcripts(sandbox), session);
    transcript
        .raw(&line(serde_json::json!({"type": "user", "message": {"role": "user", "content": "run the routine in routine.md"}})))
        .raw(&line(serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "routine.md"}}]}})))
        .write();
    transcript
}

/// a due session that typed ONE prompt and has
/// only read files since (a long routine being read for the first time) is not
/// asked yet - the ask comes at its next Stop, once anything but reading was
/// done.
#[test]
fn a_new_ask_waits_while_the_first_turn_only_reads_files() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_project_clock(&db, "fxp", 90);
    let s = uuid(97);
    seed_own_work(&db, "fxp", &s, 30, 1);
    let mut transcript = read_only_first_turn(&sandbox, &s);
    let waiting = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&waiting), "the first turn only read: {waiting}");

    transcript
        .raw(
            &serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": "t2", "name": "Bash", "input": {"command": "cargo test"}}]}})
            .to_string(),
        )
        .write();
    let asked = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&asked), "it did more than read: {asked}");
}

/// An evaluation the session already opened is never deferred by the same
/// rule: its hold stays on every turn end until the report counts.
#[test]
fn an_evaluation_the_session_opened_is_asked_even_while_it_only_reads() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(98);
    listed_item(&db, "fxp");
    {
        let mut store = EventStore::new(&db).unwrap();
        serve::attest::fixture::quiet_start_at(&mut store, &s, "fxp", serve::time::now_unix() - 5 * 60);
    }
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s, 30, 1);
    read_only_first_turn(&sandbox, &s);
    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out), "{out}");
}

/// A session whose tool server is an older BUILD than the installed one but
/// recorded the same machine-section renderer and filing format is asked and held as
/// usual - its report counts - with ONE line of information instead of "restart". A
/// session that recorded another format (or nothing) keeps the strict line and no ask.
#[test]
fn an_older_build_with_the_same_report_formats_is_asked_normally_with_one_line_of_information() {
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
    std::fs::OpenOptions::new()
        .write(true)
        .open(&mcp)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs((now - 3600) as u64))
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
    let write_transcript = |session: &str| {
        let path = transcripts(&sandbox).join("C--fixture").join(format!("{session}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let line = serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": "SessionStart:startup", "hookEvent": "SessionStart", "exitCode": 0},
            "timestamp": serve::time::iso8601_from_unix(now - 7200),
            "sessionId": session,
        });
        std::fs::write(&path, format!("{line}\n")).unwrap();
    };

    // Another filing format: strict, no ask.
    let other = uuid(92);
    write_transcript(&other);
    seed_session_work(&db, Some("thor-fixture"), &other, 90);
    serve::eval_filing::note_tool_server_build(&db, &other, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV + 1);
    let out = run(&stop_payload(&other, &project_dir));
    assert!(!is_block(&out) && out.contains("would not count"), "{out}");

    // The same formats: asked and held, with the information line riding along.
    let same = uuid(91);
    write_transcript(&same);
    seed_session_work(&db, Some("thor-fixture"), &same, 90);
    serve::eval_filing::note_tool_server_build(&db, &same, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    let out = run(&stop_payload(&same, &project_dir));
    assert!(is_block(&out), "a report from this build counts, so the evaluation is asked: {out}");
    assert!(out.contains("For your information") && out.contains("a report filed now counts"), "{out}");
    assert!(!out.contains("would not count"), "{out}");
}

/// AN EVALUATION WITH NOTHING ON ANY LIST IS SETTLED BY THOR: no hold and no
/// ask, one plain line, a report that counts, and the next ask only when the
/// project is due again.
#[test]
fn an_empty_evaluation_is_settled_by_thor_without_a_hold() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s = uuid(41);
    drop(EventStore::new(&db).unwrap());
    seed_session_work_bare(&db, Some("fxp"), &s, 90, 0, false);
    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&out), "nothing was on any list, so no turn is held: {out}");
    assert!(out.contains("THOR filed its report itself"), "{out}");
    {
        let store = EventStore::new(&db).unwrap();
        let valid = model::store::newest_valid_evaluation(&store, Some("fxp")).expect("the report counts");
        assert!(valid.report.starts_with("eval-fxp-"), "{valid:?}");
        assert!(model::store::open_evaluation_start(&store, &s, "fxp").is_none(), "its evaluation is closed");
        let events = store.get_events_by_entity(&valid.report).unwrap();
        assert!(events.iter().any(|e| e.kind == EventKind::FactCreated && e.actor == model::store::EVAL_MACHINE_ACTOR), "written by THOR itself");
    }
    let next = run_hook(&db, &retry_stop_payload(&s, &fxp), &sandbox);
    assert!(!is_block(&next), "quiet until the project is due again: {next}");
}

/// A backlog of owed verdicts keeps no project on the daily rhythm. Notes are shown every day
/// and an evaluation lists at most fifteen, so that backlog never empties and the "daily while
/// something is wrong" check would never go back to weekly. Two
/// days after a report that counts, with owed verdicts shown again since, a Max plan is NOT asked.
#[test]
fn a_backlog_of_verdicts_alone_keeps_max_on_weekly() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let project_dir = sandbox.project_dir("thor-fixture");

    let mut store = EventStore::new(&db).unwrap();
    let owed = declare_owed_items(&mut store, OWED_CONTEXT_COUNT, Some("thor-fixture"));
    drop(store);
    serve::plan::write(&db, serve::plan::Plan::Max, serve::plan::PlanSource::Confirmed).unwrap();
    seed_valid_report(&db, "thor-fixture", serve::time::now_unix() - 2 * 86400, "eval-thor-fixture-covering");
    let mut store = EventStore::open_existing(&db).unwrap();
    for id in &owed {
        serve::deliver::record_delivery_with_trigger(&mut store, "after-report", "fixture", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-11-10T00:00:00Z", std::slice::from_ref(id), Some("git push origin main"));
    }
    drop(store);
    seed_session_work(&db, Some("thor-fixture"), "s1", 61);
    let out = run_hook(&db, &stop_payload("s1", &project_dir), &sandbox);
    assert!(!out.contains("\"block\""), "owed verdicts alone must not bring the daily check: {out}");
}
