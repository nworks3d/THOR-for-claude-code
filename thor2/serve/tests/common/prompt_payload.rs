//! The payload of a UserPromptSubmit hook.

use std::path::Path;

pub fn prompt_payload(session_id: &str, cwd: &Path, text: &str) -> String {
    serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "prompt": text,
    })
    .to_string()
}
