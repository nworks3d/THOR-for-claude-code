use super::*;

/// Whether this copy has a replica connector WIRED: the copy marker's
/// `connector` (any text), else a `thor` tool server of Claude Code's
/// `~/.claude.json` that is an http one. A connector added in claude.ai is in
/// neither place - `session_has_connector` sees that one.
pub fn connector_configured(db: &Path) -> bool {
    let named = thor_core::copy_mode::read_marker(db).connector.is_some_and(|c| !c.trim().is_empty());
    named || crate::plan::default_claude_json().is_some_and(|path| connector_in(&path))
}

/// `connector_configured`, for one Claude Code config file.
pub fn connector_in(claude_json: &Path) -> bool {
    let Some(root) = std::fs::read_to_string(claude_json).ok().and_then(|t| serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&t)).ok()) else { return false };
    root.get("mcpServers")
        .and_then(|servers| servers.get("thor"))
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str)
        .is_some_and(|url| url.starts_with("http://") || url.starts_with("https://"))
}

/// The THOR tools that name a THOR server on their own: the writes, and the
/// code tools and the library tool no other memory server has.
pub(crate) const THOR_TOOLS: &[&str] = &["remember", "revise", "retract", "mark", "pin", "unpin", "resolve", "shelve", "where_used", "search_code", "outline", "library"];

pub(crate) fn is_thor_tool(name: &str) -> bool {
    name.rsplit_once("__").is_some_and(|(server, tool)| server.starts_with("mcp__") && THOR_TOOLS.contains(&tool))
}

/// WHETHER THIS SESSION HAS THE REPLICA CONNECTOR'S TOOLS, from its own
/// transcript (a hook cannot ask Claude Code what tools a session has). Any of:
/// a call of a THOR tool; a result saying "queued for the main machine (...)"
/// (the replica's own reply); or a tool list (`deferred_tools_delta`) naming
/// THOR's `remember` and `where_used` on one server. A tool of a session whose
/// tools are not deferred leaves no trace until it is used, so such a session
/// is not asked before then.
pub fn session_has_connector(files: &[PathBuf]) -> bool {
    use std::io::BufReader;
    for file in files {
        let Ok(handle) = std::fs::File::open(file) else { continue };
        for line in attest::text_lines(BufReader::new(handle)) {
            if !line.contains("mcp__") && !line.contains(QUEUED_PREFIX) {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if lists_thor_tools(&v) {
                return true;
            }
            let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { continue };
            for block in blocks {
                let kind = block.get("type").and_then(Value::as_str);
                let called = kind == Some("tool_use") && block.get("name").and_then(Value::as_str).is_some_and(is_thor_tool);
                let queued = kind == Some("tool_result") && attest::result_text(block.get("content")).contains(QUEUED_PREFIX);
                if called || queued {
                    return true;
                }
            }
        }
    }
    false
}

/// A `deferred_tools_delta` attachment (Claude Code's list of the tools a
/// session has, written when they are announced) that names `remember` and
/// `where_used` of one MCP server.
pub(crate) fn lists_thor_tools(line: &Value) -> bool {
    let Some(attachment) = line.get("attachment").filter(|a| a.get("type").and_then(Value::as_str) == Some("deferred_tools_delta")) else { return false };
    let Some(names) = attachment.get("addedNames").and_then(Value::as_array) else { return false };
    let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
    let servers_with = |tool: &str| -> HashSet<&str> { names.iter().filter_map(|n| n.strip_suffix(tool)?.strip_suffix("__")).collect() };
    let withwhere = servers_with("where_used");
    servers_with("remember").iter().any(|server| server.starts_with("mcp__") && withwhere.contains(server))
}

// ------------------------------------------------- the copy reading its transcript

/// A THOR write the session made, as its transcript holds it.
#[derive(Debug, Clone)]
pub(crate) struct QueuedWrite {
    tool_use_id: String,
    tool: String,
    input: Value,
    capture_id: String,
    result_at: Option<String>,
}

/// What the transcript says about the weekly-check report of the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filing {
    /// No filing call of an evaluation report in the session.
    None,
    /// A filing call whose result is not on disk yet.
    Pending,
    /// A filing call with a result that names its queue capture.
    Found(Box<CopyAttestation>),
}

/// How many of the session's other queued writes an attestation names: enough to show what the
/// session did besides the report, without growing the proof of a long session.
const COVERED_LISTED: usize = 40;

