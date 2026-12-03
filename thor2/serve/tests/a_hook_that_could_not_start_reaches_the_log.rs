//! A hook Claude Code could not start (a security product blocking
//! `serve.exe`, a permission) leaves a `hook_non_blocking_error` record in the
//! session's transcript and nothing in THOR. The next Stop that does run reads
//! it and writes it to the log, once, through the real compiled `serve hook`.

mod common;
#[path = "common/hook.rs"]
mod hook;

use thor_core::event_store::EventStore;

const SESSION: &str = "3f2ac470-767e-4df0-9ef3-2b89ed671524";

#[test]
fn the_stop_hook_writes_a_launch_failure_of_its_session_to_the_log_once() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join(".claude").join("projects").join("C--Users-someone-dev-demo");
    std::fs::create_dir_all(&project).unwrap();
    let failure = serde_json::json!({
        "attachment": {
            "type": "hook_non_blocking_error",
            "hookName": "SessionStart:startup",
            "toolUseID": "toolu-blocked-1",
            "hookEvent": "SessionStart",
            "stderr": "serve.exe: Permission denied",
            "stdout": "",
            "exitCode": 126,
            "command": "\"C:\\Users\\someone\\thor2\\bin\\serve.exe\" --db \"C:\\Users\\someone\\thor2\\thor.db\" hook",
            "durationMs": 1316
        },
        "type": "attachment",
        "timestamp": "2026-10-06T22:29:00.231Z",
        "sessionId": SESSION,
    });
    std::fs::write(project.join(format!("{SESSION}.jsonl")), failure.to_string() + "\n").unwrap();

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    drop(EventStore::new(&db).unwrap());

    run_event(&db, home.path(), "Stop", SESSION);
    run_event(&db, home.path(), "Stop", SESSION);

    let store = EventStore::open_existing(&db).unwrap();
    let events = store.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap();
    let faults = model::store::hook_faults_in(&events);
    assert_eq!(faults.len(), 1, "recorded once, not once per Stop: {faults:?}");
    assert_eq!((faults[0].hook_event.as_str(), faults[0].exit_code), ("SessionStart", 126));
    assert_eq!(faults[0].tool_use_id, "toolu-blocked-1");
    // The record sits on an id no item has; the log must still verify.
    let all = store.get_all_events().unwrap();
    assert!(thor_core::auditor::verify_chain_integrity(&all).is_ok());
    assert!(thor_core::auditor::DifferentialAuditor::verify_consistency(&all).is_ok());
}

const OTHER: &str = "5e1f0c3a-0000-4000-8000-00000000f00d";

/// Run one hook call of `event` for `session` through the real binary.
fn run_event(db: &std::path::Path, home: &std::path::Path, event: &str, session: &str) {
    run_event_at(db, home, event, session, 0);
}

/// `run_event` with the clock a failure is judged settled by moved forward `advance_secs` seconds
/// (`serve::attest::TEST_SETTLE_ADVANCE_ENV`): no test waits for the real settle time.
fn run_event_at(db: &std::path::Path, home: &std::path::Path, event: &str, session: &str, advance_secs: i64) {
    let payload = serde_json::json!({
        "hook_event_name": event,
        "session_id": session,
        "stop_hook_active": false,
        "last_assistant_message": "",
        "source": "startup",
    });
    let ran = hook::hook(db).home(home).configure(|cmd| {
        cmd.env(serve::attest::TEST_SETTLE_ADVANCE_ENV, advance_secs.to_string());
    }).run(payload);
    assert!(ran.status.success(), "the hook must always exit 0");
}

/// Seconds after its own time that a failure of the last line of a session settles.
const SETTLES_AFTER_SECS: i64 = 8;

/// How many times a scenario is built again when the machine was too busy for its first calls
/// to run while the failure was still young.
const ATTEMPTS: usize = 5;

/// A session whose transcript ends on a failure of THOR's own hook that is a second old: the Stop of
/// that session holds it back (too young to settle). `while_young` runs right after, and what it
/// returns is handed back with the home folder and the store; a later hook call run with
/// `SETTLES_AFTER_SECS` of advance (`run_event_at`) finds the failure settled. The scenario counts
/// only when the real clock was still before that moment after `while_young`, so a busy machine
/// builds it again instead of failing.
fn a_session_ending_on_a_young_failure<T>(
    while_young: impl Fn(&std::path::Path, &std::path::Path) -> T,
) -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf, T) {
    for _ in 0..ATTEMPTS {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join(".claude").join("projects").join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let at = serve::time::now_unix() - 1;
        let failure = serde_json::json!({
            "attachment": {
                "type": "hook_non_blocking_error",
                "hookName": "Stop",
                "toolUseID": "toolu-last-1",
                "hookEvent": "Stop",
                "stderr": "serve.exe: Permission denied",
                "stdout": "",
                "exitCode": 126,
                "command": "\"C:\\Users\\someone\\thor2\\bin\\serve.exe\" --db \"C:\\Users\\someone\\thor2\\thor.db\" hook",
                "durationMs": 1316
            },
            "type": "attachment",
            "timestamp": serve::time::iso8601_from_unix(at),
            "sessionId": SESSION,
        });
        std::fs::write(project.join(format!("{SESSION}.jsonl")), failure.to_string() + "\n").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        drop(EventStore::new(&db).unwrap());
        // The session's own Stop: the failure is too young to settle and is held back.
        run_event(&db, home.path(), "Stop", SESSION);
        let held_back = faults_of_session(&db);
        let seen = while_young(home.path(), &db);
        let settled_at = at + SETTLES_AFTER_SECS;
        if serve::time::now_unix() < settled_at {
            assert_eq!(held_back, 0, "held back, not recorded yet");
            return (home, dir, db, seen);
        }
    }
    panic!("the machine was too busy to run two hook calls within {SETTLES_AFTER_SECS} seconds, {ATTEMPTS} times in a row");
}

fn faults_of_session(db: &std::path::Path) -> usize {
    let store = EventStore::open_existing(db).unwrap();
    model::store::hook_faults_in(&store.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap()).len()
}

/// A failure that is the last line of a session that never stops again is found by the start of
/// ANOTHER session, through the real hook binary.
#[test]
fn a_held_back_failure_is_recorded_when_another_session_starts() {
    let (home, _dir, db, found_while_young) = a_session_ending_on_a_young_failure(|home, db| {
        run_event(db, home, "SessionStart", OTHER);
        faults_of_session(db)
    });
    assert_eq!(found_while_young, 0, "a start while it is still too young finds nothing");
    run_event_at(&db, home.path(), "SessionStart", OTHER, SETTLES_AFTER_SECS);
    assert_eq!(faults_of_session(&db), 1, "the start of another session recorded it for the session that never stopped again");
    run_event(&db, home.path(), "SessionStart", OTHER);
    assert_eq!(faults_of_session(&db), 1, "once only");
}

/// The same, found by the Stop of another session.
#[test]
fn a_held_back_failure_is_recorded_at_the_stop_of_another_session() {
    let (home, _dir, db, ()) = a_session_ending_on_a_young_failure(|_, _| ());
    run_event_at(&db, home.path(), "Stop", OTHER, SETTLES_AFTER_SECS);
    assert_eq!(faults_of_session(&db), 1, "the Stop of another session recorded it");
}
