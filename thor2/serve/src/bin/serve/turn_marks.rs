use super::*;

/// What a Stop inside an already-held turn says about the evaluation this
/// session owes.
pub(crate) enum Rehold {
    /// Hold the turn again, with this reason.
    Hold(String),
    /// Do not hold, but say this - never a silent release while it is owed.
    Say(String),
}

/// How many times one turn may be held again for the evaluation it owes
/// (`evaluation_after_a_hold`) - each time only after the session did
/// something since the last hold, so even this is never reached by a session
/// that does nothing. Claude Code gives up on a Stop hook after 9 blocks in a
/// row ("overriding and ending turn"); the first Stop's own hold plus these is
/// at most 5, well under that.
pub(crate) const REHOLD_MAX: u32 = 4;

/// Where a session's turn stands for `evaluation_after_a_hold`: the log's
/// tip at its last Stop, and how many times this turn was held again since
/// its first Stop. One entry per session, in a sidecar beside the store.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct TurnMark {
    pub(crate) at_seq: i64,
    pub(crate) holds: u32,
    /// Ids of the evaluation starts whose void notice this session was
    /// already shown: a notice is shown ONCE per start, never on every Stop.
    #[serde(default)]
    pub(crate) announced: Vec<String>,
}

/// How many announced starts a session's mark remembers.
pub(crate) const ANNOUNCED_KEEP: usize = 8;

pub(crate) fn turn_marks_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, "eval-turn-marks.json")
}

pub(crate) fn read_turn_marks(db: &Path) -> std::collections::BTreeMap<String, TurnMark> {
    std::fs::read_to_string(turn_marks_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn write_turn_mark(db: &Path, session_id: &str, mark: TurnMark) -> bool {
    let path = turn_marks_path(db);
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&path));
    // A file that cannot be read right now is kept as it is; one that does not parse is set aside.
    let Some(existing) = serve::store_dir::read_json_for_update::<std::collections::BTreeMap<String, TurnMark>>(&path) else {
        return false;
    };
    let mut all = existing.unwrap_or_default();
    all.insert(session_id.to_string(), mark);
    match serde_json::to_string(&all) {
        Ok(text) => serve::store_dir::write(&turn_marks_path(db), text).is_ok(),
        Err(_) => false,
    }
}

/// The marks in the turn mark's `announced` list for the no-project line (said
/// at a session start or at the first prompt) and the one hold at Stop.
pub(crate) const NO_PROJECT_LINE_KEY: &str = "no-project-line";

pub(crate) const NO_PROJECT_HOLD_KEY: &str = "no-project-hold";

/// The no-project line for the first owner prompt of a session in a folder of
/// no project, once per session: `None` when the session's start already said it,
/// when the folder belongs to a project, for a headless session or a subagent, and
/// when nothing can be recorded (a copy, or a session that is not recorded).
pub(crate) fn no_project_prompt_line(
    store: &EventStore,
    db_path: &Path,
    payload: &Value,
    session_id: &str,
    folder_project: Option<&str>,
    no_record: bool,
) -> Option<String> {
    if folder_project.is_some() || no_record || session_kind(payload).headless || payload_is_from_a_subagent(payload) || serve::other_project::ask_is_off(db_path) {
        return None;
    }
    // The welcome of a new owner proposes the folder itself (proposal 3).
    if serve::other_project::first_session_open(store) {
        return None;
    }
    said_once_keyed(db_path, session_id, NO_PROJECT_LINE_KEY, String::new())?;
    let known = serve::other_project::known_folders(store, serve::other_project::KNOWN_FOLDERS_MAX);
    Some(serve::other_project::no_project_line_with(&known))
}

