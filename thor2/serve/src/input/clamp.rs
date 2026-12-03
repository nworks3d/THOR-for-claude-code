/// A working folder longer than this many characters is treated as no working folder.
pub const MAX_CWD_CHARS: usize = 4096;
/// A prompt is read up to this many characters for matching.
pub const MAX_PROMPT_CHARS: usize = 200_000;

/// Cuts the parts of a hook payload that are beyond the limits above, in place: a too long
/// `cwd` is removed (no working folder) and the `prompt` keeps its first `MAX_PROMPT_CHARS`
/// characters. The text of a tool call is never cut: a guard that refuses reads all of it, so a
/// forbidden literal in the middle of a large write is found whatever the size.
pub fn clamp_payload(payload: &mut serde_json::Value) {
    let Some(map) = payload.as_object_mut() else { return };
    if map.get("cwd").and_then(|v| v.as_str()).is_some_and(|c| c.len() > MAX_CWD_CHARS && c.chars().count() > MAX_CWD_CHARS) {
        map.remove("cwd");
    }
    if let Some(serde_json::Value::String(prompt)) = map.get_mut("prompt") {
        if prompt.len() > MAX_PROMPT_CHARS {
            if let Some((at, _)) = prompt.char_indices().nth(MAX_PROMPT_CHARS) {
                prompt.truncate(at);
            }
        }
    }
}
