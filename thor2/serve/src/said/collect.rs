use super::*;

/// The owner's own text on one transcript line, or `None` when the line is not
/// a message he typed. Built on `attest::owner_text` (a user line whose origin
/// is human, not meta, not a sidechain, not a tool result, not a hook, task
/// notification, cross-session message or compaction summary, quoted and
/// fenced lines taken out) and drops what is left of system text: a reminder or
/// a command wrapper starts with a tag, a compaction summary with its own words.
pub(crate) fn owner_prompt(line: &str) -> Option<String> {
    let text = crate::attest::owner_text(line)?;
    let start = text.trim_start();
    if start.starts_with('<') || start.starts_with("This session is being continued") || start.starts_with("Caveat:") {
        return None;
    }
    Some(text)
}

pub(crate) fn tidy(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let blanked = crate::inventory::redact(&one_line);
    if blanked.chars().count() <= MESSAGE_CLIP_CHARS {
        return blanked;
    }
    let cut: String = blanked.chars().take(MESSAGE_CLIP_CHARS).collect();
    format!("{cut}...")
}

/// The working folders the first lines of a transcript name.
pub(crate) fn head_cwds(file: &Path) -> std::io::Result<Vec<String>> {
    use std::io::BufRead;
    let reader = std::io::BufReader::new(std::fs::File::open(file)?);
    let mut out: Vec<String> = Vec::new();
    for line in reader.split(b'\n').take(200) {
        let line = line?;
        if let Some(cwd) = serde_json::from_slice::<serde_json::Value>(&line).ok().and_then(|v| v.get("cwd").and_then(|c| c.as_str()).map(str::to_string)) {
            if !out.contains(&cwd) {
                out.push(cwd);
            }
        }
    }
    Ok(out)
}

/// The working folders the last `attest::TRANSCRIPT_TAIL_BYTES` of a
/// transcript name, found by their bytes (`"cwd"`, a colon, a string) so a tail
/// of megabytes is never parsed line by line.
pub(crate) fn tail_cwds(file: &Path) -> std::io::Result<Vec<String>> {
    let mut handle = std::fs::File::open(file)?;
    let len = handle.metadata()?.len();
    let span = len.min(crate::attest::TRANSCRIPT_TAIL_BYTES);
    handle.seek(SeekFrom::Start(len - span))?;
    let mut bytes = Vec::with_capacity(span as usize);
    handle.take(span).read_to_end(&mut bytes)?;
    let skip_space = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        i
    };
    let mut raw_seen: Vec<&[u8]> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for at in memchr::memmem::find_iter(&bytes, b"\"cwd\"") {
        let colon = skip_space(at + 5);
        if bytes.get(colon) != Some(&b':') {
            continue;
        }
        let open = skip_space(colon + 1);
        if bytes.get(open) != Some(&b'"') {
            continue;
        }
        let mut end = open + 1;
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        let Some(raw) = bytes.get(open..=end) else { break };
        if raw_seen.contains(&raw) {
            continue;
        }
        raw_seen.push(raw);
        if let Ok(cwd) = serde_json::from_slice::<String>(raw) {
            if !out.contains(&cwd) {
                out.push(cwd);
            }
        }
    }
    Ok(out)
}

/// Whether the transcript `file` is a session of `project`: a working folder
/// named in its first lines resolves to it, or else one named in its tail -
/// the same tail the work clock reads, so the list follows the work as the
/// ask does. A conversation that began in a folder of no project (the desktop
/// app's temporary one) and moved to a project later names that project only
/// further on: none of 228 messages of such a session
/// reached its project's list while the first folder alone decided.
pub(crate) fn session_of(file: &Path, project: &str, resolved: &mut HashMap<String, bool>) -> std::io::Result<bool> {
    let mut ours = |cwds: Vec<String>| {
        cwds.into_iter().any(|cwd| {
            *resolved.entry(cwd.clone()).or_insert_with(|| {
                crate::project::resolve_project(Path::new(&cwd)).is_some_and(|p| crate::project::same_project_name(&p, project))
            })
        })
    };
    if ours(head_cwds(file)?) {
        return Ok(true);
    }
    Ok(ours(tail_cwds(file)?))
}

