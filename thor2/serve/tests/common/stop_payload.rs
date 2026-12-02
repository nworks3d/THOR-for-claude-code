//! The payload of a Stop hook whose last assistant message is empty, so the
//! Response Guard has nothing to say either way and a test proves the guard it
//! is about on its own.

pub fn stop_payload(session_id: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": "",
    })
    .to_string()
}