/// The THOR write calls of the session's transcripts, in order, one per tool
/// use id: (id, tool name as the transcript spells it, input).
pub(crate) fn thor_write_calls(files: &[PathBuf]) -> Vec<(String, String, Value)> {
    use std::io::BufReader;
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for file in files {
        let Ok(handle) = std::fs::File::open(file) else { continue };
        for line in attest::text_lines(BufReader::new(handle)) {
            if !line.contains("\"tool_use\"") || !line.contains("mcp__") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { continue };
            for block in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")) {
                let name = block.get("name").and_then(Value::as_str).unwrap_or_default();
                let Some(id) = block.get("id").and_then(Value::as_str) else { continue };
                if attest::write_tool(name).is_some() && seen.insert(id.to_string()) {
                    out.push((id.to_string(), name.to_string(), block.get("input").cloned().unwrap_or(Value::Null)));
                }
            }
        }
    }
    out
}

/// The capture id in a connector reply: "queued for the main machine (<tool>,
/// capture <id>)".
pub(crate) fn capture_in(reply: &str, tool: &str) -> Option<String> {
    let at = reply.find(QUEUED_PREFIX)? + QUEUED_PREFIX.len();
    let inner = reply[at..].split(')').next()?;
    let (named, id) = inner.split_once(", capture ")?;
    (named.trim() == tool && !id.trim().is_empty()).then(|| id.trim().to_string())
}

pub(crate) fn is_report_filing(tool: &str, input: &Value) -> bool {
    tool == "remember"
        && input.get("kind").and_then(Value::as_str) == Some("report")
        && input.get("tags").and_then(Value::as_array).is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(REPORT_TAG)))
}

/// Read the session's transcripts for its weekly-check report of `project`
/// (any project when `project` is `None`) and build the attestation of it.
pub fn find_filing(files: &[PathBuf], session: &str, project: Option<&str>) -> Filing {
    let calls = thor_write_calls(files);
    if calls.is_empty() {
        return Filing::None;
    }
    let ids: HashSet<&str> = calls.iter().map(|(id, _, _)| id.as_str()).collect();
    let found = attest::find_calls(files, &ids);
    let mut pending = false;
    let mut queued: Vec<QueuedWrite> = Vec::new();
    for (id, name, input) in &calls {
        let tool = attest::write_tool(name).unwrap_or_default().to_string();
        let Some(attest::Found::Call(call)) = found.get(id) else { continue };
        if call.name != *name || call.input != *input {
            continue;
        }
        let ok_results: Vec<&String> = call.results.iter().filter(|(is_error, _)| !is_error).map(|(_, t)| t).collect();
        let Some(capture_id) = ok_results.iter().find_map(|t| capture_in(t, &tool)) else {
            if call.results.is_empty() && is_report_filing(&tool, input) {
                pending = true;
            }
            continue;
        };
        let result_at = call.result_times.iter().find(|(text, _)| text.contains(&capture_id)).map(|(_, at)| at.clone());
        queued.push(QueuedWrite { tool_use_id: id.clone(), tool, input: input.clone(), capture_id, result_at });
    }
    let filing = queued
        .iter()
        .rev()
        .find(|w| is_report_filing(&w.tool, &w.input) && project.is_none_or(|p| w.input.get("project").and_then(Value::as_str) == Some(p)));
    let Some(filing) = filing else {
        return if pending { Filing::Pending } else { Filing::None };
    };
    let text = |key: &str| filing.input.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let Some(attested_at) = filing.result_at.clone() else { return Filing::Pending };
    let covered = queued
        .iter()
        .filter(|w| w.tool_use_id != filing.tool_use_id)
        .take(COVERED_LISTED)
        .map(|w| Covered {
            tool: w.tool.clone(),
            id: w.input.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
            capture_id: w.capture_id.clone(),
        })
        .collect();
    Filing::Found(Box::new(
        CopyAttestation {
            v: ATTESTATION_VERSION,
            session: session.to_string(),
            project: text("project"),
            report: text("id"),
            tool_use_id: filing.tool_use_id.clone(),
            capture_id: filing.capture_id.clone(),
            text_sha256: text_digest(&text("text")),
            attested_at,
            covered,
            seal: String::new(),
        }
        .sealed(),
    ))
}

// ---------------------------------------------------------- the copy's own state