/// The main transcripts under `root`: `<root>/<folder>/<session>.jsonl`, never
/// the helpers' files in the folders below them.
pub(crate) fn main_transcripts(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(folders) = std::fs::read_dir(root) else { return out };
    for folder in folders.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let Ok(files) = std::fs::read_dir(&folder) else { continue };
        out.extend(files.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "jsonl")));
    }
    out.sort();
    out
}

/// THE REFERENCE READER, kept only so a test or the comparison example can prove
/// that `collect_in` gives the same list: it reads every file whole. Never
/// called by THOR itself.
///
/// Every message the owner typed in the main sessions of `project` after
/// `since_ms` and at or before `until_ms`: 20 characters or longer, identical
/// texts once (the oldest), secrets blanked, oldest first. A session belongs to
/// every project a working folder in its first lines or its tail resolves to.
#[doc(hidden)]
pub fn collect_in_full(root: &Path, project: &str, since_ms: i64, until_ms: i64) -> Collected {
    let mut found: Vec<Said> = Vec::new();
    let mut unreadable = 0;
    let mut resolved: HashMap<String, bool> = HashMap::new();
    for file in main_transcripts(root) {
        // A file nobody wrote to since the window opened holds nothing in it.
        let modified = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        if modified.is_some_and(|m| m < since_ms) {
            continue;
        }
        match session_of(&file, project, &mut resolved) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => {
                unreadable += 1;
                continue;
            }
        }
        let Ok(bytes) = std::fs::read(&file) else {
            unreadable += 1;
            continue;
        };
        let content = String::from_utf8_lossy(&bytes);
        for line in content.lines() {
            let Some(text) = owner_prompt(line) else { continue };
            let Some(at_ms) = serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|v| v.get("timestamp").and_then(|t| t.as_str()).and_then(ms_of_timestamp))
            else {
                continue;
            };
            if at_ms <= since_ms || at_ms > until_ms {
                continue;
            }
            let said = tidy(&text);
            if said.chars().count() >= MIN_CHARS {
                found.push(Said { at_ms, text: said });
            }
        }
    }
    found.sort_by(|a, b| a.at_ms.cmp(&b.at_ms).then_with(|| a.text.cmp(&b.text)));
    let mut seen = std::collections::HashSet::new();
    found.retain(|s| seen.insert(s.text.clone()));
    Collected { list: found, unreadable }
}

// ------------------------------------------------- the fast, bounded reader
//
// WHAT IS DIFFERENT FROM `collect_in_full`, AND WHY THE LIST IS THE SAME.
// 1. A file is streamed line by line instead of being read whole and turned
//    into one big string. Lines are cut at the same `\n` (a trailing `\r` goes,
//    as `str::lines` does) and converted with the same lossy rule, so every line
//    is the same text.
// 2. A raw-byte test comes before any JSON parsing: `owner_text` only accepts a
//    line whose `type` is the string "user", which holds the bytes `"user"`, or
//    a message typed while a turn ran, an attachment of type `queued_command`,
//    which holds the bytes `"queued_command"` (the writer, JSON.stringify, never
//    escapes an ASCII letter). A line with neither is skipped unparsed. This is
//    the one assumption.
// 3. The window's upper end is applied when the list is assembled, not per
//    line, so what a file gave can be kept and reused (see 4); the assembly
//    filters, sorts and de-duplicates exactly as `collect_in_full` does, and
//    that result does not depend on the order files or lines were met in.
// 4. A time box. Every Stop that starts an evaluation reads under a deadline.
//    When it runs out, the progress (per file: the byte offset up to the last
//    whole line read, a hash of the first and of the last bytes before it, and
//    the messages found so far) goes to a sidecar file and the evaluation is not
//    started; the next Stop goes on from there. A file that shrank, or whose
//    guarded bytes changed, is read again from its start. The sidecar is only
//    ever used for the same window start and is removed when the list is whole,
//    so no partial list is ever frozen.
