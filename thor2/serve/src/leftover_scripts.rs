//! Script files an assistant wrote outside any git repository and left behind.
//!
//! Only when the owner has named a tools folder (`work_folders`, key `tools`).
//! A helper script written to a scratch folder is either worth keeping, and
//! then it belongs in the tools folder with a README (a new version replaces
//! the old tool there), or it is a throwaway script and may be deleted, or it
//! is usable or in doubt and is listed for the owner, who decides. Left alone it
//! is none of these: it is found again by accident, or never. Anything usable,
//! real data or in doubt is never deleted without the owner's own yes. So:
//!
//! 1. Before a Write, Edit, MultiEdit or NotebookEdit tool call runs,
//!    `record_write` notes the file when it is a script (`.py`, `.ps1`, ...),
//!    lies outside every git work tree and outside the tools folder and the
//!    temp-until-live folder. The note is kept per session in
//!    `leftover-scripts.json` beside the store.
//! 2. At the end of a turn, `hold_reason` lists the noted files that still
//!    exist and were last changed more than 30 minutes ago, and asks the
//!    assistant to move each reusable one into the tools folder (with a README
//!    whose first line says what it does), to delete a throwaway one, or to
//!    leave a usable or doubtful one where it is and list it for the owner,
//!    who alone says yes to its delete. A file is asked
//!    about ONCE per session: the hold marks it, and a later turn end does not
//!    hold for it again, so the question can never become a loop.
//! 3. A file written by a background agent (a subagent) of this session that is
//!    still running is left alone: the agent is probably using it, and a delete
//!    would break its work. The note records which agent wrote the file; the
//!    agent counts as running while its own transcript file, or its last noted
//!    write, is less than 30 minutes old. The file is asked about, once, as soon
//!    as the agent has been quiet that long.
//! 4. The note file is changed under a small lock file beside it. A background
//!    agent's tool calls note files while the turn end marks files as asked
//!    about; without the lock one of them could overwrite the other's change and
//!    the same file would be asked about again.
//!
//! WHAT THIS DOES NOT SEE. Only the file tools are watched. A script made by a
//! shell redirect (`echo ... > x.py`, `cat <<EOF > x.ps1`) never passes
//! through them and is not noted.
//!
//! Everything here is best effort and fails open: an unreadable settings file,
//! an unreadable or unwritable note file, a git lookup that does not answer in
//! time, a copy of the memory (which takes no state writes at all) - each means
//! no hold, never a wrong one.

use crate::{project, store_dir, work_folders};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The note file beside the store.
pub const FILE: &str = "leftover-scripts.json";
/// A file must have been left alone this long before it is asked about.
pub const MIN_AGE_SECS: i64 = 30 * 60;
/// A session's notes are forgotten after this long.
const KEEP_SECS: i64 = 14 * 86_400;
const MAX_FILES_PER_SESSION: usize = 200;
const MAX_LISTED: usize = 10;
/// Looking for a git work tree must not hold up a tool call.
const GIT_LOOKUP_LIMIT: Duration = Duration::from_millis(500);
/// The tool calls that write a file.
const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The words the hold opens with. The serve binary recognises the hold by them
/// to put its plain sentence for the person beside it.
pub const HOLD_MARKER: &str = "Script file(s) were written outside any git repository";

fn book_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionRecord {
    /// When this session last noted a file.
    #[serde(default)]
    at: i64,
    /// Files noted, as the tool call spelled them (made absolute).
    #[serde(default)]
    files: Vec<String>,
    /// Files this session was already asked about.
    #[serde(default)]
    held: Vec<String>,
    /// The subagent that last wrote a noted file (path as `normalize` spells it,
    /// then the agent id). A file the main session wrote has no entry.
    #[serde(default)]
    writers: BTreeMap<String, String>,
    /// When each subagent last wrote a noted file (unix seconds).
    #[serde(default)]
    agents: BTreeMap<String, i64>,
}

type Book = BTreeMap<String, SessionRecord>;

fn read_book(db: &Path) -> Book {
    std::fs::read_to_string(book_path(db))
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

fn write_book(db: &Path, book: &Book) {
    if let Ok(text) = serde_json::to_string(book) {
        let _ = store_dir::write(&book_path(db), text);
    }
}

/// The lock file beside the note file.
const LOCK_FILE: &str = "leftover-scripts.lock";

/// The note file's lock (`store_dir::lock`).
fn lock_book(db: &Path) -> store_dir::FileLock {
    store_dir::lock(&thor_core::sidecar::beside(db, LOCK_FILE))
}

// ------------------------------------------------------------ comparing paths

/// A path as it is compared: forward slashes, no `\\?\` prefix, no trailing
/// slash, and on Windows lower case. A UNC path (`\\server\share\x`) becomes
/// `//server/share/x`.
pub fn normalize(path: &str) -> String {
    let mut text = path.replace('\\', "/");
    if let Some(rest) = text.strip_prefix("//?/UNC/") {
        text = format!("//{rest}");
    } else if let Some(rest) = text.strip_prefix("//?/") {
        text = rest.to_string();
    }
    let trimmed = text.trim_end_matches('/');
    let text = if trimmed.is_empty() { "/" } else { trimmed };
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.to_string()
    }
}

