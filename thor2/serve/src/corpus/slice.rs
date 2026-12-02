use super::*;

/// Where one transcript file was read to, and the project the line before the
/// next one belonged to (a line of a folder that resolves to none keeps the
/// project of the line before it, as the work clock does).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCursor {
    pub off: u64,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Cursor {
    #[serde(default)]
    pub(crate) files: BTreeMap<String, FileCursor>,
}

pub(crate) fn load_cursor(db: &Path) -> Cursor {
    std::fs::read_to_string(cursor_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn save_cursor(db: &Path, cursor: &Cursor, now: i64) {
    let path = cursor_path(db);
    if crate::store_dir::is_held(&path) {
        return;
    }
    let from = now - (KEEP_DAYS + 1) * 86_400;
    let kept = Cursor { files: cursor.files.iter().filter(|(_, c)| c.at >= from).map(|(k, v)| (k.clone(), v.clone())).collect() };
    if let Ok(text) = serde_json::to_string(&kept) {
        let _ = crate::store_dir::write(&path, text);
    }
}

/// What a reader needs to know about the file it reads.
pub struct FileCtx<'a> {
    /// The first 8 characters of the session id, when the file's name gives it.
    pub session: String,
    /// Made by a subagent (an `agent-<id>.jsonl` file, or under `subagents`).
    pub agent: bool,
    /// The name of the transcript's project folder.
    pub folder: String,
    /// The project of a folder (`project::resolve_project`, or a test's).
    pub project_of: &'a dyn Fn(&Path) -> Option<String>,
    /// The project to fall back on when a line's folder has none and no line
    /// before it had.
    pub fallback: Option<String>,
    /// The build to stamp the calls with: the running one at a Stop, empty
    /// for a back-fill.
    pub build: String,
}

/// What reading one slice of a transcript gave.
#[derive(Debug, Default)]
pub struct Slice {
    pub calls: Vec<CallRow>,
    /// Results (and hook attachments) whose call is not in this slice.
    pub patches: Vec<CallRow>,
    /// Where the next read starts.
    pub end: u64,
    pub project: Option<String>,
    /// The whole available file was read (no time ran out).
    pub complete: bool,
}

/// The first 8 characters of a session id found in a transcript file's path:
/// the file's own stem, or - for a subagent's file - the folder of its session.
pub(crate) fn session_of_path(file: &Path) -> String {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    if crate::attest::is_uuid_shaped(stem) {
        return stem.chars().take(8).collect();
    }
    file.ancestors()
        .skip(1)
        .filter_map(|a| a.file_name().and_then(|n| n.to_str()))
        .find(|n| crate::attest::is_uuid_shaped(n))
        .map(|n| n.chars().take(8).collect())
        .unwrap_or_default()
}

pub(crate) fn is_agent_file(file: &Path) -> bool {
    file.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.starts_with("agent-"))
        || file.components().any(|c| c.as_os_str() == "subagents")
}

