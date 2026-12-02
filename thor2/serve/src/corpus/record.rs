use super::*;

/// The replies a transcript holds, one per Stop the session made
/// (`stop_hook_summary`): the last thing the assistant said in the turn, the
/// owner's prompt that began it, the turn's tool-call list, and what THOR's
/// guard said at the time. For a machine that starts with an empty record: a
/// live Stop records its reply as the guard judges it (`record_reply`), this is
/// only the back-fill. What the guard said is whatever THOR text the Stop
/// hook left in the summary; the transcript does not say whether it held the
/// turn or only warned, so such a reply counts as one THOR spoke about.
pub fn read_replies(file: &Path, from: u64, max_bytes: u64, deadline: Option<Instant>, ctx: &FileCtx) -> std::io::Result<RepliesSlice> {
    let mut handle = std::fs::File::open(file)?;
    let len = handle.metadata()?.len();
    let mut start = if from > len { 0 } else { from };
    let mut skip_partial = false;
    if start == 0 && len > max_bytes {
        start = len - max_bytes;
        skip_partial = true;
    }
    handle.seek(SeekFrom::Start(start))?;
    let mut reader = std::io::BufReader::with_capacity(256 * 1024, handle);
    let mut buf: Vec<u8> = Vec::new();
    let mut at = start;
    if skip_partial {
        at += reader.read_until(b'\n', &mut buf)? as u64;
    }
    let mut out = RepliesSlice { complete: true, ..Default::default() };
    // The turn so far: its first line (the prompt) and every line that holds a
    // tool call, as the Response Guard reads a transcript.
    let mut turn: Vec<String> = Vec::new();
    let mut turn_start: Option<u64> = None;
    let mut message_id: Option<String> = None;
    let mut message_text: Vec<String> = Vec::new();
    let mut consumed = at;
    let mut lines = 0u32;
    loop {
        buf.clear();
        let line_start = consumed;
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        consumed += n as u64;
        lines += 1;
        if lines.is_multiple_of(256) && deadline.is_some_and(|d| Instant::now() >= d) {
            out.complete = false;
            consumed = turn_start.unwrap_or(line_start);
            break;
        }
        if n > MAX_LINE_BYTES {
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        let wants = line.contains("\"type\":\"user\"")
            || line.contains("\"type\":\"assistant\"")
            || line.contains("\"stop_hook_summary\"");
        if !wants {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("user") => {
                if crate::respond::owner_prompt_of(&v).is_some() {
                    turn = vec![line.trim_end().to_string()];
                    turn_start = Some(line_start);
                    message_id = None;
                    message_text.clear();
                }
            }
            Some("assistant") => {
                let message = v.get("message");
                let id = message.and_then(|m| m.get("id")).and_then(|i| i.as_str()).or_else(|| v.get("uuid").and_then(|u| u.as_str()));
                let Some(blocks) = message.and_then(|m| m.get("content")).and_then(|c| c.as_array()) else { continue };
                if id.map(str::to_string) != message_id {
                    message_id = id.map(str::to_string);
                    message_text.clear();
                }
                for block in blocks {
                    if block.get("type").and_then(|t| t.as_str()) == Some("text") {
                        if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                            message_text.push(t.to_string());
                        }
                    }
                }
                if line.contains("\"tool_use\"") && !turn.is_empty() {
                    turn.push(line.trim_end().to_string());
                }
            }
            _ if v.get("subtype").and_then(|s| s.as_str()) == Some("stop_hook_summary") => {
                let reply = message_text.join("\n");
                if !reply.trim().is_empty() && !turn.is_empty() {
                    let joined = turn.join("\n");
                    let prompt = crate::respond::last_user_prompt(&joined).unwrap_or_default();
                    let commands = crate::respond::turn_commands(&joined);
                    let said: Vec<String> = v
                        .get("hookErrors")
                        .and_then(|e| e.as_array())
                        .map(|all| all.iter().filter_map(|e| e.as_str()).filter(|e| e.contains("[THOR")).map(str::to_string).collect())
                        .unwrap_or_default();
                    let t = v.get("timestamp").and_then(|t| t.as_str()).and_then(crate::eval_filing::unix_of_timestamp).unwrap_or(0);
                    let cwd = v.get("cwd").and_then(|c| c.as_str()).unwrap_or_default();
                    let sidechain = v.get("isSidechain").and_then(|s| s.as_bool()).unwrap_or(false);
                    let mut row = reply_row(&ReplyJudged { t, session: &ctx.session, subagent: ctx.agent || sidechain, owner_reads: false, cwd, reply: &reply, prompt: &prompt, commands: &commands, held: !said.is_empty(), warn: false, why: &said.join("  ||  ") });
                    row.b.clear(); // read back from a transcript: the build that judged it is unknown
                    if !v.get("sessionId").and_then(|s| s.as_str()).unwrap_or_default().is_empty() {
                        row.s = v["sessionId"].as_str().unwrap_or_default().chars().take(8).collect();
                    }
                    out.replies.push(row);
                }
                turn.clear();
                turn_start = None;
                message_text.clear();
                message_id = None;
            }
            _ => {}
        }
    }
    out.end = match turn_start {
        // A turn that has not ended: read from its start next time.
        Some(open) if !turn.is_empty() => open,
        _ => consumed,
    };
    Ok(out)
}

