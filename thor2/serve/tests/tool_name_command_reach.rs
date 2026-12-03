//! The tool-name reach (`hook_once`'s PreToolUse branch in
//! `serve/src/bin/serve/hook_entry.rs`), end to end through the real compiled `serve
//! hook` binary.
//!
//! A Rule bound to Target command "Agent" (or "Artifact", "SendUserFile") is
//! served when the tool it names is called: a non-shell tool call offers its
//! own bare NAME as a command, the same way a shell command offers its own
//! text, so such a rule need not stay on Always to be seen.

mod common;
#[path = "common/named.rs"]
mod named;
use named::named;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;

use std::path::Path;

fn tool_payload(session_id: &str, cwd: &Path, tool_name: &str, tool_input: serde_json::Value) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "tool_name": tool_name,
        "tool_input": tool_input,
    })
    .to_string()
}

fn additional_context(out: &str) -> Option<String> {
    if out.trim().is_empty() {
        return None;
    }
    let v: serde_json::Value =
        serde_json::from_str(out).unwrap_or_else(|e| panic!("expected a context JSON object: {e}: {out}"));
    v["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string)
}

/// A real store with one live Orientation bound to `Target { Command, "Agent" }`.
fn fixture_with_agent_bound_orientation(dir: &Path) -> std::path::PathBuf {
    let db = dir.join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
    let item = model::item::Item {
        id: "agent-swarm-cheap-model".to_string(),
        kind: model::item::Kind::Orientation,
        text: "name a cheap model on every agent you spawn".to_string(),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "Agent".to_string(),
        }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a swarm without that field turns out to be cheap anyway".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "s", "l", "a", &named(&item)).unwrap();
    db
}

/// A real Agent tool call (no "command" field in its tool_input, a "prompt"
/// instead) serves the rule bound to Command "Agent", through the real
/// compiled binary.
#[test]
fn a_command_bound_rule_is_served_on_the_named_tools_own_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = fixture_with_agent_bound_orientation(dir.path());

    let out = run_hook(
        &db,
        &tool_payload("s1", dir.path(), "Agent", serde_json::json!({"prompt": "summarise these three files"})),
    );
    let context = additional_context(&out).unwrap_or_else(|| panic!("expected context: {out}"));
    assert!(context.contains("agent-swarm-cheap-model"), "{context}");
}

/// A Command anchor naming a specific tool is not a blanket rule: a Read call,
/// unrelated and carrying no "command" field either, does not serve an item
/// bound only to Command "Agent".
#[test]
fn a_command_bound_rule_is_not_served_on_an_unrelated_tools_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = fixture_with_agent_bound_orientation(dir.path());

    let out = run_hook(&db, &tool_payload("s1", dir.path(), "Read", serde_json::json!({"file_path": "NOTES.md"})));
    let context = additional_context(&out);
    assert!(
        context.as_deref().is_none_or(|c| !c.contains("agent-swarm-cheap-model")),
        "an Agent-bound rule must not fire on an unrelated tool: {out}"
    );
}

/// A rule bound to the tool `Agent` that forbids a literal looks for it in the
/// call's input values, never in the tool's name: a call whose input lacks it
/// is served the rule and let through, and one whose input carries it is refused.
#[test]
fn a_forbidden_literal_on_a_tool_is_looked_for_in_the_values_of_its_input() {
    let dir = tempfile::tempdir().unwrap();
    let db = forbidden_on_agent_fixture(dir.path(), "banned-word");

    let clean = run_hook(&db, &tool_payload("s1", dir.path(), "Agent", serde_json::json!({"prompt": "summarise"})));
    let v: serde_json::Value = serde_json::from_str(&clean).unwrap_or_else(|e| panic!("expected JSON: {e}: {clean}"));
    assert!(
        additional_context(&clean).is_some_and(|c| c.contains("no-literal-in-agent-calls")),
        "the rule is served on the Agent call: {clean}"
    );
    assert_ne!(v.get("decision"), Some(&serde_json::Value::String("block".to_string())), "the input lacks the literal: {clean}");

    let dirty = run_hook(&db, &tool_payload("s2", dir.path(), "Agent", serde_json::json!({"prompt": "say banned-word"})));
    assert!(dirty.contains("\"decision\":\"block\"") && dirty.contains("no-literal-in-agent-calls"), "the input carries the literal: {dirty}");
}

/// A literal equal to the anchor is a ban on the whole tool: the call is
/// refused whatever its input holds, and a call to another tool is not reached.
#[test]
fn a_forbidden_literal_equal_to_the_tool_name_bans_the_whole_tool() {
    let dir = tempfile::tempdir().unwrap();
    let db = forbidden_on_agent_fixture(dir.path(), "Agent");

    let agent = run_hook(&db, &tool_payload("s1", dir.path(), "Agent", serde_json::json!({"prompt": "summarise"})));
    assert!(agent.contains("\"decision\":\"block\"") && agent.contains("no-literal-in-agent-calls"), "{agent}");

    let read = run_hook(&db, &tool_payload("s2", dir.path(), "Read", serde_json::json!({"file_path": "NOTES.md"})));
    assert!(!read.contains("block") && !read.contains("no-literal-in-agent-calls"), "{read}");
}

/// A store with one rule bound to the tool `Agent` that forbids `literal`.
fn forbidden_on_agent_fixture(dir: &Path, literal: &str) -> std::path::PathBuf {
    let db = dir.join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
    let item = model::item::Item {
        id: "no-literal-in-agent-calls".to_string(),
        kind: model::item::Kind::Rule,
        text: format!("an Agent call never carries the literal {literal} in its input"),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "Agent".to_string(),
        }],
        severity: Some(model::item::Severity::HouseStyle),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("the literal {literal} lands in an Agent call and nobody notices")),
        check: Some(model::item::Check::Forbidden { literals: vec![literal.to_string()] }),
    };
    model::store::declare(&mut store, "s", "l", "a", &named(&item)).unwrap();
    db
}

