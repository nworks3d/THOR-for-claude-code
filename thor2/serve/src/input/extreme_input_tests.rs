use super::*;

#[test]
fn a_huge_cwd_and_prompt_are_cut_and_a_tool_text_never_is() {
    let mut payload = serde_json::json!({
        "cwd": "C:/".to_string() + &"a/".repeat(16_000),
        "prompt": "p".repeat(5_000_000),
        "tool_input": { "command": "x".repeat(3 * 1024 * 1024), "file_path": "C:/work/a.txt" },
        "session_id": "s1",
    });
    clamp_payload(&mut payload);
    assert!(payload.get("cwd").is_none(), "a cwd of 32,000 characters is no cwd");
    assert_eq!(payload["prompt"].as_str().unwrap().chars().count(), MAX_PROMPT_CHARS);
    assert_eq!(payload["tool_input"]["command"].as_str().unwrap().len(), 3 * 1024 * 1024, "a tool text is never cut");
    assert_eq!(payload["tool_input"]["file_path"], "C:/work/a.txt");
    assert_eq!(payload["session_id"], "s1");
    let mut normal = serde_json::json!({ "cwd": "C:/work/acme-shop", "prompt": "hello", "tool_input": { "command": "ls" } });
    let before = normal.clone();
    clamp_payload(&mut normal);
    assert_eq!(normal, before);
}
