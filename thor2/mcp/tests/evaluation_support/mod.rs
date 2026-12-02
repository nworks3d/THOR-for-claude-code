//! Fixtures shared by the evaluation end-to-end tests (`evaluation_end_to_end`,
//! `evaluation_stop_end_to_end`): a rule that fired, the evaluation started and a hook failure
//! on record.

#![allow(dead_code)]

use crate::common::*;
use serde_json::{json, Value};

use model::item::{Binding, Item, Kind, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

pub fn note(id: &str) -> Value {
    let mut args = rule(id, "Keep commit subjects under 60 characters.", Some("demo"));
    args["moments"] = json!(["commit"]);
    args
}

pub const REPORT: &str = "eval-demo-2026-09-28";
pub const TLDR: &str = "TLDR: evaluation of demo. Nothing to add.\nTHOR-CHANGE: none";

/// A light rule of demo, decided by THOR's trial (a note), that fired
/// `times` times in `session` - owed a verdict at the next start once it
/// fired 40 times there.
pub fn fired_rule(db: &std::path::Path, id: &str, session: &str, times: usize) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("Run the fixture check {id} before a commit."),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-cmd-{id}") }],
        severity: None,
        project: Some("demo".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture check turns out to be useless".to_string()),
        check: None,
    };
    seed_raw(db, &item);
    let mut store = EventStore::open_existing(db).unwrap();
    serve::teeth::fixture::decide(&mut store, id);
    for i in 0..times {
        serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session(session, i), session, "hook", "2026-09-28T00:00:00Z", &[id.to_string()]);
    }
}

/// The owner types the evaluation command: an evaluation of demo starts.
pub fn start_evaluation(s: &mut Session) -> model::store::EvaluationStart {
    let note = s.prompt("/t-eval");
    assert!(note.contains("The evaluation of 'demo' started at log position"), "{note}");
    s.open_start("demo").expect("the start record is on the log")
}

/// `start_evaluation` for a test that needs the Stop to ASK: an evaluation with
/// nothing on any list and quiet signals is settled by THOR itself and holds no
/// turn, so a hook failure of an earlier session is on record first (a signal
/// that is not quiet keeps the ask).
pub fn start_evaluation_that_is_asked(s: &mut Session) -> model::store::EvaluationStart {
    record_a_hook_failure(s);
    start_evaluation(s)
}

/// A hook failure of an earlier session on the log: a signal that is not quiet.
pub fn record_a_hook_failure(s: &Session) {
    let fault = model::store::HookFault {
        tool_use_id: "toolu-fixture".to_string(),
        hook_event: "SessionStart".to_string(),
        exit_code: 126,
        at: "2026-10-06T22:29:00.231Z".to_string(),
        host_wide: false,
        quick_silent: false,
    };
    let body = json!({ "hook_fault": fault }).to_string();
    let entity = model::store::hook_fault_entity("s-old");
    let mut store = EventStore::new(&s.db).unwrap();
    store.append_event("s-old", "s-old", model::store::ATTESTER_ACTOR, EventKind::GateStoodAside, &entity, None, &body).unwrap();
}