/// Back-fill the replies of `files` into the replies sidecar, resuming each
/// from its cursor. Returns how many replies were recorded.
pub fn backfill_replies(db: &Path, root: &Path, files: &[PathBuf], budget: Duration, now: i64) -> (usize, bool) {
    if crate::store_dir::is_held(&replies_path(db)) || !crate::plan::recording_on(db) {
        return (0, true);
    }
    let deadline = Instant::now() + budget;
    let mut cursor = load_cursor(db);
    let project_of = |dir: &Path| crate::project::resolve_project(dir);
    let mut lines: Vec<String> = Vec::new();
    let mut complete = true;
    let mut changed = false;
    for file in files {
        if Instant::now() >= deadline {
            complete = false;
            break;
        }
        let key = format!("replies:{}", file.to_string_lossy());
        let known = cursor.files.get(&key).cloned().unwrap_or_default();
        let ctx = FileCtx {
            session: session_of_path(file),
            agent: is_agent_file(file),
            folder: folder_name(root, file),
            project_of: &project_of,
            fallback: None,
            build: String::new(),
        };
        let Ok(slice) = read_replies(file, known.off, 256 * 1024 * 1024, Some(deadline), &ctx) else { continue };
        complete &= slice.complete;
        for row in &slice.replies {
            if let Ok(line) = serde_json::to_string(row) {
                lines.push(line);
            }
        }
        changed |= slice.end != known.off || known.at == 0;
        cursor.files.insert(key, FileCursor { off: slice.end, at: now, project: None });
    }
    let count = lines.len();
    append(&replies_path(db), &lines, REPLIES_CAP_BYTES, now);
    if changed {
        save_cursor(db, &cursor, now);
    }
    (count, complete)
}

// --------------------------------------------------------------- recording

/// What a recording pass did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub files: usize,
    pub calls: usize,
    /// Every file was read to its end.
    pub complete: bool,
}

pub(crate) fn folder_name(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .ok()
        .and_then(|rest| rest.components().next())
        .and_then(|c| c.as_os_str().to_str())
        .unwrap_or_default()
        .to_string()
}

/// The settings of one recording pass (`record_files`).
#[derive(Clone, Copy)]
pub struct FilesPass<'a> {
    pub fallback_project: Option<&'a str>,
    pub build: &'a str,
    /// How many bytes a file with no cursor yet is read from its end.
    pub first_read_bytes: u64,
    pub budget: Duration,
}

