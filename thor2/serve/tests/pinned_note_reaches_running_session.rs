//! Proof, against the REAL compiled `serve` binary, that a pinned note changed while a session
//! runs reaches that session at its next typed prompt, once.

mod common;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/prompt_payload.rs"]
mod prompt_payload;
#[path = "common/rules.rs"]
mod rules;

use model::item::{Binding, Item, Severity};
use model::store;
use std::path::Path;
use thor_core::event_store::EventStore;

fn always_rule(id: &str, text: &str) -> Item {
    Item {
        bindings: vec![Binding::Always],
        severity: Some(Severity::Irreversible),
        tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX)],
        ..rules::rule_item(id, text)
    }
}

fn start(db: &Path, cwd: &Path, session: &str) -> String {
    let payload = serde_json::json!({"session_id": session, "hook_event_name": "SessionStart", "source": "startup", "cwd": cwd.to_string_lossy()});
    hook::hook(db).run(payload.to_string()).context_ok()
}

fn prompt(db: &Path, cwd: &Path, session: &str) -> String {
    hook::hook(db).run(prompt_payload::prompt_payload(session, cwd, "please carry on with the work")).context_ok()
}

#[test]
fn a_changed_pinned_note_is_handed_over_once_and_a_removed_one_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let mut events = EventStore::new(&db).unwrap();
    store::declare(&mut events, "s", "l", "a", &always_rule("keep", "keep this stable")).unwrap();
    store::declare(&mut events, "s", "l", "a", &always_rule("edit", "first wording of the edited rule")).unwrap();
    store::declare(&mut events, "s", "l", "a", &always_rule("drop", "a rule that goes away")).unwrap();

    let started = start(&db, work.path(), "s1");
    assert!(started.contains("first wording of the edited rule"), "{started}");
    assert!(prompt(&db, work.path(), "s1").is_empty(), "nothing changed, nothing is said");

    store::revise(&mut events, "s", "l", "a", &always_rule("edit", "first wording of the edited rule"), &always_rule("edit", "second wording of the edited rule")).unwrap();
    store::declare(&mut events, "s", "l", "a", &always_rule("fresh", "a freshly pinned rule")).unwrap();
    store::retract(&mut events, "s", "l", "a", "drop", "the 'drop' rule 'a rule that goes away' is gone for good", None).unwrap();

    let handed = prompt(&db, work.path(), "s1");
    assert!(handed.contains("second wording of the edited rule"), "{handed}");
    assert!(handed.contains("a freshly pinned rule"), "{handed}");
    assert!(handed.contains("no longer applies: drop"), "{handed}");
    assert!(!handed.contains("keep this stable"), "an unchanged note is not repeated: {handed}");
    assert!(prompt(&db, work.path(), "s1").is_empty(), "the prompt after says nothing");

    let other = prompt(&db, work.path(), "s2");
    assert!(!other.contains("second wording"), "a session never recorded is not handed the pins again: {other}");
}
