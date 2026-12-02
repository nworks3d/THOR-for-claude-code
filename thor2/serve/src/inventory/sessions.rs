use super::*;

/// The text with every real secret token (the same shapes the write gate
/// refuses in a note) replaced.
pub fn redact(text: &str) -> String {
    let found = model::secrets::find(text);
    if found.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut at = 0;
    for f in found {
        out.push_str(&text[at..f.start]);
        out.push_str("[secret removed]");
        at = f.end;
    }
    out.push_str(&text[at..]);
    out
}

pub(crate) fn clip(text: &str, max: usize) -> String {
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let one_line = redact(&one_line);
    if one_line.chars().count() <= max {
        return one_line;
    }
    let cut: String = one_line.chars().take(max).collect();
    format!("{cut}...")
}

// ------------------------------------------------------------- transcripts

/// One parsed line of interest from a transcript.
pub(crate) enum Event {
    Prompt { text: String, ts: String },
    Reply { text: String },
    Tool { name: String, detail: String, written: Option<String> },
}

pub(crate) fn text_of_prompt(content: &serde_json::Value) -> Option<String> {
    let raw = match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) => {
            // A tool result is not something the person typed.
            if items.iter().any(|i| i.get("type").and_then(|t| t.as_str()) == Some("tool_result")) {
                return None;
            }
            items
                .iter()
                .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|i| i.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => return None,
    };
    let trimmed = raw.trim();
    // System text: reminders, slash-command echoes, interruptions, caveats.
    if trimmed.is_empty() || trimmed.starts_with('<') || trimmed.starts_with("Caveat:") || trimmed.starts_with("[Request interrupted") {
        return None;
    }
    Some(trimmed.to_string())
}

pub(crate) fn tool_detail(name: &str, input: &serde_json::Value) -> (String, Option<String>) {
    let s = |k: &str| input.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let path = s("file_path").or_else(|| s("notebook_path"));
    let written = if matches!(name, "Write" | "Edit" | "MultiEdit" | "NotebookEdit") { path.clone() } else { None };
    let detail = path
        .or_else(|| s("path"))
        .or_else(|| s("command").map(|c| clip(&c, 80)))
        .or_else(|| s("pattern"))
        .or_else(|| s("url"))
        .or_else(|| s("description"))
        .unwrap_or_default();
    (detail, written)
}