/// Whether `path` lies below `folder` (the folder itself is not below itself).
pub fn is_inside(path: &str, folder: &str) -> bool {
    let (path, folder) = (normalize(path), normalize(folder));
    let prefix = if folder.ends_with('/') { folder } else { format!("{folder}/") };
    path.len() > prefix.len() && path.starts_with(&prefix)
}

// ---------------------------------------------------------------- recording

/// Whether `file` lies in THOR's own folders: the one holding the store and the
/// one the running program was installed in. Scripts there (a scheduled
/// task's, a backup helper) belong to THOR's setup, not to a session's scratch.
fn in_thor_folder(db: &Path, file: &str) -> bool {
    let store = db.parent().filter(|p| !p.as_os_str().is_empty());
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    store.map(Path::to_path_buf).into_iter().chain(program).any(|folder| is_inside(file, &folder.display().to_string()))
}

/// Whether a git work tree (a `.git` folder or file) sits at or above `dir`.
/// `None` when the lookup did not answer in time.
fn in_git_work_tree(dir: &Path) -> Option<bool> {
    let dir = dir.to_path_buf();
    work_folders::within(GIT_LOOKUP_LIMIT, move || project::git_root(&dir).is_some())
}

/// Note a tool call's file when it is a leftover candidate. Called before every
/// tool call; the cheap checks come first, so an ordinary call costs a string
/// comparison.
///
/// `agent` is the subagent the call is made by (the hook payload's `agent_id`),
/// `None` for the main session.
pub fn record_write(db: &Path, session_id: &str, agent: Option<&str>, tool_name: &str, tool_input: Option<&Value>, cwd: Option<&Path>, now: i64) {
    record_write_with(db, session_id, agent, tool_name, tool_input, cwd, now, &in_git_work_tree);
}

/// `record_write` with the git lookup passed in (`None` = unknown, which notes
/// nothing).
// Each argument is a different input of one operation, passed as they are by its 14 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn record_write_with(
    db: &Path,
    session_id: &str,
    agent: Option<&str>,
    tool_name: &str,
    tool_input: Option<&Value>,
    cwd: Option<&Path>,
    now: i64,
    in_git: &dyn Fn(&Path) -> Option<bool>,
) {
    if !WRITE_TOOLS.contains(&tool_name) {
        return;
    }
    let Some(file) = tool_input.and_then(|i| i.get("file_path").or_else(|| i.get("notebook_path"))).and_then(Value::as_str) else {
        return;
    };
    if !work_folders::is_script_name(file) {
        return;
    }
    let settings = work_folders::settings(db);
    let Some(tools) = settings.tools else { return };
    let absolute = match (Path::new(file).is_absolute(), cwd) {
        (true, _) => PathBuf::from(file),
        (false, Some(cwd)) => cwd.join(file),
        (false, None) => return,
    };
    let absolute_text = absolute.display().to_string();
    let exempt = std::iter::once(&tools).chain(settings.temp_until_live.as_ref()).any(|folder| is_inside(&absolute_text, &folder.display().to_string()));
    if exempt || in_thor_folder(db, &absolute_text) {
        return;
    }
    let Some(parent) = absolute.parent() else { return };
    if in_git(parent) != Some(false) {
        return;
    }

    let _lock = lock_book(db);
    let mut book = read_book(db);
    // What nothing will read again goes in the same write: old sessions, and the subagents
    // that were last heard of longer ago than the notes are kept.
    book.retain(|_, record| now - record.at < KEEP_SECS);
    for record in book.values_mut() {
        record.agents.retain(|_, last| now - *last < KEEP_SECS);
    }
    let record = book.entry(session_id.to_string()).or_default();
    record.at = now;
    let key = normalize(&absolute_text);
    let mut known: Vec<String> = record.files.iter().map(|file| normalize(file)).collect();
    if record.files.len() < MAX_FILES_PER_SESSION && !known.contains(&key) {
        record.files.push(absolute_text);
        known.push(key.clone());
    }
    // The latest writer of the file decides who it belongs to. A writer is only of use for a
    // file that is noted (the hold looks writers up by noted file), so there are never more
    // writers than `MAX_FILES_PER_SESSION`.
    match agent.filter(|a| !a.is_empty()) {
        Some(agent) => {
            record.writers.insert(key, agent.to_string());
            record.agents.insert(agent.to_string(), now);
        }
        None => {
            record.writers.remove(&key);
        }
    }
    record.writers.retain(|file, _| known.contains(file));
    write_book(db, &book);
}

// -------------------------------------------------------------------- the hold

