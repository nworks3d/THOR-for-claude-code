//! Hook faults and note reads found in a transcript, and recording them once.

use super::*;

/// The environment variable a test sets to move the clock a failure is judged settled by forward
/// by that many seconds, so a test need not wait for the real settle time. Read only by a build
/// with the `test-support` feature, so a release build has no such seam.
#[cfg(feature = "test-support")]
pub const TEST_SETTLE_ADVANCE_ENV: &str = "THOR_TEST_SETTLE_ADVANCE_SECS";

/// Now in milliseconds, the moment a failure is judged settled against (`hook_faults::faults_in_file_from`).
fn settle_now_ms() -> i64 {
    let now_ms = crate::time::now_unix().saturating_mul(1000);
    #[cfg(feature = "test-support")]
    if let Some(advance) = std::env::var(TEST_SETTLE_ADVANCE_ENV).ok().and_then(|v| v.parse::<i64>().ok()) {
        return now_ms.saturating_add(advance.saturating_mul(1000));
    }
    now_ms
}

/// Every THOR hook of `session` that Claude Code could not start, as its
/// transcripts under `crate::claude_dirs::projects_dir()` record it (`hook_faults`), written to
/// the log once each. Runs at the main session's Stop and never holds a turn:
/// it is how a failure THOR itself could not report reaches the log, and so the
/// evaluation's machine section. Returns how many it recorded.
pub fn record_hook_faults(store: &mut EventStore, session: &str) -> usize {
    record_hook_faults_until(store, session, crate::claude_dirs::projects_dir().as_deref(), &|| true, &crate::hook_faults::machine_was_stopping_near)
}

/// `record_hook_faults` against the transcripts under `root`, with the machine's own log passed in
/// (`machine_stopping_near`: `true` = the machine logged a shutdown, restart or sleep near that unix
/// second, `hook_faults::machine_was_stopping_near` in production).
pub fn record_hook_faults_in(store: &mut EventStore, session: &str, root: Option<&Path>, machine_stopping_near: &dyn Fn(i64) -> bool) -> usize {
    record_hook_faults_until(store, session, root, &|| true, machine_stopping_near)
}

/// `record_hook_faults_in` that asks `more` before each transcript file and stops
/// at the first `false`: a file left unread is read at the next Stop, because
/// each failure is recorded once whenever it is found.
pub fn record_hook_faults_until(
    store: &mut EventStore,
    session: &str,
    root: Option<&Path>,
    more: &dyn Fn() -> bool,
    machine_stopping_near: &dyn Fn(i64) -> bool,
) -> usize {
    let Some(root) = root else { return 0 };
    let mut recorded = 0;
    // Each file is read from where the last Stop stopped (`transcript_cursor`).
    let mut cursors = crate::transcript_cursor::Cursors::load(store);
    for file in session_transcripts(root, session) {
        if !more() {
            break;
        }
        recorded += scan_hook_faults_file(store, session, &file, &mut cursors, settle_now_ms(), machine_stopping_near);
    }
    cursors.save();
    recorded
}

/// One transcript file of `session`, read from its cursor: the failures found are written to the
/// log, the cursor (and what the next scan must know) is moved on.
fn scan_hook_faults_file(
    store: &mut EventStore,
    session: &str,
    file: &Path,
    cursors: &mut crate::transcript_cursor::Cursors,
    now_ms: i64,
    machine_stopping_near: &dyn Fn(i64) -> bool,
) -> usize {
    let Some(seen) = crate::transcript_cursor::stamp(file) else { return 0 };
    let start = cursors.start("hook_faults", file);
    let mut carry = cursors.carry("hook_faults", file, start);
    let (faults, end) = crate::hook_faults::faults_in_file_from(file, start, &mut carry, now_ms, machine_stopping_near);
    let mut recorded = 0;
    for found in faults {
        let written = model::store::record_hook_fault(store, session, SystemActor::new(ATTESTER_ACTOR), &found.fault);
        if matches!(written, Ok(Some(_))) {
            recorded += 1;
        }
    }
    carry.session = session.to_string();
    cursors.set("hook_faults", file, seen, end);
    cursors.set_carry("hook_faults", file, carry);
    recorded
}

/// The failures of THOR's own hooks that a scan held back for being too young to settle (see
/// `hook_faults::faults_in_file_from`) and that have settled since, of ANY session: a failure that
/// was the very last line of a session whose Stop never comes again is found by the next hook call
/// of another session, a Stop or a session start, not only by its own session's next Stop. Cheap
/// when nothing is held: the small cursor file is read and nothing else. Returns how many it recorded.
pub fn record_held_hook_faults(store: &mut EventStore) -> usize {
    record_held_hook_faults_with(store, settle_now_ms(), &crate::hook_faults::machine_was_stopping_near)
}

