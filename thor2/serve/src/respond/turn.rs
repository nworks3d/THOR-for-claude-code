//! Reading the turn out of a transcript: the owner's last prompt, the commands and reads of the turn.

use super::*;

/// How Claude Code opens the user line it writes for a Stop hook's text.
const STOP_HOOK_FEEDBACK_PREFIX: &str = "Stop hook feedback:";

/// The text of the OWNER'S OWN last prompt, read out of a Claude Code
/// transcript (the JSONL `transcript_path` a Stop payload always names -
/// `serve/src/bin/serve.rs` reads that file and hands its raw text here;
/// this function does no I/O of its own, same stance as every other function
/// in this file). `None` when the transcript is empty, unparseable line by
/// line, or simply never contains a real user turn - fail-open, because the
/// only thing that ever reads this (the list/overview exemption on
/// `OptInRule::list_request_any_of`, see the opt-in section below) treats
/// "no signal" exactly like "the prompt did not ask for a list": the rule it
/// guards keeps firing exactly as it did before this function existed.
///
/// Why it exists: the length rule (`checked-claim-needs-evidence`'s sibling
/// `answer-is-too-long`) would block a reply that was a list the owner had
/// explicitly asked for. Only the reply (`last_assistant_message`) reaches the
/// guard, so a rule about the shape of the reply can only take the owner's own
/// request into account through the prompt read here.
///
/// Claude Code's transcript is one JSON object per line. A line the owner
/// actually typed has `"type":"user"` and a message whose `content` is a
/// plain STRING. A line with an ARRAY `content` is Claude Code's own shape
/// for a tool result being fed back as a "user" turn - not the owner
/// speaking - UNLESS that array itself also carries a plain
/// `{"type":"text", ...}` block (the owner typing with an attachment), so an
/// array is read that far and no further. Scanned from the END
/// and returns the FIRST real prompt found that way, because the guard only
/// ever cares about the prompt that led to the reply it is judging right
/// now, not the first message of the whole session. Any line that is not
/// valid JSON, or carries neither shape, is skipped rather than treated as a
/// parse failure - one malformed line must never hide every real prompt
/// before it.
pub fn last_user_prompt(transcript_jsonl: &str) -> Option<String> {
    for line in transcript_jsonl.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(prompt) = owner_prompt_of(&entry) {
            return Some(prompt);
        }
    }
    None
}

/// The text the owner typed in one transcript entry, `None` for every entry
/// that is not him typing (an assistant line, a tool result, Claude Code's own
/// note, a Stop hold's text, a background task's notification or a system
/// reminder: `prompt::is_owners_own_text`) - see `last_user_prompt` for the
/// shapes. The length hold quoted `</task-notification>` as
/// the owner's words because the last user-role entry was only a notification.
pub fn owner_prompt_of(entry: &Value) -> Option<String> {
    if entry.get("type").and_then(|t| t.as_str()) != Some("user") {
        return None;
    }
    // Claude Code's own notes to the model (`isMeta`), such as the text of
    // a Stop hold fed back after the hold, the summary a compaction leaves
    // (`isCompactSummary`) and a line of another origin are not the owner typing:
    // the same reading `attest::owner_text` gives his words. A summary taken as
    // his prompt put its words ("summarized", "list") into the length rule's
    // list and overview exemptions.
    if !crate::attest::is_typed_line(entry) {
        return None;
    }
    let content = entry.get("message").and_then(|m| m.get("content"))?;
    if let Some(s) = content.as_str() {
        return (!s.trim().is_empty() && !s.starts_with(STOP_HOOK_FEEDBACK_PREFIX) && crate::prompt::is_owners_own_text(s))
            .then(|| s.to_string());
    }
    let blocks = content.as_array()?;
    let text = blocks
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        // A block the harness wrote (a task notification, a system reminder)
        // is not the owner typing, even beside a block he did type.
        .filter(|t| crate::prompt::is_owners_own_text(t))
        .collect::<Vec<_>>()
        .join("\n");
    // A content array with no plain text block at all (a pure tool_result
    // turn) is not something the owner typed.
    (!text.trim().is_empty()).then_some(text)
}

/// Tool calls that LOOK at something (a file, a page, the web, a screen), by
/// name. Together with the shell, these are what a rule marked
/// `backed_by_turn_tools` reads as "the turn looked for itself". Not in it, on
/// purpose: launching an agent (its report is someone else's look), writing or
/// editing, and THOR's own memory tools (a note is not the thing it is about).
fn is_observation_tool(name: &str) -> bool {
    matches!(name, "Read" | "Grep" | "Glob" | "WebFetch" | "WebSearch" | "NotebookRead")
        || name.starts_with("mcp__Claude_Browser__")
        || name.starts_with("mcp__claude-in-chrome__")
        || name.starts_with("mcp__computer-use__")
}

