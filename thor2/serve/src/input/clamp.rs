/// A working folder longer than this many characters is treated as no working folder.
pub const MAX_CWD_CHARS: usize = 4096;
/// A prompt is read up to this many characters for matching.
pub const MAX_PROMPT_CHARS: usize = 200_000;
/// A text in a tool's input longer than this is shrunk before it is matched.
pub const MAX_TOOL_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// A single unbroken run of characters (no space, no new line) longer than this is padding: it
/// keeps its first and last `LONG_RUN_KEEP_BYTES` bytes.
pub(crate) const LONG_RUN_BYTES: usize = 8192;
pub(crate) const LONG_RUN_KEEP_BYTES: usize = 4096;

pub(crate) fn floor_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub(crate) fn ceil_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// Shrinks one text. First a very long unbroken run is cut down to its two ends, so padding
/// put between two parts of a command cannot push the second part out of sight. If the text is
/// still beyond the limit it keeps its first and its last half of the limit.
pub(crate) fn shrink_text(text: &mut String) {
    if text.len() <= MAX_TOOL_TEXT_BYTES {
        return;
    }
    let mut out = String::with_capacity(MAX_TOOL_TEXT_BYTES);
    let mut run_start: Option<usize> = None;
    let flush = |out: &mut String, from: usize, to: usize, text: &str| {
        let run = &text[from..to];
        if run.len() > LONG_RUN_BYTES {
            let head = floor_boundary(run, LONG_RUN_KEEP_BYTES);
            let tail = ceil_boundary(run, run.len() - LONG_RUN_KEEP_BYTES);
            out.push_str(&run[..head]);
            out.push_str("...");
            out.push_str(&run[tail..]);
        } else {
            out.push_str(run);
        }
    };
    let mut last = 0;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(start) = run_start.take() {
                flush(&mut out, start, i, text);
            }
            out.push(c);
        } else if run_start.is_none() {
            run_start = Some(i);
        }
        last = i + c.len_utf8();
    }
    if let Some(start) = run_start {
        flush(&mut out, start, last, text);
    }
    if out.len() > MAX_TOOL_TEXT_BYTES {
        let half = MAX_TOOL_TEXT_BYTES / 2;
        let head = floor_boundary(&out, half);
        let tail = ceil_boundary(&out, out.len() - half);
        out = format!("{}\n{}", &out[..head], &out[tail..]);
    }
    *text = out;
}

/// The command of a tool call when it is too long to be read in one piece, exactly as it came
/// in. Taken BEFORE `clamp_payload` cuts the payload: the cut keeps the two ends and drops the
/// middle, and a write that stands in the middle would then pass every guard.
pub fn uncut_command(payload: &serde_json::Value) -> Option<String> {
    let command = payload.get("tool_input")?.get("command")?.as_str()?;
    (command.len() > MAX_TOOL_TEXT_BYTES).then(|| command.to_string())
}

/// A too long command in pieces the guards that refuse can read one by one, so no line of it
/// goes unread: whole lines, at most half the limit per piece. A single line longer than that
/// is one piece, shrunk the way every long text is (its padding cut, its ends kept).
pub fn pieces(command: &str) -> Vec<String> {
    let limit = MAX_TOOL_TEXT_BYTES / 2;
    let mut out: Vec<String> = Vec::new();
    let mut piece = String::new();
    for line in command.split_inclusive('\n') {
        if !piece.is_empty() && piece.len() + line.len() > limit {
            out.push(std::mem::take(&mut piece));
        }
        if line.len() > limit {
            let mut long = line.to_string();
            shrink_text(&mut long);
            out.push(long);
        } else {
            piece.push_str(line);
        }
    }
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}

pub(crate) fn clamp_texts(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => shrink_text(s),
        serde_json::Value::Array(items) => items.iter_mut().for_each(clamp_texts),
        serde_json::Value::Object(map) => map.values_mut().for_each(clamp_texts),
        _ => {}
    }
}

/// Cuts the parts of a hook payload that are beyond the limits above, in place: a too long
/// `cwd` is removed (no working folder), the `prompt` keeps its first `MAX_PROMPT_CHARS`
/// characters and each text of `tool_input` that is beyond `MAX_TOOL_TEXT_BYTES` is shrunk by `shrink_text`: its ends stay.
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
    if let Some(input) = map.get_mut("tool_input") {
        clamp_texts(input);
    }
}
