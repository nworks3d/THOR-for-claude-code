use super::*;

#[test]
fn a_huge_cwd_prompt_and_tool_input_are_cut_and_nothing_else_changes() {
    let mut payload = serde_json::json!({
        "cwd": "C:/".to_string() + &"a/".repeat(16_000),
        "prompt": "p".repeat(5_000_000),
        "tool_input": { "command": "x".repeat(MAX_TOOL_TEXT_BYTES + 100), "file_path": "C:/work/a.txt" },
        "session_id": "s1",
    });
    clamp_payload(&mut payload);
    assert!(payload.get("cwd").is_none(), "a cwd of 32,000 characters is no cwd");
    assert_eq!(payload["prompt"].as_str().unwrap().chars().count(), MAX_PROMPT_CHARS);
    assert!(payload["tool_input"]["command"].as_str().unwrap().len() <= MAX_TOOL_TEXT_BYTES);
    assert_eq!(payload["tool_input"]["file_path"], "C:/work/a.txt");
    assert_eq!(payload["session_id"], "s1");
    let mut normal = serde_json::json!({ "cwd": "C:/work/acme-shop", "prompt": "hello", "tool_input": { "command": "ls" } });
    let before = normal.clone();
    clamp_payload(&mut normal);
    assert_eq!(normal, before);
}

#[test]
fn padding_in_the_middle_cannot_hide_the_end_of_a_command() {
    let command = format!("echo {} ; git branch -D old", "x".repeat(MAX_TOOL_TEXT_BYTES + 10));
    let mut payload = serde_json::json!({ "tool_input": { "command": command } });
    clamp_payload(&mut payload);
    let kept = payload["tool_input"]["command"].as_str().unwrap();
    assert!(kept.ends_with("git branch -D old") && kept.starts_with("echo "));
    // Padding made of many short words keeps both ends as well.
    let spaced = format!("rm a.txt {} git branch -D old", "x ".repeat(MAX_TOOL_TEXT_BYTES));
    let mut payload = serde_json::json!({ "tool_input": { "command": spaced } });
    clamp_payload(&mut payload);
    let kept = payload["tool_input"]["command"].as_str().unwrap();
    assert!(kept.starts_with("rm a.txt") && kept.ends_with("git branch -D old") && kept.len() <= MAX_TOOL_TEXT_BYTES + 1);
}

#[test]
fn a_cut_never_splits_a_character() {
    let mut payload = serde_json::json!({ "tool_input": { "command": "\u{e9}".repeat(MAX_TOOL_TEXT_BYTES) } });
    clamp_payload(&mut payload);
    let kept = payload["tool_input"]["command"].as_str().unwrap();
    assert!(kept.len() <= MAX_TOOL_TEXT_BYTES && kept.chars().all(|c| c == '\u{e9}' || c == '.'));
}
