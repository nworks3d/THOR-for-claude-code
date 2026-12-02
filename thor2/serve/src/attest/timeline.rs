//! The session timeline and the work clock cross-check, and the transcript files they read.

use super::*;

// ------------------------------------------ the work clock's cross-check
//
// The work clock lives in a sidecar any local process can
// write: zeroing a session's minutes there must not keep it from ever being
// asked for the evaluation. The session's own transcript says how long it
// really worked: Claude Code stamps every line with a `timestamp` and the
// working folder (`cwd`) it was written in. The Stop hook reads it once per
// Stop, bounded to the tail of each file, and takes the larger of the two.
// Forging a transcript is a forged artifact (N9); it can only ever make the
// ask come SOONER here, since only the larger number is used.

/// How much of each transcript file the work clock reads, from its end: one
/// bounded read per Stop, however long the session ran.
pub const TRANSCRIPT_TAIL_BYTES: u64 = 8 * 1024 * 1024;

/// One line of a session's transcript that carries a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedLine {
    pub unix: i64,
    /// The project the line was written in: its `cwd`, resolved. A line whose
    /// folder resolves to no project, or that names none, keeps the project of
    /// the line before it (the session's own fallback, D4); `None` when no
    /// line before it named one - such a line counts for any project.
    pub project: Option<String>,
    /// A prompt the user typed, so a turn began: a main-session user line
    /// whose content is text - not a tool result, a hook's feedback or a meta
    /// line.
    pub prompt: bool,
}

/// The fields of a transcript line the work clock reads; the rest is skipped
/// unparsed.
#[derive(serde::Deserialize)]
struct LineTimes {
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default, rename = "isSidechain")]
    sidechain: bool,
    #[serde(default, rename = "isMeta")]
    meta: bool,
    #[serde(default, rename = "isCompactSummary")]
    compact_summary: bool,
}

/// Whether a main-session `user` line is a typed prompt: its content is text
/// (a string, or text blocks and no tool result), and not the feedback a
/// Stop hook's block leaves.
fn is_typed_prompt(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
    let text = match v.get("message").and_then(|m| m.get("content")) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => {
            if blocks.iter().any(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result")) {
                return false;
            }
            blocks.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n")
        }
        _ => return false,
    };
    let text = text.trim_start();
    !text.is_empty() && !text.starts_with("Stop hook feedback") && !text.starts_with("[Request interrupted")
}

/// The main transcript of `session`: `named` (a hook payload's
/// `transcript_path`) when it is that session's own main file, else the one
/// `session_transcripts` finds under `root`.
pub fn main_transcript_of(named: Option<&Path>, root: Option<&Path>, session: &str) -> Option<PathBuf> {
    let own = |p: &Path| p.file_stem().and_then(|s| s.to_str()) == Some(session) && p.is_file();
    if let Some(path) = named.filter(|p| own(p)) {
        return Some(path.to_path_buf());
    }
    session_transcripts(root?, session).into_iter().find(|p| own(p))
}

/// The whole lines of the last `TRANSCRIPT_TAIL_BYTES` of a file, held as the bytes read: a line
/// is turned into text when it is looked at, so no copy of the tail is made per line.
pub(crate) struct Tail(Vec<u8>);

impl Tail {
    /// The lines, a line that is not valid UTF-8 read with its bad bytes replaced.
    pub(crate) fn lines(&self) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
        self.0.split(|b| *b == b'\n').filter(|line| !line.is_empty()).map(|line| String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line)))
    }
}

/// The last `TRANSCRIPT_TAIL_BYTES` of `file`, from the start of a whole line. Empty when the
/// file cannot be read.
pub(crate) fn tail_lines(file: &Path) -> Tail {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else { return Tail(Vec::new()) };
    let len = handle.metadata().map(|m| m.len()).unwrap_or(0);
    let cut = len > TRANSCRIPT_TAIL_BYTES;
    if cut && handle.seek(SeekFrom::Start(len - TRANSCRIPT_TAIL_BYTES)).is_err() {
        return Tail(Vec::new());
    }
    let mut bytes = Vec::new();
    if handle.take(TRANSCRIPT_TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return Tail(Vec::new());
    }
    if cut {
        // The first line is cut by the start of the read.
        let first_whole = bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |at| at + 1);
        bytes.drain(..first_whole);
    }
    Tail(bytes)
}