/// Record the new tool calls of `files` (transcript files under `root`),
/// resuming each from its cursor, for at most `budget`.
pub fn record_files(db: &Path, root: &Path, files: &[PathBuf], pass: &FilesPass, now: i64) -> Recorded {
    let FilesPass { fallback_project, build, first_read_bytes, budget } = *pass;
    let mut recorded = Recorded { complete: true, ..Default::default() };
    if crate::store_dir::is_held(&calls_path(db)) || !crate::plan::recording_on(db) {
        return recorded;
    }
    let deadline = Instant::now() + budget;
    let mut cursor = load_cursor(db);
    let project_of = |dir: &Path| crate::project::resolve_project(dir);
    let mut lines: Vec<String> = Vec::new();
    let mut written: HashSet<String> = HashSet::new();
    // A call older than the window is never written (a back-fill reads files that hold older ones).
    let keep_from = now - KEEP_DAYS * 86_400;
    let mut changed = false;
    for file in files {
        if Instant::now() >= deadline {
            recorded.complete = false;
            break;
        }
        let key = file.to_string_lossy().to_string();
        let known = cursor.files.get(&key).cloned().unwrap_or_default();
        let ctx = FileCtx {
            session: session_of_path(file),
            agent: is_agent_file(file),
            folder: folder_name(root, file),
            project_of: &project_of,
            fallback: fallback_project.map(str::to_string),
            build: build.to_string(),
        };
        let Ok(slice) = read_slice(file, known.off, first_read_bytes, Some(deadline), &ctx, known.project.clone()) else {
            continue;
        };
        recorded.files += 1;
        recorded.complete &= slice.complete;
        // A call two transcripts both hold (a resumed session copies the lines
        // before it) is written once.
        let before = lines.len();
        for row in slice.calls.iter().filter(|c| c.t >= keep_from && written.insert(c.id.clone())).chain(slice.patches.iter()) {
            if let Ok(line) = serde_json::to_string(row) {
                lines.push(line);
            }
        }
        recorded.calls += lines.len() - before;
        if slice.end != known.off || known.at == 0 {
            changed = true;
        }
        cursor.files.insert(key, FileCursor { off: slice.end, at: now, project: slice.project });
    }
    append(&calls_path(db), &lines, CALLS_CAP_BYTES, now);
    if changed {
        save_cursor(db, &cursor, now);
    }
    recorded
}

/// At a Stop: record what the session's transcripts hold that is new. The
/// files are the session's own - its main transcript and every subagent's -
/// found the way the Stop's other readers find them.
pub fn record_session(
    db: &Path,
    session_id: &str,
    named_transcript: Option<&Path>,
    transcripts_root: Option<&Path>,
    fallback_project: Option<&str>,
    now: i64,
) -> Recorded {
    let Some(root) = transcripts_root else { return Recorded { complete: true, ..Default::default() } };
    let mut files = crate::attest::session_transcripts(root, session_id);
    if let Some(named) = named_transcript {
        if named.is_file() && !files.iter().any(|f| f == named) {
            files.push(named.to_path_buf());
        }
    }
    record_files(db, root, &files, &FilesPass { fallback_project, build: crate::BUILD_ID, first_read_bytes: FIRST_READ_BYTES, budget: Duration::from_millis(STOP_BUDGET_MS) }, now)
}

/// What a backfill did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Backfilled {
    pub files_total: usize,
    pub files_read: usize,
    pub calls: usize,
    pub replies: usize,
    pub complete: bool,
}

/// Read every transcript of the last `KEEP_DAYS` days under `root` into the
/// corpus, resuming where an earlier backfill or Stop stopped. For a machine
/// that starts with nothing: after it, the corpus holds what the transcripts
/// still hold. At most `budget`; run it again to finish.
pub fn backfill(db: &Path, root: &Path, budget: Duration, now: i64) -> Backfilled {
    let mut files: Vec<PathBuf> = Vec::new();
    let Ok(folders) = std::fs::read_dir(root) else { return Backfilled { complete: true, ..Default::default() } };
    let from = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs((now - KEEP_DAYS * 86_400).max(0) as u64);
    for folder in folders.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let mut found = Vec::new();
        crate::attest::walk_jsonl(&folder, &mut found, 0);
        files.extend(found.into_iter().filter(|f| std::fs::metadata(f).and_then(|m| m.modified()).is_ok_and(|m| m >= from)));
    }
    let mut out = Backfilled { files_total: files.len(), complete: true, ..Default::default() };
    // In slices of 40 files, so the cursor is saved as it goes and a budget
    // that ends mid-way loses nothing.
    let deadline = Instant::now() + budget;
    for chunk in files.chunks(40) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            out.complete = false;
            break;
        }
        let done = record_files(db, root, chunk, &FilesPass { fallback_project: None, build: "", first_read_bytes: 256 * 1024 * 1024, budget: left }, now);
        out.files_read += done.files;
        out.calls += done.calls;
        if !done.complete {
            out.complete = false;
            break;
        }
        let (replies, replies_complete) =
            backfill_replies(db, root, chunk, deadline.saturating_duration_since(Instant::now()), now);
        out.replies += replies;
        if !replies_complete {
            out.complete = false;
            break;
        }
    }
    out
}
