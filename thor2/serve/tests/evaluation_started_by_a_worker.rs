//! A Stop that finds the evaluation due does not start it: a program of its own does, so the Stop
//! never waits on the readings, the start record and the pass over the old rules. End to end
//! through the real compiled `serve hook` binary, which starts the real `serve decide-evaluation`.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use model::item::{Binding, Item, Kind, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

struct Sandbox {
    home: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self { home: tempfile::tempdir().unwrap() }
    }

    fn project_dir(&self, project: &str) -> PathBuf {
        let dir = self.home.path().join("checkouts").join(project);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".thor-project"), format!("{project}\n")).unwrap();
        dir
    }
}

fn run_hook(db: &Path, args: &[&str], payload: serde_json::Value, sandbox: &Sandbox) -> String {
    let mut cmd = serve_command();
    cmd.arg("--db").arg(db).arg("hook").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.env("HOME", sandbox.home.path()).env("USERPROFILE", sandbox.home.path());
    cmd.env_remove(serve::eval_worker::PREPARE_ENV);
    let mut child = cmd.spawn().expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.to_string().as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
    String::from_utf8(out.stdout).unwrap()
}

fn stop(session: &str, cwd: &Path) -> serde_json::Value {
    serde_json::json!({
        "hook_event_name": "Stop", "session_id": session, "stop_hook_active": false,
        "last_assistant_message": "", "cwd": cwd.to_string_lossy(),
    })
}

/// One old rule of `project` that fired often enough to be owed a verdict.
fn fired_rule(store: &mut EventStore, project: &str, session: &str) {
    let item = Item {
        id: "seen-here".to_string(),
        kind: Kind::Rule,
        text: "Restart the print queue before swapping a spool.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "fixture-command".to_string() }],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture rule turns out to be wrong".to_string()),
        check: None,
    };
    model::store::declare(store, "fixture", "fixture", "fixture", &item).unwrap();
    for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
        serve::deliver::record_delivery_with_trigger(
            store,
            &serve::deliver::nth_session(session, i),
            session,
            serve::usefulness::ASSISTANT_DELIVERY_ACTOR,
            "2026-09-26T00:00:00Z",
            &["seen-here".to_string()],
            Some("git push origin main"),
        );
    }
}

/// An hour and a half of work by `session` in `project`, no report yet, a Stop behind it: due.
fn make_the_evaluation_due(db: &Path, project: &str, session: &str) {
    let mut all = serve::usefulness::read_eval_debt_state(db);
    let mut entry = all.get(project).cloned().unwrap_or_default();
    let now = serve::time::now_unix();
    let work = serve::usefulness::SessionWorkState {
        anchor_unix: Some(now - 90 * 60),
        accrued_secs: 90 * 60,
        last_event_unix: Some(now),
        edits_since_test: 0,
        compacted_since_anchor: false,
        stops: 1,
    };
    entry.sessions.insert(session.to_string(), work.clone());
    entry.work = serve::usefulness::SessionWorkState { stops: 0, ..work };
    all.insert(project.to_string(), entry);
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

fn starts_created(db: &Path) -> usize {
    EventStore::open_existing(db)
        .unwrap()
        .get_all_events()
        .unwrap()
        .into_iter()
        .filter(|e| e.entity_id.starts_with(model::store::EVALUATION_START_PREFIX) && e.kind == EventKind::FactCreated)
        .count()
}

fn due_store(sandbox: &Sandbox) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let cwd = sandbox.project_dir("proj");
    {
        let mut store = EventStore::new(&db).unwrap();
        fired_rule(&mut store, "proj", "s1");
    }
    make_the_evaluation_due(&db, "proj", "s1");
    (dir, db, cwd)
}

/// THE STOP DOES NOT WAIT: the first Stop answers with one plain line, a program starts the
/// evaluation and decides it, and the next Stop shows the note with the lists it froze.
#[test]
fn the_stop_holds_with_one_line_and_the_worker_starts_the_evaluation() {
    let sandbox = Sandbox::new();
    let (_dir, db, cwd) = due_store(&sandbox);

    let out = run_hook(&db, &[], stop("s1", &cwd), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("preparing it in a background program"), "{reason}");
    assert!(!reason.contains("started at log position"), "the first Stop shows no note: {reason}");

    // The worker writes the start and takes its marker away (a counted wait, not an open one).
    let marker = thor_core::sidecar::beside(&db, serve::eval_worker::MARKER_FILE);
    let mut finished = false;
    for _ in 0..600 {
        if starts_created(&db) == 1 && !marker.exists() {
            finished = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(finished, "the worker started the evaluation and finished");

    let store = EventStore::open_existing(&db).unwrap();
    let start = model::store::open_evaluation_start(&store, "s1", "proj").expect("the evaluation is open");
    assert!(start.frozen.decided(), "the worker decided it");
    assert_eq!(start.frozen.started_by, "stop-ask");
    assert_eq!(start.frozen.judgement, vec!["seen-here".to_string()]);

    // The next Stop shows the finished note.
    let again = run_hook(&db, &[], stop("s1", &cwd), &sandbox);
    let v: serde_json::Value = serde_json::from_str(&again).unwrap();
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains(&format!("started at log position {}", start.frozen.started_seq)), "{reason}");
    assert!(reason.contains("mcp__thor__mark(id: \"seen-here\")"), "{reason}");
    assert_eq!(starts_created(&db), 1, "and it started nothing more");
}

/// A probe starts nothing: no worker, no marker, no start record, no hold.
#[test]
fn a_probe_starts_no_worker() {
    let sandbox = Sandbox::new();
    let (_dir, db, cwd) = due_store(&sandbox);
    let out = run_hook(&db, &["--no-record"], stop("s1", &cwd), &sandbox);
    assert!(!out.contains("preparing it in a background program"), "{out}");
    assert!(!thor_core::sidecar::beside(&db, serve::eval_worker::MARKER_FILE).exists());
    // A worker would be spawned detached, so give it a bounded window to show up.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while starts_created(&db) == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(starts_created(&db), 0);
}