/// A search narrows the file to this many bytes before it reads on from there.
pub(crate) const SEARCH_SPAN_BYTES: u64 = 64 * 1024;

/// The time of the first line that has one at or after byte `offset` of `file` (a line cut by
/// the offset is skipped), `None` when no such line follows.
fn time_at(handle: &mut std::fs::File, offset: u64) -> Option<i64> {
    use std::io::{Seek, SeekFrom};
    handle.seek(SeekFrom::Start(offset)).ok()?;
    let mut reader = BufReader::with_capacity(64 * 1024, handle);
    let mut raw = Vec::new();
    if offset > 0 {
        reader.read_until(b'\n', &mut raw).ok()?;
    }
    // A line without a time (a snapshot, a summary) is passed over; a few are looked at, no more.
    for _ in 0..64 {
        raw.clear();
        if reader.read_until(b'\n', &mut raw).ok()? == 0 {
            return None;
        }
        let Ok(fields) = serde_json::from_slice::<LineTimes>(&raw) else { continue };
        if let Some(unix) = fields.timestamp.as_deref().and_then(crate::eval_filing::unix_of_timestamp) {
            return Some(unix);
        }
    }
    None
}

/// A byte offset in `file` at or before the first line timed at `since_unix` or later, close to
/// it: the lines of a transcript are in time order, so the file is halved until the span left is
/// `SEARCH_SPAN_BYTES`, and the start of that span is returned. 0 when the file cannot be read.
fn offset_before(file: &Path, since_unix: i64) -> u64 {
    use std::io::{Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else { return 0 };
    let len = handle.metadata().map(|m| m.len()).unwrap_or(0);
    let (mut low, mut high) = (0u64, len);
    while high - low > SEARCH_SPAN_BYTES {
        let middle = low + (high - low) / 2;
        match time_at(&mut handle, middle) {
            Some(unix) if unix < since_unix => low = middle,
            _ => high = middle,
        }
    }
    if low == 0 || handle.seek(SeekFrom::Start(low)).is_err() {
        return low;
    }
    // The span starts inside a line: the scan starts at the next line, the one it cuts is before.
    let mut cut = Vec::new();
    let skipped = BufReader::new(handle).read_until(b'\n', &mut cut).unwrap_or(0) as u64;
    (low + skipped).min(len)
}

/// The time and the working folder of the last line before byte `end` of `file` that has both,
/// read backward from `end` in chunks until one is found. `None` when no line before `end` has.
/// `end` is the start of a line.
fn last_cwd_before(file: &Path, end: u64) -> Option<(i64, String)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut handle = std::fs::File::open(file).ok()?;
    let finder = memchr::memmem::Finder::new(b"\"cwd\"");
    // `buf` holds the bytes [pos, end); the last `examined` of them were looked at already.
    let (mut pos, mut buf, mut examined) = (end, Vec::<u8>::new(), 0usize);
    while pos > 0 {
        let step = (256 * 1024u64).min(pos);
        pos -= step;
        let mut chunk = vec![0u8; step as usize];
        handle.seek(SeekFrom::Start(pos)).ok()?;
        handle.read_exact(&mut chunk).ok()?;
        chunk.extend_from_slice(&buf);
        buf = chunk;
        // The first line of the buffer may be cut by `pos`: it is looked at once it is whole.
        let from = if pos == 0 { 0 } else { buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1) };
        let upto = buf.len() - examined;
        if from < upto {
            for line in buf[from..upto].split(|b| *b == b'\n').rev() {
                if finder.find(line).is_none() {
                    continue;
                }
                let Ok(fields) = serde_json::from_slice::<LineTimes>(line) else { continue };
                let unix = fields.timestamp.as_deref().and_then(crate::eval_filing::unix_of_timestamp);
                if let (Some(unix), Some(cwd)) = (unix, fields.cwd) {
                    return Some((unix, cwd));
                }
            }
            examined = buf.len() - from;
        }
    }
    None
}

/// Every whole line of `file` from byte `offset` (the start of a line) to the end, one at a
/// time, so a long file is never held in memory.
fn for_each_line_from(file: &Path, offset: u64, each: &mut dyn FnMut(&str)) {
    use std::io::{Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else { return };
    if handle.seek(SeekFrom::Start(offset)).is_err() {
        return;
    }
    let mut reader = BufReader::with_capacity(256 * 1024, handle);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        if !matches!(reader.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
            return;
        }
        each(String::from_utf8_lossy(&raw).trim_end_matches(['\n', '\r']));
    }
}

