//! Reading a session transcript: which files belong to a session, and finding the tool call and its
//! result for a given id.

use super::*;

/// When `path` was last written, in unix milliseconds; `None` when that cannot be read.
pub fn modified_unix_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

/// `modified_unix_ms` in unix seconds.
pub fn modified_unix(path: &Path) -> Option<i64> {
    modified_unix_ms(path).map(|ms| ms / 1000)
}

/// Whether `s` has the shape of a Claude Code session id: 8-4-4-4-12
/// hexadecimal digits. Only such a session can have a transcript, and only
/// such an id is ever built into a path.
pub fn is_uuid_shaped(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8usize, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Every transcript file of `session` under `root`: the main file
/// `<root>/<folder>/<session>.jsonl` of every project folder, plus every
/// `.jsonl` under `<root>/<folder>/<session>/`, recursively (subagents and
/// workflow agents). Found by the session id alone; empty for an id that is
/// not UUID-shaped, so a crafted id can never walk anywhere else.
pub fn session_transcripts(root: &Path, session: &str) -> Vec<PathBuf> {
    if !is_uuid_shaped(session) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let Ok(folders) = std::fs::read_dir(root) else { return out };
    let mut folders: Vec<PathBuf> = folders.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    folders.sort();
    for folder in folders {
        let main = folder.join(format!("{session}.jsonl"));
        if main.is_file() {
            out.push(main);
        }
        walk_jsonl(&folder.join(session), &mut out, 0);
    }
    out
}

/// How many folders deep a session's own folder is searched for helpers' transcripts: far deeper
/// than helpers nest, so it only stops a folder loop (a link back to a parent).
const WALK_MAX_DEPTH: usize = 16;

/// Every `.jsonl` file under `dir`, sorted, at most `WALK_MAX_DEPTH` folders deep.
pub(crate) fn walk_jsonl(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > WALK_MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk_jsonl(&path, out, depth + 1);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

/// One tool call as the transcript holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct CallInTranscript {
    pub name: String,
    pub input: Value,
    /// Every result recorded for it: (is_error, content as text).
    pub results: Vec<(bool, String)>,
    /// Every result line's own `timestamp` (Claude Code stamps each line),
    /// with the result's text: (text, timestamp). A result line without one
    /// is left out here.
    pub result_times: Vec<(String, String)>,
    /// The text of every PreToolUse `hook_additional_context` attachment
    /// recorded for it - what THOR's hook said while letting it through.
    pub markers: Vec<String>,
    /// The file the tool_use line is in.
    pub file: PathBuf,
    /// The agent that made the call: the line's own `agentId`, else the id in
    /// an `agent-<id>.jsonl` file name; `None` for the main session.
    pub agent_id: Option<String>,
}

/// What the transcript files say about tool call `id`.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Nothing,
    Call(CallInTranscript),
    /// Two different calls (name or input) under the one id: never attested.
    Conflicting,
}