/// `record_held_hook_faults` at the time `now_ms` (milliseconds), with the machine's own log passed in.
pub fn record_held_hook_faults_with(store: &mut EventStore, now_ms: i64, machine_stopping_near: &dyn Fn(i64) -> bool) -> usize {
    let mut cursors = crate::transcript_cursor::Cursors::load(store);
    let held = cursors.settled_holds("hook_faults", now_ms);
    let mut recorded = 0;
    for (file, session) in held {
        recorded += scan_hook_faults_file(store, &session, &file, &mut cursors, now_ms, machine_stopping_near);
    }
    cursors.save();
    recorded
}

/// `record_held_hook_faults` for a call that has no store open: nothing is opened unless a held
/// failure has settled.
pub fn record_held_hook_faults_at(db: &Path) -> usize {
    let cursors = crate::transcript_cursor::Cursors::load_beside(Some(db));
    if cursors.settled_holds("hook_faults", settle_now_ms()).is_empty() {
        return 0;
    }
    match crate::store_dir::open_existing(db) {
        Ok(mut store) if !crate::store_dir::is_held(db) => record_held_hook_faults(&mut store),
        _ => 0,
    }
}

/// The lines of `file` that hold `needle`, each with the byte position it starts at, from byte `start` (the start of a line), also answering
/// where the last COMPLETE line ends: a last line without its newline may still
/// be growing, so the next read starts at its front. A line that is not valid UTF-8
/// is read with its bad bytes replaced; it never ends the read. `None` when the file
/// cannot be opened or read.
pub(crate) fn lines_containing_from(file: &Path, needle: &[u8], start: u64) -> Option<(Vec<(u64, String)>, u64)> {
    use std::io::{Seek, SeekFrom};
    let mut handle = std::fs::File::open(file).ok()?;
    if start > 0 {
        handle.seek(SeekFrom::Start(start)).ok()?;
    }
    let finder = memchr::memmem::Finder::new(needle);
    let mut reader = BufReader::with_capacity(256 * 1024, handle);
    let mut raw = Vec::new();
    let mut found = Vec::new();
    let mut at = start;
    let mut end = start;
    loop {
        raw.clear();
        if reader.read_until(b'\n', &mut raw).ok()? == 0 {
            return Some((found, end));
        }
        if raw.last() == Some(&b'\n') {
            end = at + raw.len() as u64;
        }
        let line = raw.strip_suffix(b"\n").unwrap_or(&raw);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if finder.find(line).is_some() {
            found.push((at, String::from_utf8_lossy(line).into_owned()));
        }
        at += raw.len() as u64;
    }
}

/// How far after a call's own line its result is looked for: Claude Code writes the result
/// right behind the call (the hook's two attachment lines lie between), so a few megabytes are
/// far more than enough and a long transcript is never read twice over for one `get`.
const RESULT_WINDOW_BYTES: u64 = 8 * 1024 * 1024;

/// The results (is_error, text) the transcript `file` holds for the call `tool_use_id`, looked
/// for in the `RESULT_WINDOW_BYTES` after byte position `from`. Empty while the call has no result
/// on disk yet.
fn results_after(file: &Path, from: u64, tool_use_id: &str) -> Vec<(bool, String)> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else { return Vec::new() };
    if handle.seek(SeekFrom::Start(from)).is_err() {
        return Vec::new();
    }
    let finder = memchr::memmem::Finder::new(tool_use_id.as_bytes());
    let mut reader = BufReader::with_capacity(256 * 1024, handle.take(RESULT_WINDOW_BYTES));
    let mut raw = Vec::new();
    loop {
        raw.clear();
        if !matches!(reader.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
            return Vec::new();
        }
        if finder.find(&raw).is_none() {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<Value>(&raw) else { continue };
        let found: Vec<(bool, String)> = line
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result") && b.get("tool_use_id").and_then(|t| t.as_str()) == Some(tool_use_id))
            .map(|b| (b.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false), result_text(b.get("content"))))
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
}

/// Every `get` of a note that `session`'s main transcript holds, written to the log
/// once each (`model::store::record_note_read`), with the time of its line. The
/// weekly evaluation counts a useful mark on a pinned note only after the session
/// read the note this way (`model::store::evaluation_reread_owed`). Runs at the
/// session's Stop and never holds a turn. Returns how many it recorded.
pub fn record_note_reads(store: &mut EventStore, session: &str) -> usize {
    record_note_reads_until(store, session, crate::claude_dirs::projects_dir().as_deref(), &|| true)
}

/// `record_note_reads` against the transcripts under `root`.
pub fn record_note_reads_in(store: &mut EventStore, session: &str, root: Option<&Path>) -> usize {
    record_note_reads_until(store, session, root, &|| true)
}

