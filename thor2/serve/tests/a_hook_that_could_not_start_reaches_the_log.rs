//! A hook Claude Code could not start (a security product blocking
//! `serve.exe`, a permission) leaves a `hook_non_blocking_error` record in the
//! session's transcript and nothing in THOR. The next Stop that does run reads
//! it and writes it to the log, once, through the real compiled `serve hook`.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;

use std::io::Write as _;
use std::process::Stdio;

use thor_core::event_store::EventStore;

const SESSION: &str = "3f2ac470-767e-4df0-9ef3-2b89ed671524";

fn run_stop(db: &std::path::Path, home: &std::path::Path) {
    let payload = serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": SESSION,
        "stop_hook_active": false,
        "last_assistant_message": "",
    })
    .to_string();
    let mut child = serve_command()
        .arg("--db")
        .arg(db)
        .arg("hook")
        .env("USERPROFILE", home)
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
}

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

    run_stop(&db, home.path());
    run_stop(&db, home.path());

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
    let payload = serde_json::json!({
        "hook_event_name": event,
        "session_id": session,
        "stop_hook_active": false,
        "last_assistant_message": "",
        "source": "startup",
    })
    .to_string();
    let mut child = serve_command()
        .arg("--db")
        .arg(db)
        .arg("hook")
        .env("USERPROFILE", home)
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
}

/// A session whose transcript ends on a failure of THOR's own hook that is a few seconds old: the
/// Stop of that session holds it back (too young to settle). Returns the home folder, the store and
/// the moment (unix seconds) from which a later hook call finds it settled.
fn a_session_ending_on_a_young_failure() -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf, i64) {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join(".claude").join("projects").join("C--Users-someone-dev-demo");
    std::fs::create_dir_all(&project).unwrap();
    // One second old: it settles 8 seconds after its time, which leaves the first hook calls 7
    // seconds to finish before it settles, also on a machine busy with other builds.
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
    let faults = || {
        let store = EventStore::open_existing(&db).unwrap();
        model::store::hook_faults_in(&store.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap()).len()
    };
    assert_eq!(faults(), 0, "held back, not recorded yet");
    (home, dir, db, at + 8)
}

fn wait_until(unix: i64) {
    while serve::time::now_unix() < unix {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn faults_of_session(db: &std::path::Path) -> usize {
    let store = EventStore::open_existing(db).unwrap();
    model::store::hook_faults_in(&store.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap()).len()
}

/// A failure that is the last line of a session that never stops again is found by the start of
/// ANOTHER session, through the real hook binary.
#[test]
fn a_held_back_failure_is_recorded_when_another_session_starts() {
    let (home, _dir, db, settled_at) = a_session_ending_on_a_young_failure();
    run_event(&db, home.path(), "SessionStart", OTHER);
    assert_eq!(faults_of_session(&db), 0, "a start while it is still too young finds nothing");
    wait_until(settled_at);
    run_event(&db, home.path(), "SessionStart", OTHER);
    assert_eq!(faults_of_session(&db), 1, "the start of another session recorded it for the session that never stopped again");
    run_event(&db, home.path(), "SessionStart", OTHER);
    assert_eq!(faults_of_session(&db), 1, "once only");
}

/// The same, found by the Stop of another session.
#[test]
fn a_held_back_failure_is_recorded_at_the_stop_of_another_session() {
    let (home, _dir, db, settled_at) = a_session_ending_on_a_young_failure();
    wait_until(settled_at);
    run_event(&db, home.path(), "Stop", OTHER);
    assert_eq!(faults_of_session(&db), 1, "the Stop of another session recorded it");
}