pub(crate) fn events_of_line(v: &serde_json::Value) -> Vec<Event> {
    let mut out = Vec::new();
    if v.get("isSidechain").and_then(|b| b.as_bool()) == Some(true) || v.get("isMeta").and_then(|b| b.as_bool()) == Some(true) {
        return out;
    }
    let ts = v.get("timestamp").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let Some(message) = v.get("message") else { return out };
    match v.get("type").and_then(|t| t.as_str()) {
        Some("user") => {
            if let Some(text) = message.get("content").and_then(text_of_prompt) {
                out.push(Event::Prompt { text, ts });
            }
        }
        Some("assistant") => {
            if let Some(items) = message.get("content").and_then(|c| c.as_array()) {
                for item in items {
                    match item.get("type").and_then(|t| t.as_str()) {
                        Some("text") => {
                            if let Some(t) = item.get("text").and_then(|t| t.as_str()).filter(|t| !t.trim().is_empty()) {
                                out.push(Event::Reply { text: t.to_string() });
                            }
                        }
                        Some("tool_use") => {
                            let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                            let (detail, written) = tool_detail(&name, item.get("input").unwrap_or(&serde_json::Value::Null));
                            out.push(Event::Tool { name, detail, written });
                        }
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// The `cwd` and timestamp of a line, whatever its type.
pub(crate) fn cwd_and_ts(v: &serde_json::Value) -> (Option<String>, Option<String>) {
    (v.get("cwd").and_then(|c| c.as_str()).map(str::to_string), v.get("timestamp").and_then(|c| c.as_str()).map(str::to_string))
}

/// What one transcript says, or `None` when it holds no prompt of the person
/// (a session that only ran a helper, or an empty file).
pub fn read_session(file: &Path) -> Option<(String, SessionInfo)> {
    let content = std::fs::read_to_string(file).ok()?;
    let mut cwd: Option<String> = None;
    let mut first: Option<String> = None;
    let mut last: Option<String> = None;
    let mut first_prompt = String::new();
    let mut prompts = 0usize;
    let mut files: Vec<String> = Vec::new();
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let (c, ts) = cwd_and_ts(&v);
        // The LAST folder the transcript records: a conversation that moved to
        // another folder mid-way belongs to where it ended up.
        if c.is_some() {
            cwd = c;
        }
        if let Some(ts) = ts.filter(|t| t.get(..10).is_some()) {
            if first.as_ref().is_none_or(|f| ts < *f) {
                first = Some(ts.clone());
            }
            if last.as_ref().is_none_or(|l| ts > *l) {
                last = Some(ts);
            }
        }
        for event in events_of_line(&v) {
            match event {
                Event::Prompt { text, .. } => {
                    prompts += 1;
                    if first_prompt.is_empty() {
                        first_prompt = clip(&text, PROMPT_CHARS);
                    }
                }
                Event::Tool { written: Some(p), .. } if Path::new(&p).is_absolute() && !files.contains(&p) => {
                    files.push(p);
                }
                _ => {}
            }
        }
    }
    if prompts == 0 {
        return None;
    }
    let id = file.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let files: Vec<WrittenFile> = files.into_iter().map(|p| WrittenFile { exists: Path::new(&p).exists(), at_risk: is_at_risk(Path::new(&p)), path: p }).collect();
    let info = SessionInfo {
        session_id: id,
        file: file.display().to_string(),
        first: first.as_deref().and_then(|t| t.get(..10)).unwrap_or("").to_string(),
        last: last.as_deref().and_then(|t| t.get(..10)).unwrap_or("").to_string(),
        prompts,
        first_prompt,
        files,
        files_left_out: 0,
    };
    Some((cwd.unwrap_or_default(), info))
}

/// Where Claude Code keeps the transcripts: `<config folder>/projects`, the
/// config folder being `CLAUDE_CONFIG_DIR` when it is set and `<home>/.claude`
/// otherwise (`crate::claude_dirs`). The variable counts only when `home`
/// is this process's own home folder: a home named by hand (`--home`, a test)
/// is looked at as it is, and never at the transcripts of whoever runs the program.
pub fn default_projects_dir(home: &Path) -> PathBuf {
    let own_home = crate::claude_dirs::home_dir().is_some_and(|own| norm(&own) == norm(home));
    let config_dir = if own_home { crate::claude_dirs::config_dir_var() } else { None };
    crate::claude_dirs::projects_dir_from(config_dir.as_deref(), Some(home.as_os_str())).unwrap_or_else(|| home.join(".claude").join("projects"))
}

pub(crate) fn transcript_files(projects_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(projects_dir) else { return out };
    for d in dirs.flatten() {
        let p = d.path();
        if !p.is_dir() {
            continue;
        }
        if let Ok(files) = std::fs::read_dir(&p) {
            for f in files.flatten() {
                let fp = f.path();
                if fp.extension().is_some_and(|e| e == "jsonl") && fp.is_file() {
                    out.push(fp);
                }
            }
        }
    }
    out.sort();
    out
}

/// The inventory of every earlier session found under `projects_dir`, for a
/// person whose home folder is `home`.
pub fn inventory(projects_dir: &Path, home: &Path) -> Inventory {
    let mut all: Vec<(String, SessionInfo)> = Vec::new();
    for file in transcript_files(projects_dir) {
        if let Some((cwd, info)) = read_session(&file) {
            // Sessions that ran inside a program's own folders (application
            // data, Claude's settings) are not the person's work.
            if !cwd.is_empty() && source_system_place(home, Path::new(&cwd)).is_some() {
                continue;
            }
            all.push((cwd, info));
        }
    }
    let sessions_found = all.len();
    // Not in order first (the ones to put in order), newest first inside each
    // half, then keep the cap: no unordered session is left out while an
    // ordered one is listed.
    let mut keyed: Vec<(bool, String, SessionInfo)> = all.into_iter().map(|(cwd, info)| (classify(home, Path::new(&cwd)).0, cwd, info)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.2.last.cmp(&a.2.last)).then_with(|| a.2.session_id.cmp(&b.2.session_id)));
    let dropped = keyed.split_off(keyed.len().min(MAX_SESSIONS));
    let sessions_left_out = dropped.len();
    let sessions_left_out_ordered = dropped.iter().filter(|d| d.0).count();
    let sessions_left_out_unordered = sessions_left_out - sessions_left_out_ordered;
    let all: Vec<(String, SessionInfo)> = keyed.into_iter().map(|(_, cwd, info)| (cwd, info)).collect();

    let mut by_folder: BTreeMap<String, FolderInfo> = BTreeMap::new();
    let mut loose: Vec<WrittenFile> = Vec::new();
    // Folders (by key) where some session wrote a file that still exists.
    let mut has_existing: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (cwd, mut info) in all {
        // Only a file that still sits in the app's temporary workspace (marked AT
        // RISK) is something to move out of it.
        if info.files.iter().any(|f| f.exists && f.at_risk) {
            has_existing.insert(norm(Path::new(&cwd)));
        }
        for f in &info.files {
            let parent = Path::new(&f.path).parent().map(Path::to_path_buf).unwrap_or_default();
            // A file that is gone is not loose any more (it was moved or deleted).
            if f.exists && broad_place(home, &parent).is_some_and(|w| w != "drive root") && !loose.iter().any(|l| l.path == f.path) {
                loose.push(f.clone());
            }
        }
        if info.files.len() > MAX_FILES {
            info.files_left_out = info.files.len() - MAX_FILES;
            info.files.truncate(MAX_FILES);
        }
        let key = norm(Path::new(&cwd));
        let entry = by_folder.entry(key).or_insert_with(|| {
            let dir = Path::new(&cwd);
            let (ordered, why) = classify(home, dir);
            FolderInfo { folder: cwd.clone(), folder_exists: dir.is_dir(), ordered, why_not_ordered: why, without_folder: is_app_scratch(dir), nothing_to_move: false, sessions: Vec::new() }
        });
        entry.sessions.push(info);
    }
    for (key, f) in by_folder.iter_mut() {
        f.nothing_to_move = f.without_folder && !has_existing.contains(key);
    }
    let mut folders: Vec<FolderInfo> = by_folder.into_values().collect();
    // Not in order first; inside each half, the busiest folder first.
    folders.sort_by(|a, b| b.without_folder.cmp(&a.without_folder).then(a.ordered.cmp(&b.ordered)).then(b.sessions.len().cmp(&a.sessions.len())).then(a.folder.cmp(&b.folder)));
    let loose_files_left_out = loose.len().saturating_sub(MAX_FILES);
    loose.truncate(MAX_FILES);
    Inventory { sessions_found, sessions_left_out, sessions_left_out_unordered, sessions_left_out_ordered, folders, loose_files: loose, loose_files_left_out, vanished: Vec::new(), snapshot_unreadable: false }
}

/// A folder is in order when it is a git repository or already a THOR project
/// or topic folder; the broad places never are.
pub(crate) fn classify(home: &Path, dir: &Path) -> (bool, Option<String>) {
    if dir.as_os_str().is_empty() {
        return (false, Some("no folder recorded".to_string()));
    }
    if is_app_scratch(dir) {
        return (false, Some("no folder".to_string()));
    }
    if let Some(w) = broad_place(home, dir) {
        return (false, Some(w));
    }
    if crate::project::git_root(dir).is_some() || crate::project::plain_root(dir).is_some() {
        return (true, None);
    }
    (false, Some("no project".to_string()))
}

// ------------------------------------------------------------ the loose-file snapshot
