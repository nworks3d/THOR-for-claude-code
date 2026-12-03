//! The payload of a PreToolUse hook for a `Bash` tool call.

use std::path::Path;

pub fn bash_payload(session_id: &str, cwd: &Path, command: &str) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "tool_name": "Bash",
        "tool_input": { "command": command, "description": "run a command" },
    })
    .to_string()
}