/// Every timed line of `session`'s transcripts under `root` (its main file
/// and every subagent file, the tail of each), oldest first, each with the
/// project it was written in. Empty for a session that is not UUID-shaped or
/// has no transcript.
pub fn session_timeline(root: &Path, session: &str) -> Vec<TimedLine> {
    session_timeline_since(root, session, None)
}

/// How long before `since_unix` a helper's file may have been written last and still be read.
const TIMELINE_SINCE_MARGIN_SECS: i64 = 3600;

/// Whether `file` was last written before `unix`. `false` when that cannot be told.
fn written_before(file: &Path, unix: i64) -> bool {
    let modified = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let secs = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    secs.is_some_and(|secs| secs < unix)
}

/// `session_timeline`, for a reader that only counts what happened after `since_unix` (the
/// evaluation the work is counted from). A helper's file that was last written more than an hour
/// before that holds nothing it counts, so it is not opened: a long conversation has hundreds of
/// finished helpers, and reading the tail of each costs seconds at every Stop. The main file is always read, and `None` reads every file.
pub fn session_timeline_since(root: &Path, session: &str, since_unix: Option<i64>) -> Vec<TimedLine> {
    timeline_of(root, session, since_unix, false)
}

/// `session_timeline_since` for a reader that must see EVERY line after `since_unix`, however long
/// the file is (doctor's cross-check of the work clock). The Stop hook reads only the tail of a
/// file (`TRANSCRIPT_TAIL_BYTES`) to stay quick; a long session's file is far bigger, so a count
/// made from the tail alone is too low and doctor warned that the sidecar was wrong when it was
/// right (sidecar 484 min against about 200). Here each file is read from the first line at or
/// after `since_unix`, found by a binary search on the line times (`offset_before`).
pub fn session_timeline_after(root: &Path, session: &str, since_unix: i64) -> Vec<TimedLine> {
    timeline_of(root, session, Some(since_unix), true)
}

fn timeline_of(root: &Path, session: &str, since_unix: Option<i64>, whole: bool) -> Vec<TimedLine> {
    let mut raw: Vec<(i64, Option<String>, bool)> = Vec::new();
    for file in session_transcripts(root, session) {
        let main = file.file_stem().and_then(|s| s.to_str()) == Some(session);
        if !main && since_unix.is_some_and(|since| written_before(&file, since - TIMELINE_SINCE_MARGIN_SECS)) {
            continue;
        }
        // Where a read after `since` starts. A read that starts midway still knows where the
        // session was: the last working folder before the start is kept as a line of its own, so
        // the first lines count for the project a read from byte 0 gives them. That line is older
        // than `since`, so it counts no minute.
        let from = since_unix.filter(|_| whole).map(|since| offset_before(&file, since));
        if let Some((unix, cwd)) = from.and_then(|start| last_cwd_before(&file, start)) {
            raw.push((unix, Some(cwd), false));
        }
        let mut take = |line: &str| {
            let Ok(fields) = serde_json::from_str::<LineTimes>(line) else { return };
            let Some(unix) = fields.timestamp.as_deref().and_then(crate::eval_filing::unix_of_timestamp) else { return };
            let prompt = main
                && fields.kind.as_deref() == Some("user")
                && !fields.sidechain
                && !fields.meta
                && !fields.compact_summary
                && is_typed_prompt(line);
            raw.push((unix, fields.cwd, prompt));
        };
        match from {
            Some(start) => for_each_line_from(&file, start, &mut take),
            None => tail_lines(&file).lines().for_each(|line| take(&line)),
        }
    }
    raw.sort_by_key(|(unix, _, _)| *unix);
    let mut resolved: HashMap<String, Option<String>> = HashMap::new();
    let mut current: Option<String> = None;
    raw.into_iter()
        .map(|(unix, cwd, prompt)| {
            if let Some(cwd) = cwd {
                let project =
                    resolved.entry(cwd.clone()).or_insert_with(|| crate::project::resolve_project(Path::new(&cwd))).clone();
                if project.is_some() {
                    current = project;
                }
            }
            TimedLine { unix, project: current.clone(), prompt }
        })
        .collect()
}