/// The hold at the end of a turn for a conversation in a folder of no project:
/// `Some(reason)` at most once per session, at its first turn end whatever the
/// turn did, and only when the transcript shows no move or prepared conversation yet. The
/// transcript is read only after the folder is known to belong to no project.
pub(crate) fn no_project_stop_hold(db_path: &Path, payload: &Value, session_id: &str, stop_root: Option<&Path>, stop_project: Option<&str>) -> Option<String> {
    // The session's own project (kept after a `cd`) and the folder's both count.
    if stop_project.is_some() || project::resolve_project(stop_root?).is_some() || session_kind(payload).headless || serve::other_project::ask_is_off(db_path) {
        return None;
    }
    let text = std::fs::read_to_string(payload.get("transcript_path")?.as_str()?).ok()?;
    let facts = serve::other_project::transcript_facts(&text);
    if facts.moved_or_prepared || facts.retracted_setup_note {
        return None;
    }
    let store = serve::store_dir::open_existing(db_path).ok()?;
    // The welcome of a new owner proposes the folder itself (proposal 3).
    if serve::other_project::first_session_open(&store) {
        return None;
    }
    let known = serve::other_project::known_folders(&store, serve::other_project::KNOWN_FOLDERS_MAX);
    said_once_keyed(db_path, session_id, NO_PROJECT_HOLD_KEY, serve::other_project::stop_hold_text(&known))
}

/// The key under which a line said once is remembered in the turn mark's
/// `announced` list: it changes when the line changes.
pub(crate) fn said_key(line: &str) -> String {
    format!("said:{}", model::store::machine_block_digest(line).chars().take(16).collect::<String>())
}

/// Says `line` to the session ONCE: `Some(line)` the first time, `None` on every
/// later Stop until the line itself changes (a new report id, a new install
/// time). Field test 14, C5: the same "report is on file but does not count"
/// line went out on 14 Stops in two hours. Remembered in the session's turn
/// mark, beside the void notices.
pub(crate) fn said_once(db_path: &Path, session_id: &str, line: String) -> Option<String> {
    let key = said_key(&line);
    said_once_keyed(db_path, session_id, &key, line)
}

/// `said_once` with the key given: for a line whose words are the same however
/// often it is said, and whose memory is about something else (who owns a step).
pub(crate) fn said_once_keyed(db_path: &Path, session_id: &str, key: &str, line: String) -> Option<String> {
    let key = key.to_string();
    let mut marks = read_turn_marks(db_path);
    let mut mark = marks.remove(session_id).unwrap_or_default();
    if mark.announced.contains(&key) {
        return None;
    }
    mark.announced.push(key);
    let skip = mark.announced.len().saturating_sub(ANNOUNCED_KEEP);
    mark.announced.drain(..skip);
    // "ONCE" NEEDS ITS MEMORY. When the mark cannot be written
    // (a read-only folder, a full disk), nothing remembers that the line was said, and it would come
    // back at the end of every turn; for a line that holds the turn that is a hold without
    // end. A line whose "once" cannot be kept is not said. The memory that cannot be written
    // is said by its own line (`store_dir::cannot_be_written`), which needs no memory.
    write_turn_mark(db_path, session_id, mark).then_some(line)
}

/// A first-pass Stop: the log's tip now, and no hold yet in this turn (what
/// was already announced to the session stays announced).
pub(crate) fn record_turn_mark(db: &Path, session_id: &str) {
    let Ok(store) = serve::store_dir::open_existing(db) else { return };
    let at_seq = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
    let announced = read_turn_marks(db).remove(session_id).map(|m| m.announced).unwrap_or_default();
    write_turn_mark(db, session_id, TurnMark { at_seq, holds: 0, announced });
}

/// Whether `session_id` did anything on the log after `at_seq`: a served
/// item, a verdict or a write of its own (THOR's own records never count).
pub(crate) fn session_did_something_since(store: &EventStore, session_id: &str, at_seq: i64) -> bool {
    store.events_since(at_seq).unwrap_or_default().iter().any(|e| {
        let served_here = e.kind == thor_core::event_store::EventKind::ItemServed && e.session_id == session_id;
        let written = (e.session_id == session_id || e.session_id == "mcp") && !model::store::RESERVED_ACTORS.contains(&e.actor.as_str());
        served_here || written
    })
}
