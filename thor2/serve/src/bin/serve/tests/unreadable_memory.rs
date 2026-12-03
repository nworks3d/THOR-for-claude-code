//! An unreadable memory log is said and refused, never "nothing there": the guard refuses the
//! call, session start and a prompt say once that the memory could not be read, and no note is
//! shown as if the memory were empty.

use super::*;
use model::item::{Binding, Item, Kind};

/// A memory file with one global pinned rule in it, whose event table is then dropped, so every
/// read of the log fails while the file itself still opens.
fn broken_memory(dir: &Path) -> PathBuf {
    let db = dir.join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let item = Item {
        id: "pinned-1".to_string(),
        kind: Kind::Rule,
        text: "a pinned rule that must never be shown as if the memory were empty".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "seed", "seed", "seed", &item).unwrap();
    store.conn_mut().execute_batch("DROP TABLE event").unwrap();
    db
}

fn payload(event: &str, session: &str, cwd: &Path, extra: serde_json::Value) -> String {
    let mut body = serde_json::json!({ "hook_event_name": event, "session_id": session, "cwd": cwd.display().to_string() });
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    body.to_string()
}

fn text_of(out: &Option<HookOutput>) -> String {
    format!("{out:?}")
}

// The three tests below open the memory the way a probe does (`no_record`), which never creates
// or repairs anything: a recording hook opens the file as a writer, and a writer recreates a
// dropped event table empty, which is a different failure than a log that cannot be read.

#[test]
fn a_pre_tool_use_call_goes_through_with_a_loud_warning_while_the_memory_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = broken_memory(dir.path());
    let call = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": "echo hello" } });
    let out = hook_once(&db, Some(payload("PreToolUse", "s-pre", dir.path(), call)), "probe", true);
    let Some(HookOutput::ContextWithNotice { block, notice, .. }) = out else { panic!("expected a warning, got {out:?}") };
    assert!(block.contains("no rule was checked for this call"), "{block}");
    assert!(block.contains("doctor"), "the assistant is told what to do: {block}");
    assert!(notice.contains("cannot read its memory"), "the person gets one plain sentence: {notice}");
    assert!(!notice.contains("doctor") && !notice.contains(".db"), "no command and no path for the person: {notice}");
}

#[test]
fn the_person_hears_it_once_per_session_and_the_assistant_at_every_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let said = |session: &str| hook_pre_tool::warn_memory_unreadable(None, "no such table: event", &db, session, "PreToolUse", false);
    assert!(matches!(said("s-1"), Some(HookOutput::ContextWithNotice { .. })), "the first call tells the person");
    let second = said("s-1");
    let Some(HookOutput::Context { block, .. }) = second else { panic!("expected context only, got {second:?}") };
    assert!(block.contains("no rule was checked for this call"), "the assistant hears it at every call: {block}");
    assert!(matches!(said("s-2"), Some(HookOutput::ContextWithNotice { .. })), "a new session tells the person again");
}

#[test]
fn session_start_says_the_memory_could_not_be_read_and_shows_no_note() {
    let dir = tempfile::tempdir().unwrap();
    let db = broken_memory(dir.path());
    let out = hook_once(&db, Some(payload("SessionStart", "s-start", dir.path(), serde_json::json!({}))), "probe", true);
    let text = text_of(&out);
    assert!(text.contains("could not be read"), "{text}");
    assert!(!text.contains("pinned-1"), "no note may be shown from a memory that could not be read: {text}");
}

#[test]
fn a_prompt_says_the_memory_could_not_be_read_and_shows_no_note() {
    let dir = tempfile::tempdir().unwrap();
    let db = broken_memory(dir.path());
    let prompt = serde_json::json!({ "prompt": "please look at the weekly report for me" });
    let out = hook_once(&db, Some(payload("UserPromptSubmit", "s-prompt", dir.path(), prompt)), "probe", true);
    let text = text_of(&out);
    assert!(text.contains("could not be read"), "{text}");
    assert!(!text.contains("pinned-1"), "{text}");
}

#[test]
fn a_recording_prompt_says_it_once_per_session() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let error = anyhow::anyhow!("no such table: event");
    let first = hook_session::unreadable_at_prompt(&db, "s-once", "UserPromptSubmit".to_string(), false, &error);
    assert!(text_of(&first).contains("could not be read"), "{first:?}");
    let second = hook_session::unreadable_at_prompt(&db, "s-once", "UserPromptSubmit".to_string(), false, &error);
    assert!(second.is_none(), "said once, not at every prompt: {second:?}");
    let other_session = hook_session::unreadable_at_prompt(&db, "s-other", "UserPromptSubmit".to_string(), false, &error);
    assert!(other_session.is_some(), "a new session hears it again");
}