pub(crate) fn text_of_result(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => {
            blocks.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// The rules a hook refusal names, `[THOR] rule <id>` once per rule, and
/// whether the result is a hook refusal at all.
pub(crate) fn refusal_of(text: &str) -> (Vec<String>, bool) {
    let head: String = text.trim_start().chars().take(120).collect();
    if !(head.starts_with("PreToolUse:") && head.contains("hook error")) {
        return (Vec::new(), false);
    }
    let mut rules: Vec<String> = Vec::new();
    for paragraph in text.split("\n\n") {
        let paragraph = paragraph.trim_start();
        let paragraph = paragraph.split_once("hook error:").map_or(paragraph, |(_, rest)| rest.trim_start());
        if let Some(id) = crate::absent_guard::rule_id_of(paragraph) {
            if !rules.iter().any(|r| r == id) {
                rules.push(id.to_string());
            }
        }
    }
    (rules, true)
}

/// Read `file` from `from` (at most `max_bytes` of it when it is read for the
/// first time) into calls. Only complete lines are consumed: a line still
/// being written is left for the next read.
/// Open a transcript at `from` (from the start when the file got shorter), reading at most the
/// last `max_bytes` of it on a first read. Returns the reader and the offset it stands at; when
/// the start is cut into the middle of a line, that partial line is skipped.
pub(crate) fn open_at(file: &Path, from: u64, max_bytes: u64) -> std::io::Result<(std::io::BufReader<std::fs::File>, u64)> {
    let mut handle = std::fs::File::open(file)?;
    let len = handle.metadata()?.len();
    let mut start = if from > len { 0 } else { from };
    let mut skip_partial = false;
    if start == 0 && len > max_bytes {
        start = len - max_bytes;
        skip_partial = true;
    }
    handle.seek(SeekFrom::Start(start))?;
    let mut reader = std::io::BufReader::with_capacity(READ_BUFFER_BYTES, handle);
    let mut at = start;
    if skip_partial {
        at += reader.read_until(b'\n', &mut Vec::new())? as u64;
    }
    Ok((reader, at))
}

pub fn read_slice(
    file: &Path,
    from: u64,
    max_bytes: u64,
    deadline: Option<Instant>,
    ctx: &FileCtx,
    start_project: Option<String>,
) -> std::io::Result<Slice> {
    let (mut reader, mut consumed) = open_at(file, from, max_bytes)?;
    let mut buf: Vec<u8> = Vec::new();
    let mut slice = Slice { project: start_project, complete: true, ..Default::default() };
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut folders: HashMap<String, Option<String>> = HashMap::new();
    let mut lines = 0u32;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        if buf.last() != Some(&b'\n') {
            break; // a line still being written
        }
        lines += 1;
        // The time ran out: this line was read but not used, so it is not
        // consumed - the next read starts at it.
        if lines.is_multiple_of(LINES_PER_CLOCK_CHECK) && deadline.is_some_and(|d| Instant::now() >= d) {
            slice.complete = false;
            break;
        }
        consumed += n as u64;
        if n > MAX_LINE_BYTES {
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        if !(line.contains("\"tool_use\"") || line.contains("\"tool_result\"") || line.contains("hook_additional_context")) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let t = v.get("timestamp").and_then(|t| t.as_str()).and_then(crate::eval_filing::unix_of_timestamp).unwrap_or(0);
        let cwd = v.get("cwd").and_then(|c| c.as_str()).unwrap_or_default().to_string();
        if !cwd.is_empty() {
            let found = folders
                .entry(cwd.clone())
                .or_insert_with(|| (ctx.project_of)(&nearest_existing(Path::new(&cwd)).unwrap_or_else(|| PathBuf::from(&cwd))))
                .clone();
            if found.is_some() {
                slice.project = found;
            }
        }
        if let Some(attachment) = v.get("attachment") {
            let of = attachment.get("toolUseID").and_then(|t| t.as_str()).unwrap_or_default();
            if !of.is_empty()
                && attachment.get("type").and_then(|t| t.as_str()) == Some("hook_additional_context")
                && attachment.get("hookEvent").and_then(|t| t.as_str()) == Some("PreToolUse")
            {
                match index.get(of) {
                    Some(&i) => slice.calls[i].h = true,
                    None => slice.patches.push(CallRow { h: true, ..patch_row(of, t) }),
                }
            }
        }
        let Some(blocks) = v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()) else { continue };
        for block in blocks {
            match block.get("type").and_then(|t| t.as_str()) {
                Some("tool_use") => {
                    let Some(id) = block.get("id").and_then(|i| i.as_str()) else { continue };
                    let tool = block.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string();
                    let mut cut = false;
                    let mut input = scrubbed(block.get("input").unwrap_or(&Value::Null), clip_for(&tool), &mut cut);
                    if input.to_string().len() > MAX_ROW_BYTES {
                        input = Value::Null;
                        cut = true;
                    }
                    let project = slice.project.clone().or_else(|| ctx.fallback.clone());
                    let row = CallRow {
                        k: "c".to_string(),
                        id: id.to_string(),
                        t,
                        s: ctx.session.clone(),
                        a: ctx.agent,
                        tool,
                        d: project.is_none().then(|| ctx.folder.clone()).filter(|f| !f.is_empty()),
                        p: project,
                        cwd: cwd.clone(),
                        input,
                        r: Vec::new(),
                        oth: false,
                        ok: None,
                        h: false,
                        cut,
                        b: ctx.build.clone(),
                    };
                    index.insert(id.to_string(), slice.calls.len());
                    slice.calls.push(row);
                }
                Some("tool_result") => {
                    let Some(id) = block.get("tool_use_id").and_then(|i| i.as_str()) else { continue };
                    let is_error = block.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false);
                    let (rules, hook) = if is_error { refusal_of(&text_of_result(block.get("content"))) } else { (Vec::new(), false) };
                    let target = match index.get(id) {
                        Some(&i) => &mut slice.calls[i],
                        None => {
                            slice.patches.push(patch_row(id, t));
                            slice.patches.last_mut().expect("just pushed")
                        }
                    };
                    // A background start (`run_in_background`) answers only that it
                    // STARTED: its outcome is unknown, never a pass.
                    target.ok = if !is_error && started_in_background(&target.input) { None } else { Some(!is_error) };
                    for rule in rules {
                        if !target.r.contains(&rule) {
                            target.r.push(rule);
                        }
                    }
                    target.oth |= hook && target.r.is_empty();
                }
                _ => {}
            }
        }
    }
    slice.end = consumed;
    Ok(slice)
}

/// Whether a call's input asks to run in the background (a boolean, or its
/// text form, which Claude Code also writes).
pub fn started_in_background(input: &Value) -> bool {
    match input.get("run_in_background") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

pub(crate) fn patch_row(id: &str, t: i64) -> CallRow {
    CallRow {
        k: "r".to_string(),
        id: id.to_string(),
        t,
        s: String::new(),
        a: false,
        tool: String::new(),
        cwd: String::new(),
        p: None,
        d: None,
        input: Value::Null,
        r: Vec::new(),
        oth: false,
        ok: None,
        h: false,
        cut: false,
        b: String::new(),
    }
}

/// `path`, or the nearest folder above it that exists.
pub fn nearest_existing(path: &Path) -> Option<PathBuf> {
    let mut current = path.to_path_buf();
    loop {
        if current.is_dir() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

// ------------------------------------------------- replies, read back from a transcript

/// What reading the replies of a transcript gave.
#[derive(Debug, Default)]
pub struct RepliesSlice {
    pub replies: Vec<ReplyRow>,
    /// Where the next read starts: the end of the file, or - when a turn is
    /// still open - the start of that turn, so it is read whole next time.
    pub end: u64,
    pub complete: bool,
}