/// Whether the file still exists and was last changed more than
/// `MIN_AGE_SECS` before `now`.
fn left_over(file: &str, now: i64) -> bool {
    std::fs::metadata(file)
        .ok()
        .filter(|meta| meta.is_file())
        .and_then(|meta| meta.modified().ok())
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|since| now - since.as_secs() as i64 > MIN_AGE_SECS)
}

fn message(files: &[String], tools: &str) -> String {
    let mut out = format!("[THOR] {HOLD_MARKER} during this session and are still there:\n");
    for file in files.iter().take(MAX_LISTED) {
        out.push_str(&format!("- {file}\n"));
    }
    if files.len() > MAX_LISTED {
        out.push_str(&format!("...and {} more.\n", files.len() - MAX_LISTED));
    }
    out.push_str(&format!(
        "Your tools folder is {tools}. Sort each file. A reusable helper moves into a sub-folder of the tools folder (one folder per tool, named after what it does) with a README.txt whose first line says in one sentence what the tool does; if that tool is already there, the new version replaces the old one and the old one is deleted. A throwaway script (a failed attempt, or anything rebuildable) may be deleted. Anything usable, any real data and anything in doubt stays where it is: name it for the owner in one sentence in your reply, and delete it only after the owner's own yes. Then end the turn. THOR will not ask again about these files in this session."
    ));
    out
}

/// When the subagent `agent` of `session` last did anything, as its own
/// transcript file (`agent-<id>.jsonl` under the session's folder, any depth)
/// says, in unix seconds. `None` when no such file is found.
///
/// `transcripts` is the session's transcript listing (`attest::session_transcripts`), made once
/// by the caller: a listing walks the whole transcripts folder, so it is never made per agent.
fn agent_transcript_activity(transcripts: &[PathBuf], agent: &str) -> Option<i64> {
    let stem = format!("agent-{agent}");
    transcripts
        .iter()
        .filter(|file| file.file_stem().is_some_and(|s| s.to_string_lossy() == stem))
        .filter_map(|file| std::fs::metadata(file).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_secs() as i64)
        .max()
}

/// What the turn end should say about leftover scripts, or `None`. Marks the
/// files it lists as asked about, so the same file is never asked about twice
/// in one session. A file a still-running subagent wrote is neither listed nor
/// marked.
pub fn hold_reason(db: &Path, session_id: &str, now: i64) -> Option<String> {
    let root = crate::claude_dirs::projects_dir();
    hold_reason_listing(db, session_id, now, &|| root.as_deref().map(|root| crate::attest::session_transcripts(root, session_id)).unwrap_or_default())
}

/// `hold_reason` with the listing of the session's transcripts passed in. The listing is made
/// at most once per call, the first time a subagent's activity is asked for, however many
/// subagents the session has.
pub fn hold_reason_listing(db: &Path, session_id: &str, now: i64, list_transcripts: &dyn Fn() -> Vec<PathBuf>) -> Option<String> {
    let transcripts = std::cell::OnceCell::new();
    hold_reason_with(db, session_id, now, &|agent| agent_transcript_activity(transcripts.get_or_init(list_transcripts), agent))
}

/// `hold_reason` with the subagents' last activity passed in (agent id to unix
/// seconds, `None` = not known).
pub fn hold_reason_with(db: &Path, session_id: &str, now: i64, agent_activity: &dyn Fn(&str) -> Option<i64>) -> Option<String> {
    let tools = work_folders::settings(db).tools?;
    let book = read_book(db);
    let record = book.get(session_id)?;
    let mut candidates: Vec<String> = record
        .files
        .iter()
        .filter(|file| !record.held.iter().any(|held| normalize(held) == normalize(file)))
        .filter(|file| !in_thor_folder(db, file))
        .cloned()
        .collect();
    // A subagent that did something less than half an hour ago may still be
    // using what it wrote: its files wait until it has been quiet that long.
    let mut running: BTreeMap<String, bool> = BTreeMap::new();
    candidates.retain(|file| {
        let Some(agent) = record.writers.get(&normalize(file)) else { return true };
        let busy = *running.entry(agent.clone()).or_insert_with(|| {
            let last = [record.agents.get(agent).copied(), agent_activity(agent)].into_iter().flatten().max();
            last.is_some_and(|at| now - at <= MIN_AGE_SECS)
        });
        !busy
    });
    if candidates.is_empty() {
        return None;
    }
    // The files were written by this session, so their disk is there; the
    // limit only keeps a folder that has since gone away from stalling the turn end.
    let due = work_folders::within(work_folders::HOOK_READ_LIMIT, move || {
        candidates.into_iter().filter(|file| left_over(file, now)).collect::<Vec<String>>()
    })?;
    if due.is_empty() {
        return None;
    }
    // Mark them under the lock, on a fresh read: a subagent's tool call may have
    // changed the note file since it was read above.
    let _lock = lock_book(db);
    let mut book = read_book(db);
    let record = book.get_mut(session_id)?;
    record.held.extend(due.iter().cloned());
    write_book(db, &book);
    Some(message(&due, &tools.display().to_string()))
}

#[cfg(test)]
mod tests;
