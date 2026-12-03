//! What a hook does in the main session and inside a subagent.
//!
//! `SessionStart` fires ONLY in the main session (Claude Code's hooks
//! documentation); it never fires inside a Task-tool subagent, so the
//! `SessionStart` arm has no subagent check. The surfaces that do fire inside a
//! subagent are gated by `payload_is_from_a_subagent` in
//! `serve/src/bin/serve/payload.rs` (see `capture_guard_subagent_gate.rs`).
//!
//! Two behaviours are pinned here:
//!
//! - the owner's own main session gets its standing-rules block on
//!   `SessionStart`;
//! - a subagent's own moment-of-action (`PreToolUse`) surface fires normally:
//!   `render::FRAMING_LINE` is what makes that surface safe to read as
//!   background rather than an order.

mod common;
#[path = "common/hook.rs"]
mod hook;

use model::item::{Binding, Item, Kind, Severity};
use model::store;
use thor_core::event_store::EventStore;

fn always_rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("standing rule {id}"),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("standing rule {id} turns out to be wrong")),
        check: None,
    }
}

fn moment_rule(id: &str, action: intent::Action) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("never {} without checking first", action.as_str()),
        bindings: vec![Binding::Moment(action)],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("{id} turns out to be safe without checking first")),
        check: None,
    }
}

#[test]
fn the_owners_own_main_session_still_gets_the_standing_rules_block() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    {
        let mut db = EventStore::new(&db_path).unwrap();
        store::declare(&mut db, "s", "l", "a", &always_rule("g1")).unwrap();
    }

    // No "agent_id": the one shape SessionStart arrives in. The `cwd` is the
    // test's own folder, outside any repository, so the project is the same
    // wherever the test runs.
    let payload = serde_json::json!({
        "session_id": "s1",
        "hook_event_name": "SessionStart",
        "cwd": dir.path().to_string_lossy(),
    })
    .to_string();

    let out = hook::run_hook(&db_path, &payload);
    assert!(out.contains("standing rule g1"), "the main session must still see it, got: {out}");
}

/// A subagent's own PreToolUse (moment of action) fires normally: hiding
/// command-specific facts from a subagent about to run something irreversible
/// would be a regression, and `render::FRAMING_LINE` already makes this
/// surface safe to read as background rather than an order.
#[test]
fn a_subagents_moment_of_action_still_fires_normally() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    {
        let mut db = EventStore::new(&db_path).unwrap();
        store::declare(&mut db, "s", "l", "a", &moment_rule("m1", intent::Action::Push)).unwrap();
    }

    let payload = serde_json::json!({
        "session_id": "s1",
        "hook_event_name": "PreToolUse",
        "cwd": dir.path().to_string_lossy(),
        "agent_id": "a1dca2c0feb7f44fb",
        "tool_name": "Bash",
        "tool_input": { "command": "git push --force origin main" },
    })
    .to_string();

    let out = hook::run_hook(&db_path, &payload);
    assert!(out.contains("never push without checking first"), "expected the moment block, got: {out}");
    assert!(out.contains("Background facts about the owner's setup"), "expected the framing line, got: {out}");
}
