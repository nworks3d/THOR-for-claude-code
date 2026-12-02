use super::*;

/// A transcript this large that holds no tool call of the known shape although
/// a call must be there (or holds calls in another shape) is format drift.
pub const DRIFT_MIN_BYTES: u64 = 64 * 1024;

/// What every turn says while the transcript is in a shape THOR cannot read
/// - the Stop hook and doctor alike.
pub const DRIFT_LINE: &str = "[THOR] this Claude Code version writes its transcript in a shape THOR cannot read, so no \
                              evaluation can be checked or counted until THOR is updated - tell the owner.";

/// The event that FILED `report_id` - the last write that made it an
/// evaluation report of its project (created it, or newly tagged it, or
/// moved it to another project) - with the item as that event wrote it.
pub fn filing_event(store: &EventStore, report_id: &str) -> Option<(Event, Item)> {
    model::store::filing_event(store, report_id)
}

/// Whether the transcript `files` hold tool calls THOR cannot read although one
/// must be there (D14): the transcript is large, no line is a tool call of the
/// known shape, and EITHER some line carries a tool call in another shape OR
/// the log proves the session made a THOR call (`made_a_thor_call`: a write
/// stamped by the tool server, whose call must be in the transcript). Size
/// plus "no tool call this turn" is NEVER drift: a chat-only turn of a real
/// session is large only because of the context injected into it, and holds
/// no tool call to read at all.
pub fn transcript_drifted(files: &[PathBuf], made_a_thor_call: impl FnOnce() -> bool) -> bool {
    large_enough_to_hold_calls(files)
        && !files.iter().any(|f| holds_a_known_tool_use(f))
        && (files.iter().any(|f| holds_an_unreadable_tool_use(f)) || made_a_thor_call())
}

/// Whether the transcript `files` hold no tool call THOR can read although the
/// log proves one was made (the filing call of an attested report): such a
/// transcript is large enough that it must hold it (D14).
pub(crate) fn filing_call_unreadable(files: &[PathBuf]) -> bool {
    large_enough_to_hold_calls(files) && !files.iter().any(|f| holds_a_known_tool_use(f))
}

pub(crate) fn large_enough_to_hold_calls(files: &[PathBuf]) -> bool {
    let bytes: u64 = files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
    bytes > DRIFT_MIN_BYTES
}

/// Whether session `session`'s own transcript under `root` holds tool calls in
/// a shape THOR cannot read - the Stop hook's per-turn question. A session with
/// no transcript at all is not drift.
pub fn session_drifted(db_path: &Path, root: Option<&Path>, session: &str) -> bool {
    let Some(root) = root else { return false };
    transcript_drifted(&attest::session_transcripts(root, session), || session_made_a_thor_call(db_path, session))
}

/// Whether the log holds a write of this session stamped by THOR's tool server
/// with a call id: a call the session's transcript must hold.
pub(crate) fn session_made_a_thor_call(db_path: &Path, session: &str) -> bool {
    let Ok(store) = crate::store_dir::open_existing(db_path) else { return false };
    store
        .events_of_kinds_in_session(model::store::ATTESTED_WRITE_KINDS, session)
        .is_ok_and(|writes| writes.iter().any(|w| attest::claim_of(w).is_ok()))
}

/// Whether `file` holds one line of the known shape: a `message.content`
/// array with a `tool_use` block carrying a string `id` and `name`.
pub(crate) fn holds_a_known_tool_use(file: &Path) -> bool {
    let Ok(handle) = std::fs::File::open(file) else { return false };
    crate::attest::text_lines(BufReader::new(handle)).filter(|line| line.contains("tool_use")).any(|line| {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { return false };
        v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()).is_some_and(|blocks| {
            blocks.iter().any(|b| {
                b.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                    && b.get("id").and_then(|i| i.as_str()).is_some()
                    && b.get("name").and_then(|n| n.as_str()).is_some()
            })
        })
    })
}

/// Whether `file` holds a line that IS a tool call by its structure - a JSON
/// key named `tool_use`, or a `type` of `tool_use` - or one that mentions a tool
/// call and does not parse as JSON at all. The word inside free text (injected
/// context, a pasted note) is neither: only structure counts.
pub(crate) fn holds_an_unreadable_tool_use(file: &Path) -> bool {
    let Ok(handle) = std::fs::File::open(file) else { return false };
    crate::attest::text_lines(BufReader::new(handle)).filter(|line| line.contains("tool_use")).any(|line| {
        match serde_json::from_str::<Value>(&line) {
            Ok(v) => has_tool_use_structure(&v),
            Err(_) => true,
        }
    })
}

pub(crate) fn has_tool_use_structure(v: &Value) -> bool {
    match v {
        Value::Object(map) => {
            map.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                || map.contains_key("tool_use")
                || map.values().any(has_tool_use_structure)
        }
        Value::Array(items) => items.iter().any(has_tool_use_structure),
        _ => false,
    }
}

/// The texts THOR's hook put in front of the session that can carry a start
/// note: a Stop block (`hook_blocking_error`), a UserPromptSubmit context (the
/// typed command) and the context of a Skill or SlashCommand call.
pub(crate) fn hook_texts(attachment: &Value) -> Vec<String> {
    let field = |key: &str| attachment.get(key).and_then(|v| v.as_str()).unwrap_or_default();
    let strings = |v: Option<&Value>| -> Vec<String> {
        match v {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        }
    };
    match (field("type"), field("hookEvent")) {
        ("hook_blocking_error", "Stop") => {
            let error = attachment.get("blockingError");
            match error.and_then(|e| e.get("blockingError")) {
                Some(inner) => strings(Some(inner)),
                None => strings(error),
            }
        }
        ("hook_additional_context", "UserPromptSubmit") => strings(attachment.get("content")),
        ("hook_additional_context", "PreToolUse")
            if matches!(field("hookName"), "PreToolUse:Skill" | "PreToolUse:SlashCommand") =>
        {
            strings(attachment.get("content"))
        }
        _ => Vec::new(),
    }
}

/// Whether the start note of `start` is in the transcript `files`: a hook
/// text carrying its opening sentence with THOR's record id.
pub fn start_note_shown(files: &[PathBuf], start: &EvaluationStart) -> bool {
    let opening =
        format!("[THOR] The evaluation of '{}' started at log position {} (", start.frozen.project, start.frozen.started_seq);
    let record = format!("THOR's record '{}'", start.id);
    files.iter().any(|file| {
        let Ok(handle) = std::fs::File::open(file) else { return false };
        crate::attest::text_lines(BufReader::new(handle)).filter(|line| line.contains("THOR's record")).any(|line| {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { return false };
            let Some(attachment) = v.get("attachment") else { return false };
            hook_texts(attachment).iter().any(|text| text.contains(&opening) && text.contains(&record))
        })
    })
}

/// The unix time of a transcript timestamp: `2026-09-28T10:00:00.123Z` or
/// the same without the fraction.
pub fn unix_of_timestamp(at: &str) -> Option<i64> {
    let whole = match at.split_once('.') {
        Some((head, _)) => format!("{head}Z"),
        None => at.to_string(),
    };
    crate::time::unix_from_iso8601(&whole)
}