/// The text of a `tool_result` block's content: a string, or the text of
/// every text block in an array.
pub(crate) fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => {
            blocks.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// The text of an attachment's `content`: a string, or every string in an
/// array.
fn attachment_text(content: Option<&Value>) -> Vec<String> {
    match content {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

/// The agent a call in `file` was made by: the line's `agentId`, else the id
/// in an `agent-<id>.jsonl` file name.
fn agent_of(line: &Value, file: &Path) -> Option<String> {
    if let Some(agent) = line.get("agentId").and_then(|a| a.as_str()).filter(|a| !a.is_empty()) {
        return Some(agent.to_string());
    }
    let stem = file.file_stem()?.to_str()?;
    stem.strip_prefix("agent-").filter(|a| !a.is_empty()).map(str::to_string)
}

/// One tool_use block as a scan found it: name, input, file, agent.
type UseLine = (String, Value, PathBuf, Option<String>);

/// What one scan collected for one id: tool_use blocks, results and hook
/// markers, each keyed by the line's `uuid` (plus the block's index), so a
/// copied line counts once.
#[derive(Default)]
pub(crate) struct Collected {
    uses: HashMap<String, UseLine>,
    results: HashMap<String, (bool, String)>,
    result_times: HashMap<String, (String, String)>,
    markers: HashMap<String, Vec<String>>,
}

/// Collect every line in `files` about one of `ids`, structurally - see this
/// module's doc comment. `wanted` is the cheap filter a line must pass before
/// it is parsed at all; a line counts only when a block's own `id` /
/// `tool_use_id` field, or an attachment's `toolUseID`, is one of `ids`.
pub(crate) fn scan(files: &[PathBuf], ids: &HashSet<&str>, wanted: impl Fn(&str) -> bool) -> HashMap<String, Collected> {
    scan_from(files, ids, wanted, None)
}

/// `scan`, reading only the last `tail` bytes of each file when one is given (the line the
/// read starts in the middle of does not parse and is skipped).
pub(crate) fn scan_from(files: &[PathBuf], ids: &HashSet<&str>, wanted: impl Fn(&str) -> bool, tail: Option<u64>) -> HashMap<String, Collected> {
    let mut out: HashMap<String, Collected> = HashMap::new();
    for file in files {
        let Ok(mut handle) = std::fs::File::open(file) else { continue };
        if let Some(tail) = tail {
            let len = handle.metadata().map(|m| m.len()).unwrap_or(0);
            if len > tail && std::io::Seek::seek(&mut handle, std::io::SeekFrom::Start(len - tail)).is_err() {
                continue;
            }
        }
        for line in text_lines(BufReader::new(handle)) {
            if !wanted(&line) {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let uuid = v.get("uuid").and_then(|u| u.as_str()).unwrap_or_default().to_string();
            if let Some(attachment) = v.get("attachment") {
                let of = attachment.get("toolUseID").and_then(|t| t.as_str()).unwrap_or_default();
                if ids.contains(of)
                    && attachment.get("type").and_then(|t| t.as_str()) == Some("hook_additional_context")
                    && attachment.get("hookEvent").and_then(|t| t.as_str()) == Some("PreToolUse")
                {
                    let seen = out.entry(of.to_string()).or_default();
                    seen.markers.insert(uuid.clone(), attachment_text(attachment.get("content")));
                }
            }
            let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()) else {
                continue;
            };
            for (i, block) in blocks.iter().enumerate() {
                let key = format!("{uuid}#{i}");
                match block.get("type").and_then(|t| t.as_str()) {
                    Some("tool_use") => {
                        let Some(id) = block.get("id").and_then(|b| b.as_str()).filter(|id| ids.contains(id)) else {
                            continue;
                        };
                        let name = block.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string();
                        let input = block.get("input").cloned().unwrap_or(Value::Null);
                        let agent = agent_of(&v, file);
                        out.entry(id.to_string()).or_default().uses.insert(key, (name, input, file.clone(), agent));
                    }
                    Some("tool_result") => {
                        let Some(id) = block.get("tool_use_id").and_then(|b| b.as_str()).filter(|id| ids.contains(id))
                        else {
                            continue;
                        };
                        let is_error = block.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false);
                        let text = result_text(block.get("content"));
                        let seen = out.entry(id.to_string()).or_default();
                        if let Some(at) = v.get("timestamp").and_then(|t| t.as_str()) {
                            seen.result_times.insert(key.clone(), (text.clone(), at.to_string()));
                        }
                        seen.results.insert(key, (is_error, text));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// Claude Code writes one tool call twice: the assistant entry keeps the
/// input as typed (`noise: true`, `tags: ["a"]`), a later api-request copy
/// keeps scalars as strings (`"noise": "true"`) and lists and objects as their
/// JSON text (`"tags": "[\"a\"]"`, in `api-request-blob`
/// records). The two are the same call.
fn scalars_as_text(v: &Value) -> Value {
    match v {
        Value::Bool(b) => Value::String(b.to_string()),
        Value::Number(n) => Value::String(n.to_string()),
        Value::String(s) => json_text(s).map_or_else(|| v.clone(), |parsed| scalars_as_text(&parsed)),
        Value::Array(a) => Value::Array(a.iter().map(scalars_as_text).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), scalars_as_text(v))).collect()),
        other => other.clone(),
    }
}

fn same_input(a: &Value, b: &Value) -> bool {
    a == b || scalars_as_text(a) == scalars_as_text(b)
}

/// Whether the transcript's `input` and the arguments the tool server got
/// (`digest`, from `args_digest`) are the same call. The transcript may hold
/// only the api-request copy with scalars as text (`"noise": "true"`) while
/// the server got `noise: true`, so a scalar written as text counts as equal.
pub(crate) fn input_matches_digest(input: &Value, digest: &str) -> bool {
    model::store::args_digest(input) == digest || model::store::args_digest(&text_as_scalars(input)) == digest
}

/// A string that is the JSON text of a list or an object, parsed. Any other
/// string (plain text, a number, "true") is left alone.
pub(crate) fn json_text(s: &str) -> Option<Value> {
    if !s.starts_with('[') && !s.starts_with('{') {
        return None;
    }
    serde_json::from_str::<Value>(s).ok().filter(|p| p.is_array() || p.is_object())
}

/// The inverse of `scalars_as_text`: `"true"`, `"false"`, a whole number and
/// the JSON text of a list or object become the value they spell.
fn text_as_scalars(v: &Value) -> Value {
    match v {
        Value::String(s) if s == "true" => Value::Bool(true),
        Value::String(s) if s == "false" => Value::Bool(false),
        Value::String(s) => match (json_text(s), s.parse::<i64>()) {
            (Some(parsed), _) => text_as_scalars(&parsed),
            (None, Ok(n)) if n.to_string() == *s => Value::from(n),
            _ => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(text_as_scalars).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), text_as_scalars(v))).collect()),
        other => other.clone(),
    }
}

/// One id's scan, as a `Found`.
pub(crate) fn found_of(collected: Option<Collected>) -> Found {
    let Some(collected) = collected else { return Found::Nothing };
    let mut uses: Vec<(String, UseLine)> = collected.uses.into_iter().collect();
    uses.sort_by(|a, b| a.0.cmp(&b.0));
    let mut distinct: Vec<UseLine> = Vec::new();
    for (_, call) in uses {
        if !distinct.iter().any(|d| d.0 == call.0 && same_input(&d.1, &call.1)) {
            distinct.push(call);
        }
    }
    match distinct.len() {
        0 => Found::Nothing,
        1 => {
            let (name, input, file, agent_id) = distinct.remove(0);
            let mut results: Vec<(bool, String)> = collected.results.into_values().collect();
            results.sort();
            results.dedup();
            let mut result_times: Vec<(String, String)> = collected.result_times.into_values().collect();
            result_times.sort();
            result_times.dedup();
            let mut markers: Vec<String> = collected.markers.into_values().flatten().collect();
            markers.sort();
            markers.dedup();
            Found::Call(CallInTranscript { name, input, results, result_times, markers, file, agent_id })
        }
        _ => Found::Conflicting,
    }
}

/// Look tool call `id` up in `files`, structurally - see this module's doc
/// comment. A line is parsed only when its text holds the id at all (the
/// cheap filter); it counts only when a block's own `id` / `tool_use_id`
/// field (or an attachment's `toolUseID`) equals it.
pub fn find_call(files: &[PathBuf], id: &str) -> Found {
    let ids: HashSet<&str> = [id].into_iter().collect();
    found_of(scan(files, &ids, |line| line.contains(id)).remove(id))
}

/// `find_call` for many ids in ONE read of the files: a Stop that verifies a
/// whole evaluation's worth of writes must not read a long session's
/// transcripts once per write. A line is parsed only when it can hold a tool
/// call, a result or a hook attachment at all.
pub fn find_calls(files: &[PathBuf], ids: &HashSet<&str>) -> HashMap<String, Found> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let mut collected = scan(files, ids, |line| {
        line.contains("\"tool_use\"") || line.contains("\"tool_result\"") || line.contains("hook_additional_context")
    });
    ids.iter().map(|id| (id.to_string(), found_of(collected.remove(*id)))).collect()
}

/// A slash-normalised path, for comparing a refused file with a call's own.
fn slashed(path: &str) -> String {
    path.replace('\\', "/")
}

/// Whether the call in the transcript is the call that was refused: the
/// refusal is filed under the command for a shell call, the file for a file
/// write (relative to the checkout when it lies inside it), and the tool name
/// for a call with neither.
pub(crate) fn same_call(name: &str, input: &Value, target: &str) -> bool {
    if let Some(command) = input.get("command").and_then(|c| c.as_str()) {
        // The log keeps a command with its likely secrets redacted.
        return command == target || crate::deliver::redact_secrets(command) == target;
    }
    if let Some(file) = input.get("file_path").and_then(|f| f.as_str()) {
        let (file, target) = (slashed(file), slashed(target));
        return file == target || file.ends_with(&format!("/{}", target.trim_start_matches("./")));
    }
    name == target
}
