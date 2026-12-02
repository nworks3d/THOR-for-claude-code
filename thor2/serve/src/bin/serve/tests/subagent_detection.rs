use super::payload_is_from_a_subagent;
use serde_json::json;

/// The documented shape (Claude Code hooks reference): `agent_id` is a
/// non-empty string present only inside a Task-tool subagent call.
#[test]
fn a_payload_carrying_a_real_agent_id_is_a_subagent() {
    let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s1", "agent_id": "a1dca2c0feb7f44fb"});
    assert!(payload_is_from_a_subagent(&payload));
}

/// The ordinary shape for the owner's own main session: no `agent_id` key
/// at all. This is the case that must never misfire - see this
/// function's own doc comment.
#[test]
fn a_payload_with_no_agent_id_is_not_a_subagent() {
    let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s1"});
    assert!(!payload_is_from_a_subagent(&payload));
}

/// Defensive: an empty string or a non-string value must not be read as
/// "present" - only a real, non-empty id counts.
#[test]
fn an_empty_or_non_string_agent_id_is_not_a_subagent() {
    assert!(!payload_is_from_a_subagent(&json!({"agent_id": ""})));
    assert!(!payload_is_from_a_subagent(&json!({"agent_id": null})));
    assert!(!payload_is_from_a_subagent(&json!({"agent_id": 42})));
}
