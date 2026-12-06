//! The owner's own words in a transcript: the typed messages and the text that counts as his.

use super::*;

// ------------------------------------------------- the owner's own words

/// THE OWNER'S OWN WORDS: the text of the last `last` messages the
/// owner himself typed in the session whose main transcript is `transcript`,
/// oldest first - what a rule marked `model::store::OWNER_APPROVAL_TAG` is
/// answered by. A message counts only when it is a real user turn: a `user`
/// line of the main transcript that is no sidechain, no meta line (a Stop
/// hook's feedback, a subagent's hand-back) and no compact summary, whose
/// `origin` - when the line carries one - is `human`, and whose content is
/// text, not a tool result. Inside it, quoted lines (`>`) and fenced blocks
/// are not his own words and are left out. `Err` names why the transcript
/// cannot be read: the caller then refuses (fail closed).
pub fn owner_messages(transcript: &Path, last: usize) -> Result<Vec<String>, String> {
    if !transcript.is_file() {
        return Err(format!("no transcript at {}", transcript.display()));
    }
    let lines = lines_with_owner_messages(transcript, last);
    if lines.is_empty() {
        return Err(format!("the transcript at {} could not be read", transcript.display()));
    }
    let mut out: Vec<String> = lines.iter().filter_map(|line| owner_text(line)).collect();
    let skip = out.len().saturating_sub(last);
    Ok(out.split_off(skip))
}

/// The most of a transcript read backwards to find the owner's last messages: one GiB, far past
/// the longest real session, so the read ends by `OWNER_READ_BUDGET` rather than by size, and
/// only a runaway file is cut off.
pub const OWNER_READ_MAX_BYTES: u64 = 1024 * 1024 * 1024;
/// The longest the backwards read may take.
const OWNER_READ_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);
/// The biggest block the backwards read takes at once: the block doubles from a small start
/// until it reaches this, so a message near the end costs a small read and a long hunt stays
/// within a few blocks.
const OWNER_READ_MAX_STEP: u64 = 64 * 1024 * 1024;

/// Whole lines from the END of `file`, read backwards in growing steps until they hold at least
/// `owners` messages the owner typed, the file starts, `OWNER_READ_MAX_BYTES` is read or the time
/// box is spent. A go typed before a turn full of tool results is found however long that turn was.
/// Oldest first. Empty when the file cannot be read.
pub fn lines_with_owner_messages(file: &Path, owners: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else { return Vec::new() };
    let len = handle.metadata().map(|m| m.len()).unwrap_or(0);
    let began = std::time::Instant::now();
    let mut end = len;
    let mut step: u64 = TRANSCRIPT_TAIL_BYTES;
    let mut carry: Vec<u8> = Vec::new();
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut found = 0usize;
    while end > 0 {
        let size = step.min(end);
        let start = end - size;
        if handle.seek(SeekFrom::Start(start)).is_err() {
            break;
        }
        let mut buf = Vec::with_capacity(size as usize + carry.len());
        if (&mut handle).take(size).read_to_end(&mut buf).is_err() {
            break;
        }
        buf.extend_from_slice(&carry);
        carry.clear();
        let body: Vec<u8> = if start > 0 {
            match buf.iter().position(|b| *b == b'\n') {
                Some(nl) => {
                    carry = buf[..nl].to_vec();
                    buf[nl + 1..].to_vec()
                }
                None => {
                    carry = buf;
                    Vec::new()
                }
            }
        } else {
            buf
        };
        let lines: Vec<String> = String::from_utf8_lossy(&body).lines().map(str::to_string).collect();
        found += lines
            .iter()
            .filter(|l| (l.contains("\"user\"") || l.contains("\"queued_command\"")) && owner_text(l).is_some())
            .count();
        blocks.push(lines);
        end = start;
        if found >= owners || len - end >= OWNER_READ_MAX_BYTES || began.elapsed() > OWNER_READ_BUDGET {
            break;
        }
        step = (step * 2).min(OWNER_READ_MAX_STEP);
    }
    blocks.into_iter().rev().flatten().collect()
}

/// The owner's own words on one transcript line, or `None` when the line is
/// not a message he typed (see `owner_messages`).
pub fn owner_text(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type").and_then(|t| t.as_str()) == Some("attachment") {
        return queued_owner_text(&v);
    }
    if v.get("type").and_then(|t| t.as_str()) != Some("user") {
        return None;
    }
    if v.get("isSidechain").and_then(|f| f.as_bool()).unwrap_or(false) || !is_typed_line(&v) {
        return None;
    }
    let content = v.get("message").and_then(|m| m.get("content"));
    if has_tool_result(content) {
        return None;
    }
    owner_own_text(&content_text(content)?)
}