/// What the assistant did in the CURRENT turn that looked at something, after
/// the owner's last prompt in the transcript: the command of every Bash or
/// PowerShell tool call, and a `[tool] Name` marker for every other tool call
/// that looks (`is_observation_tool`). Empty when the transcript is unreadable
/// (fail-open: no evidence is claimed).
pub fn turn_commands(transcript_jsonl: &str) -> Vec<String> {
    // The turn is every entry after the owner's last prompt. Walking back from
    // the end finds it by parsing only that tail, not the whole transcript.
    let mut turn: Vec<Value> = Vec::new();
    for line in transcript_jsonl.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if owner_prompt_of(&entry).is_some() {
            break;
        }
        turn.push(entry);
    }
    turn.reverse();
    let mut commands = Vec::new();
    for entry in &turn {
        if entry.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            continue;
        }
        let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()) else { continue };
        for block in blocks {
            if block.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                continue;
            }
            let name = block.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let is_shell = matches!(name, "Bash" | "PowerShell");
            if let (true, Some(command)) = (is_shell, block.get("input").and_then(|i| i.get("command")).and_then(|c| c.as_str())) {
                commands.push(command.to_string());
                // What the call says it is for names what it looked at as well.
                if let Some(why) = block.get("input").and_then(|i| i.get("description")).and_then(|d| d.as_str()).filter(|d| !d.is_empty()) {
                    commands.push(format!("[desc] {why}"));
                }
            } else if is_observation_tool(name) {
                // The marker carries what the call looked at (a file, a pattern,
                // a page), so a claim can be tied to it (`turn_backs_claim`).
                match observation_target(block.get("input")) {
                    target if target.is_empty() => commands.push(format!("[tool] {name}")),
                    target => commands.push(format!("[tool] {name} {target}")),
                }
            }
        }
    }
    commands
}

/// What an observation tool call looked at, as words: its file, folder,
/// pattern, page address or query, whichever the input carries.
fn observation_target(input: Option<&Value>) -> String {
    let Some(input) = input else { return String::new() };
    ["file_path", "path", "notebook_path", "pattern", "url", "query"]
        .iter()
        .filter_map(|key| input.get(key).and_then(|v| v.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words too common to tie a claim to a call, in Dutch and English, on top of
/// the rule's own trigger words.
const COMMON_WORDS: &[&str] = &[
    "alle", "alles", "drie", "orde", "goed", "klopt", "staat", "zelf", "niet", "geen", "ook", "maar", "met", "voor", "naar", "nog", "wel",
    "dus", "zijn", "wordt", "worden", "heb", "heeft", "hebben", "kan", "zou", "dat", "die", "dit", "het", "een", "van", "the", "and", "that",
    "this", "with", "have", "has", "for", "are", "was", "were", "all", "http", "https", "www", "com", "exe", "tool",
    // The programs and verbs of a command line: they name how a look was made,
    // not what it looked at.
    "git", "curl", "node", "npm", "npx", "cargo", "python", "bash", "echo", "cat", "head", "tail", "grep", "sed", "awk", "find", "get",
    "set", "select", "object", "write", "read", "powershell", "item", "content", "path", "file", "files",
];

/// Whether a word of a command line is a path: it starts like one, or has a
/// slash and nothing of a regular expression or a script in it.
fn looks_like_path(word: &str) -> bool {
    let drive = word.len() > 2 && word.as_bytes()[1] == b':' && matches!(word.as_bytes()[2], b'/' | b'\\');
    let code = word.contains(['(', ')', '[', ']', '{', '}', '<', '>', '*', '?', '|', '=', '$', '^']);
    !code && (drive || word.starts_with(['/', '\\', '~']) || word.starts_with("./") || word.contains(['/', '\\']))
}

/// The words that name something, from `text`: lowercased runs of letters and
/// digits of at least three characters, a plural `s` dropped, common words and
/// `skip` left out. A word with a path or address in it keeps only what names
/// the thing: a file's own name (not the folders above it), a page's host and
/// last part.
pub(crate) fn naming_words(text: &str, skip: &HashSet<String>) -> HashSet<String> {
    let mut words = HashSet::new();
    for raw in text.split_whitespace() {
        let raw = raw.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | ';' | ',' | '<' | '>'));
        // `R=/c/Users/me/proj` names the folder, not the variable.
        let raw = match raw.split_once('=') {
            Some((name, value)) if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                value.trim_matches(|c: char| matches!(c, '"' | '\''))
            }
            _ => raw,
        };
        let parts: Vec<&str> = match raw.split_once("://") {
            Some((_, address)) => {
                let host = address.split('/').next().unwrap_or("");
                vec![host, address.rsplit('/').next().unwrap_or("")]
            }
            None if looks_like_path(raw) => vec![raw.rsplit(['/', '\\']).next().unwrap_or("")],
            None => vec![raw],
        };
        for part in parts {
            for word in part.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3) {
                let lower = word.to_lowercase();
                let stem = lower.strip_suffix('s').filter(|s| s.chars().count() >= 3).unwrap_or(&lower).to_string();
                if !COMMON_WORDS.contains(&lower.as_str()) && !skip.contains(&lower) && !skip.contains(&stem) {
                    words.insert(stem);
                }
            }
        }
    }
    words
}