/// `record_note_reads_in` that asks `more` before each transcript file and stops
/// at the first `false`: a file left unread is read at the next Stop, because
/// each read is recorded once whenever it is found.
pub fn record_note_reads_until(store: &mut EventStore, session: &str, root: Option<&Path>, more: &dyn Fn() -> bool) -> usize {
    let Some(root) = root else { return 0 };
    let mut recorded = 0;
    // Each file is read from where the last Stop stopped (`transcript_cursor`).
    let mut cursors = crate::transcript_cursor::Cursors::load(store);
    for file in session_transcripts(root, session) {
        if !more() {
            break;
        }
        let Some(seen) = crate::transcript_cursor::stamp(&file) else { continue };
        let start = cursors.start("note_reads", &file);
        let Some((candidates, mut end)) = lines_containing_from(&file, b"__get", start) else { continue };
        let already: HashSet<String> = store
            .get_events_by_entity(&model::store::note_read_entity(session))
            .map(|events| model::store::note_reads_in(&events).into_iter().map(|r| r.tool_use_id).collect())
            .unwrap_or_default();
        let mut fresh: Vec<(u64, model::store::NoteRead)> = Vec::new();
        for (line_at, raw) in candidates.iter().map(|(at, line)| (*at, line.as_str())) {
            let Ok(line) = serde_json::from_str::<Value>(raw) else { continue };
            let main_assistant = line.get("type").and_then(|t| t.as_str()) == Some("assistant")
                && line.get("isSidechain").and_then(|b| b.as_bool()) != Some(true);
            if !main_assistant {
                continue;
            }
            let at = line.get("timestamp").and_then(|t| t.as_str()).and_then(crate::eval_filing::unix_of_timestamp).unwrap_or(0);
            for block in line.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()).into_iter().flatten() {
                let is_get = block.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                    && block.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.starts_with("mcp__") && n.ends_with("__get"));
                let (Some(id), Some(tool_use_id)) = (
                    block.get("input").and_then(|i| i.get("id")).and_then(|v| v.as_str()),
                    block.get("id").and_then(|v| v.as_str()),
                ) else {
                    continue;
                };
                if !is_get {
                    continue;
                }
                if !already.contains(tool_use_id) {
                    fresh.push((line_at, model::store::NoteRead { id: id.to_string(), tool_use_id: tool_use_id.to_string(), at }));
                }
            }
        }
        // A `get` counts as a read only when its own result is THOR's answer: a note with that
        // very id. A `get` of another connector (any server may name a tool `get`), one that
        // failed, and one still running (its result is not on disk yet; the next Stop looks
        // again) read nothing.
        for (line_at, read) in &fresh {
            let results = results_after(&file, *line_at, &read.tool_use_id);
            // A call with no result yet keeps the cursor in front of it, as long as a result
            // could still be found for it (`RESULT_WINDOW_BYTES`): the next Stop looks again.
            if results.is_empty() && seen.0.saturating_sub(*line_at) < RESULT_WINDOW_BYTES {
                end = end.min(*line_at);
            }
            if !results.iter().any(|(is_error, text)| !is_error && is_thor_note(text, &read.id)) {
                continue;
            }
            if matches!(model::store::record_note_read(store, session, SystemActor::new(ATTESTER_ACTOR), read), Ok(Some(_))) {
                recorded += 1;
            }
        }
        cursors.set("note_reads", &file, seen, end);
    }
    cursors.save();
    recorded
}

/// Whether `text` is what THOR's `get` answers for note `id`: a JSON object whose `id` is the
/// note and that carries the note's `kind` and `text` (the answer may be followed by more text).
fn is_thor_note(text: &str, id: &str) -> bool {
    let Some(Ok(Value::Object(note))) = serde_json::Deserializer::from_str(text.trim_start()).into_iter::<Value>().next() else {
        return false;
    };
    note.get("id").and_then(|v| v.as_str()) == Some(id) && note.contains_key("kind") && note.contains_key("text")
}

/// The tool call ids of the hook failures recorded between log seq
/// `since_seq` (exclusive) and `until_seq` that the transcript, read again now,
/// shows to have been the machine going to sleep or shutting down
/// (`hook_faults::faults_in_file`, the rule used when a failure is recorded).
/// A failure recorded before THOR classified them carries no such mark, so a
/// reader that names failures asks here instead of listing it as THOR's. A
/// transcript that is gone says nothing: the failure stays as recorded.
pub fn host_wide_recorded_faults(
    store: &EventStore,
    since_seq: i64,
    until_seq: i64,
    root: Option<&Path>,
    machine_stopping_near: &dyn Fn(i64) -> bool,
) -> HashSet<String> {
    let Some(root) = root else { return HashSet::new() };
    let mut unclassified: HashMap<String, HashSet<String>> = HashMap::new();
    let recorded = store.events_of_kinds(&[EventKind::GateStoodAside], since_seq).unwrap_or_default();
    for event in recorded.iter().filter(|e| e.seq <= until_seq && e.actor == ATTESTER_ACTOR) {
        for fault in model::store::hook_faults_in(std::slice::from_ref(event)).into_iter().filter(|f| !f.host_wide) {
            unclassified.entry(event.session_id.clone()).or_default().insert(fault.tool_use_id);
        }
    }
    let mut host_wide = HashSet::new();
    for (session, ids) in &unclassified {
        for file in session_transcripts(root, session) {
            for found in crate::hook_faults::faults_in_file_with(&file, machine_stopping_near) {
                if found.fault.host_wide && ids.contains(&found.fault.tool_use_id) {
                    host_wide.insert(found.fault.tool_use_id);
                }
            }
        }
    }
    host_wide
}