/// Minutes of work in `project` a timeline shows since `since_unix` (the
/// project's newest valid evaluation; `None`: all of it): its lines of that
/// project (or of no known one), and every gap between two consecutive ones,
/// both after `since_unix`, that is under `EVAL_PAUSE_MINUTES` - the rule the
/// sidecar's own clock folds by. Several sessions' lines merged count a
/// parallel minute once.
pub fn minutes_in<'a>(lines: impl IntoIterator<Item = &'a TimedLine>, project: &str, since_unix: Option<i64>) -> i64 {
    let mut times: Vec<i64> = lines
        .into_iter()
        .filter(|l| l.project.as_deref().is_none_or(|p| p == project))
        .map(|l| l.unix)
        .filter(|t| since_unix.is_none_or(|since| *t > since))
        .collect();
    times.sort_unstable();
    let pause = crate::usefulness::EVAL_PAUSE_MINUTES * 60;
    let secs: i64 = times.windows(2).map(|w| w[1] - w[0]).filter(|gap| (0..pause).contains(gap)).sum();
    secs / 60
}

/// This session's own minutes in `project` since `since_unix`, from its
/// transcript tail under `root` - `minutes_in` of `session_timeline`.
pub fn session_minutes_from_transcript(root: &Path, session: &str, project: &str, since_unix: Option<i64>) -> i64 {
    minutes_in(&session_timeline(root, session), project, since_unix)
}

/// Whether the timeline shows a turn of the session that began in `project`
/// (or in no known project) before its newest turn: that turn ended with a
/// Stop, so the Stop now is not the session's first there (Q10).
pub fn earlier_turn_in(timeline: &[TimedLine], project: &str) -> bool {
    let prompts: Vec<&TimedLine> = timeline.iter().filter(|l| l.prompt).collect();
    prompts.len() >= 2
        && prompts[..prompts.len() - 1].iter().any(|l| l.project.as_deref().is_none_or(|p| p == project))
}

/// THE SESSION IS STILL IN ITS FIRST TURN AND HAS ONLY READ FILES
/// the weekly ask landed while the session was
/// reading a long routine for the first time).
///
/// The first Stop of a session is free (Q10), but a Stop that held the first
/// turn (any hold) makes the next Stop of that same turn the second one, and
/// that one could be asked. A session that has typed exactly ONE prompt and has
/// done nothing since but read (`Read`, `Grep`, `Glob`, `NotebookRead`) is
/// taking in what it was handed, not finishing work: the new ask waits for the
/// next Stop, where it is asked as before. An evaluation already open in the
/// session is never deferred (the caller's rule), and a turn with no tool call
/// at all is not "reading", so it is asked as before.
///
/// Fail-open toward asking: no readable main transcript, one longer than the
/// tail read (the first prompt may be cut off), a second typed prompt, a
/// compaction summary, or any other tool call all answer `false`.
pub fn first_turn_only_read(root: &Path, session: &str) -> bool {
    let Some(main) = session_transcripts(root, session).into_iter().find(|p| p.file_stem().and_then(|s| s.to_str()) == Some(session)) else {
        return false;
    };
    if std::fs::metadata(&main).map_or(true, |m| m.len() > TRANSCRIPT_TAIL_BYTES) {
        return false;
    }
    first_turn_only_read_in(tail_lines(&main).lines())
}

/// `first_turn_only_read` over the lines of the main transcript.
pub(crate) fn first_turn_only_read_in<L: AsRef<str>>(lines: impl IntoIterator<Item = L>) -> bool {
    let (mut prompts, mut calls) = (0, 0);
    for line in lines {
        let line = line.as_ref();
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if entry.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        if entry.get("isCompactSummary").and_then(|v| v.as_bool()) == Some(true) {
            return false;
        }
        match entry.get("type").and_then(|t| t.as_str()) {
            Some("user") if entry.get("isMeta").and_then(|v| v.as_bool()) != Some(true) && is_typed_prompt(line) => {
                prompts += 1;
                if prompts > 1 {
                    return false;
                }
            }
            Some("assistant") => {
                let blocks = entry.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array());
                for block in blocks.into_iter().flatten() {
                    if block.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
                        continue;
                    }
                    calls += 1;
                    if !matches!(block.get("name").and_then(|n| n.as_str()), Some("Read" | "Grep" | "Glob" | "NotebookRead")) {
                        return false;
                    }
                }
            }
            _ => {}
        }
    }
    prompts == 1 && calls > 0
}

/// Every project the timeline attributes a line to, in the order first seen.
pub fn projects_in(timeline: &[TimedLine]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in timeline.iter().filter_map(|l| l.project.as_ref()) {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}
