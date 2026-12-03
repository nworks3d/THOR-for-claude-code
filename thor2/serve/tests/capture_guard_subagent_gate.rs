//! The capture guard must never fire inside a Task-tool subagent. Per Claude
//! Code's hooks documentation `SessionStart` fires only in the main session,
//! but `UserPromptSubmit`, `Stop` and `PreToolUse` also fire inside a subagent,
//! and only in that case do their payloads carry `agent_id`/`agent_type`. A subagent's own
//! task prompt is written by an orchestrating agent, not the owner, and is
//! routinely full of the very words ("always", "never", "from now on") this
//! guard watches for - flagging it would deadlock the subagent's own Stop on
//! a "decision" the owner never made, in the exact delegated-task workflow
//! this project runs on.
//!
//! Proven here against the real compiled `serve hook` binary, across all three
//! capture-guard surfaces (the prompt, the turn end and the write to a mirror
//! sink), and cross-checked against the owner's own main session still working
//! exactly as before - the gate narrows one thing, it is not a kill switch.

mod common;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;
#[path = "common/store.rs"]
mod store;
use store::store_with;

use std::path::{Path, PathBuf};

const CAPTURE_RULEBOOK: &str = r#"[
  {"id":"decision-standing-rule","tier":"block",
   "any_of":["from now on","vanaf nu","never again"],
   "none_of":["any_of","for example","bijvoorbeeld","als voorbeeld","?"]}
]"#;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    store_with(&[("guard-capture-rulebook.json", CAPTURE_RULEBOOK)])
}

fn configure_fake_judge_block(dir: &Path) {
    let config = serde_json::json!({
        "command": env!("CARGO_BIN_EXE_fake_judge"),
        "args": ["block", "from now on always run the linter first"],
        "timeout_ms": 5000,
    });
    std::fs::write(dir.join("guard-judge-config.json"), config.to_string()).unwrap();
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(serve::capture::MARKER_FILE_NAME)
}

fn subagent_prompt_payload(session_id: &str, cwd: &Path, text: &str) -> String {
    serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "prompt": text,
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
    })
    .to_string()
}

fn subagent_stop_payload(session_id: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": "",
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
    })
    .to_string()
}

fn subagent_pretool_write_payload(session_id: &str, cwd: &Path, file_path: &str) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "tool_name": "Write",
        "tool_input": { "file_path": file_path },
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
    })
    .to_string()
}

/// A subagent's own delegated task prompt (full of "always"/"never"/"from now
/// on", written by an orchestrating agent, not the owner) creates no capture
/// debt, while the same words typed by the owner in a main session do, in the
/// same store.
#[test]
fn a_subagent_prompt_never_creates_a_capture_debt() {
    let (dir, db) = fixture();
    configure_fake_judge_block(dir.path());

    run_hook(&db, &subagent_prompt_payload("sub1", dir.path(), "from now on always run the linter first"));
    let main_prompt = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "main1",
        "cwd": dir.path().to_string_lossy(),
        "prompt": "from now on always run the linter first",
    });
    run_hook(&db, &main_prompt.to_string());

    let text = std::fs::read_to_string(marker_path(dir.path())).expect("the main session's prompt is flagged, so the markers are on disk");
    let markers: std::collections::HashMap<String, serde_json::Value> =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("the markers are JSON ({e}): {text}"));
    assert!(markers.contains_key("main1"), "the same words in the owner's own session are flagged: {text}");
    assert!(!markers.contains_key("sub1"), "a subagent's own prompt must never be flagged: {text}");
}

/// A subagent's Stop is never blocked over a "decision" it never made. Proven even
/// when a debt somehow exists for that session id (written directly here, bypassing
/// the prompt guard) - the gate must hold regardless of how the marker got there.
/// The same marker blocks the turn end of a main session, so the marker is well
/// formed and only the missing `agent_id` differs.
#[test]
fn a_subagent_turn_is_never_blocked() {
    let (dir, db) = store_with(&[]);
    configure_fake_judge_block(dir.path());

    let marker = serde_json::json!({
        "sub1": {
            "prompt": "from now on always run the linter first",
            "seq_at_flag": 0,
            "blocked_once": false,
        }
    });
    std::fs::write(marker_path(dir.path()), marker.to_string()).unwrap();

    let out = run_hook(&db, &subagent_stop_payload("sub1"));
    assert!(out.trim().is_empty(), "a subagent's Stop must never be blocked by the capture guard: {out}");

    let main_stop = serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": "sub1",
        "stop_hook_active": false,
        "last_assistant_message": "",
    });
    let out = run_hook(&db, &main_stop.to_string());
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("the same marker blocks a main session ({e}): {out}"));
    assert_eq!(v["decision"], "block", "{out}");
}

/// A subagent's own tool call at a mirror sink is never touched by the capture
/// guard either, even with a judge-decided block on record for that session id.
/// The same call without `agent_id` is refused, so the marker is well formed.
#[test]
fn a_subagent_sink_write_is_never_touched_by_capture() {
    let (dir, db) = store_with(&[]);

    let marker = serde_json::json!({
        "sub1": {
            "prompt": "from now on always run the linter first",
            "seq_at_flag": 0,
            "blocked_once": false,
            "tier": "block",
            "quote": "from now on always run the linter first",
            "rule_id": "judge",
            "house_style": false,
        }
    });
    std::fs::write(marker_path(dir.path()), marker.to_string()).unwrap();

    let out = run_hook(&db, &subagent_pretool_write_payload("sub1", dir.path(), "CLAUDE.md"));
    assert!(out.trim().is_empty(), "a subagent's own tool call must never be touched by the capture guard: {out}");

    let mut main_write: serde_json::Value = serde_json::from_str(&subagent_pretool_write_payload("sub1", dir.path(), "CLAUDE.md")).unwrap();
    main_write.as_object_mut().unwrap().retain(|key, _| key != "agent_id" && key != "agent_type");
    let out = run_hook(&db, &main_write.to_string());
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("the same marker blocks a main session ({e}): {out}"));
    assert_eq!(v["decision"], "block", "{out}");
}

/// Scoped, not a kill switch: the owner's own main session (no `agent_id` at all)
/// still gets flagged and blocked normally, in the same store.
#[test]
fn the_owners_own_main_session_is_still_flagged_and_blocked_normally() {
    let (dir, db) = fixture();
    configure_fake_judge_block(dir.path());

    let main_prompt = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "main1",
        "cwd": dir.path().to_string_lossy(),
        "prompt": "from now on always run the linter first",
    })
    .to_string();
    run_hook(&db, &main_prompt);

    let main_stop = serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": "main1",
        "stop_hook_active": false,
        "last_assistant_message": "",
    })
    .to_string();
    let out = run_hook(&db, &main_stop);
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "the owner's own main session must still be blocked normally: {out}");
}