/// Whether a transcript `user` line can be the owner typing, by what Claude Code says
/// of the line itself: not a note to the model (`isMeta`), not the summary a compaction
/// leaves (`isCompactSummary`), and not written for another origin than a human. The one
/// reading `owner_text` and the guard's "last prompt of the turn" share
/// (`respond::owner_prompt_of`).
pub fn is_typed_line(v: &Value) -> bool {
    let flag = |name: &str| v.get(name).and_then(|f| f.as_bool()).unwrap_or(false);
    if flag("isMeta") || flag("isCompactSummary") {
        return false;
    }
    match v.get("origin") {
        Some(origin) => origin.get("kind").and_then(|k| k.as_str()) == Some("human"),
        None => true,
    }
}

/// The text of a message's `content`: the string itself, or the text blocks of an array joined
/// by newlines. `None` for any other shape.
pub(crate) fn content_text(content: Option<&Value>) -> Option<String> {
    match content? {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => Some(
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

/// Whether a message's `content` holds a tool result (the line is a call's answer, not typing).
pub(crate) fn has_tool_result(content: Option<&Value>) -> bool {
    content
        .and_then(|c| c.as_array())
        .is_some_and(|blocks| blocks.iter().any(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result")))
}

/// A message the owner typed while a turn was running: Claude Code saves it as an `attachment`
/// line of type `queued_command` (mode `prompt`), not as a `user` line, and THOR's prompt record
/// holds it all the same. Without it the saved conversation and the record would fall one place
/// out of step and no message would count, so a go typed mid-turn and the go after it would both
/// be refused. A queued prompt that starts a turn of its own is saved as a `user` line only.
fn queued_owner_text(v: &Value) -> Option<String> {
    if v.get("isSidechain").and_then(|f| f.as_bool()).unwrap_or(false) {
        return None;
    }
    let a = v.get("attachment")?;
    if a.get("type").and_then(|t| t.as_str()) != Some("queued_command") {
        return None;
    }
    if a.get("commandMode").and_then(|m| m.as_str()) != Some("prompt") {
        return None;
    }
    if a.get("origin").and_then(|o| o.get("kind")).and_then(|k| k.as_str()) != Some("human") {
        return None;
    }
    owner_own_text(&content_text(a.get("prompt"))?)
}

/// The owner's own lines of a message text, or `None` when the text is a harness injection (a Stop
/// hook's feedback, an interruption marker, a task notification...) or empty. The transcript line
/// and the prompt THOR's own hook receives are both read through this, so the two compare equal:
/// the list below is the form the saved conversation holds, `prompt::is_owners_own_text` the form
/// the hook receives, and a text in either form is nobody's typing on both sides.
pub fn owner_own_text(text: &str) -> Option<String> {
    let start = text.trim_start();
    let injected = [
        "Stop hook feedback",
        "[Request interrupted",
        "<task-notification>",
        "Another Claude session sent a message",
        "[Subagent hand-back]",
        "<local-command-stdout>",
        "Caveat: The messages below",
    ];
    if start.is_empty() || injected.iter().any(|p| start.starts_with(p)) || !crate::prompt::is_owners_own_text(text) {
        return None;
    }
    let mut plain: Vec<usize> = Vec::new();
    loop {
        match own_lines(text, &plain) {
            Ok(own) => return Some(own),
            Err(opening) => plain.push(opening),
        }
    }
}

/// The lines of one message that are the owner's own: not quoted (`>`), not inside a fenced
/// block. A fence line that closes on the same line (a code span written with three backticks)
/// is ordinary text. A fence that is never closed is not a block: `Err(its line)`, and the caller
/// reads the message again with that line treated as plain text, so one stray fence does not
/// swallow the rest of what he wrote.
fn own_lines(text: &str, plain_fences: &[usize]) -> Result<String, usize> {
    let mut own = Vec::new();
    let mut fenced: Option<usize> = None;
    for (n, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix("```") {
            if fenced.is_none() && (after.contains("```") || plain_fences.contains(&n)) {
                own.push(line);
                continue;
            }
            fenced = if fenced.is_some() { None } else { Some(n) };
            continue;
        }
        if fenced.is_some() || trimmed.starts_with('>') {
            continue;
        }
        own.push(line);
    }
    match fenced {
        Some(opening) => Err(opening),
        None => Ok(own.join("\n")),
    }
}

/// Whether `text` says `marker` as a word of its own: case ignored, with no
/// letter, digit, `_` or `-` right before or after it ("go-owner" is not said
/// by "go-owners" or "nogo-owner").
pub fn says_marker(text: &str, marker: &str) -> bool {
    let marker = marker.trim().to_ascii_lowercase();
    if marker.is_empty() {
        return false;
    }
    let hay = text.to_ascii_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut from = 0;
    while let Some(at) = hay[from..].find(&marker).map(|i| i + from) {
        let before = hay[..at].chars().next_back();
        let after = hay[at + marker.len()..].chars().next();
        if !before.is_some_and(word) && !after.is_some_and(word) {
            return true;
        }
        from = at + 1;
        while !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}
