//! KEEPING THE PER-SESSION STATE FILES SMALL.
//!
//! Five files beside the memory hold one entry per session and must not grow for ever (one real
//! machine: 336 entries in one of them, 221 older than 30 days): the session watermark, the
//! evaluation's turn marks, and the three "this attempt was already refused once" markers of
//! the guards. A session that has had no hook call for `KEEP_DAYS` days is over, so its
//! entries go.
//!
//! WHEN A SESSION WAS LAST USED comes from `session-last-seen.json`: every hook call notes its
//! session there (`touch`, written at most once an hour per session, so a busy session costs
//! nothing), and a long-lived session that is still used keeps its old watermark for as long as
//! it is used. A session found in a state file with no last-seen time yet (written before this
//! existed) is given the time of the first pruning as its last-seen time, so nothing is cut
//! early. The pruning (`prune_if_due`) runs at most once a day.
//!
//! Every file is read and rewritten under its own lock and through the atomic write
//! (`store_dir`), exactly as its own writer does; a file that cannot be read or parsed is left
//! alone. Best effort, like every sidecar: nothing here ever fails a hook.

use crate::store_dir;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The last-seen sidecar, beside the memory.
pub const LAST_SEEN_FILE: &str = "session-last-seen.json";
/// A session with no hook call for this many days is over.
pub const KEEP_DAYS: i64 = 90;
/// A session's last-seen time is rewritten at most this often.
const TOUCH_EVERY_SECS: i64 = 3_600;
/// The pruning runs at most this often.
const PRUNE_EVERY_SECS: i64 = 86_400;

/// Files keyed by session id (a JSON object).
const KEYED_FILES: [&str; 4] =
    ["session-watermark.json", "eval-turn-marks.json", "absent-guard-blocked.json", "absent-guard-command-blocked.json"];
/// A file that is a JSON list of session ids.
const LISTED_FILE: &str = "stale-guard-blocked.json";

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct LastSeen {
    /// When the pruning last ran, unix seconds.
    #[serde(default)]
    pruned_at: i64,
    /// Session id to when a hook call of it was last seen.
    #[serde(default)]
    seen: BTreeMap<String, i64>,
}

fn path_in(db: &Path, name: &str) -> PathBuf {
    thor_core::sidecar::beside(db, name)
}

/// `None` only while the file cannot be read right now. A file that holds nothing, or does not
/// parse (what a power loss leaves), starts again from nothing: read as kept, it stopped this
/// bookkeeping and the pruning of five other state files for good.
fn read_last_seen(path: &Path) -> Option<LastSeen> {
    store_dir::read_json_for_update::<LastSeen>(path).map(Option::unwrap_or_default)
}

/// Note that `session` made a hook call at `now`. Cheap: nothing is written while its last-seen
/// time is under an hour old.
pub fn touch(db: &Path, session: &str, now: i64) {
    if session.is_empty() {
        return;
    }
    let path = path_in(db, LAST_SEEN_FILE);
    let fresh = |state: &LastSeen| state.seen.get(session).is_some_and(|at| now - at < TOUCH_EVERY_SECS && now >= *at);
    // The common case (seen within the hour) reads without taking the lock.
    if read_last_seen(&path).is_some_and(|state| fresh(&state)) {
        return;
    }
    let _lock = store_dir::lock(&store_dir::lock_path_of(&path));
    let Some(mut state) = read_last_seen(&path) else { return };
    if fresh(&state) {
        return;
    }
    state.seen.insert(session.to_string(), now);
    if let Ok(text) = serde_json::to_string(&state) {
        let _ = store_dir::write(&path, text);
    }
}

/// Run the pruning when it was last run more than a day ago. Returns how many entries went.
pub fn prune_if_due(db: &Path, now: i64) -> usize {
    let path = path_in(db, LAST_SEEN_FILE);
    let _lock = store_dir::lock(&store_dir::lock_path_of(&path));
    let Some(mut state) = read_last_seen(&path) else { return 0 };
    if now - state.pruned_at < PRUNE_EVERY_SECS && now >= state.pruned_at {
        return 0;
    }
    let removed = prune_files(db, &mut state, now);
    remove_stale_temp_files(db);
    state.pruned_at = now;
    if let Ok(text) = serde_json::to_string(&state) {
        let _ = store_dir::write(&path, text);
    }
    drop(_lock);
    // The real-call record is otherwise cut only inside a sweep, so a machine that never
    // sweeps kept every call. Cheap: a file whose first line is still young is not read.
    crate::corpus::prune_if_old(db, now);
    heal_search_index(db);
    removed
}

/// Once a day: the full check of the search index against the log, healed when it has drifted.
/// Opening the store only looks at the newest rows (`EventStore::new`), so a hole in the middle
/// of the index is found here. Nothing is done for a store that is not there or while the folder
/// is held (a measurement run or a copy changes nothing beside the store).
fn heal_search_index(db: &Path) {
    if store_dir::is_held(db) {
        return;
    }
    if let Ok(store) = thor_core::event_store::EventStore::open_existing(db) {
        let _ = store.heal_fts_in_full();
    }
}

/// A temporary file older than this was left by a write that never finished.
const TEMP_STALE: std::time::Duration = std::time::Duration::from_secs(86_400);

/// A state file is written as a temporary file beside it (`.<name>.<pid>.<n>.tmp`) and then
/// renamed. A hook that is killed between the two leaves the temporary file, and nothing else
/// removes one. Those older than a day go; a younger one may
/// still be a write in progress. Only that exact shape of name is touched. Returns how many went.
fn remove_stale_temp_files(db: &Path) -> usize {
    let dir = db.parent().unwrap_or_else(|| Path::new("."));
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = || entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > TEMP_STALE);
        if is_temp_name(&name) && entry.path().is_file() && old() && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Whether `name` has exactly the shape `store_dir::write` gives its temporary files:
/// `.<name>.<pid>.<n>.tmp`, with a number for the pid and for n.
fn is_temp_name(name: &str) -> bool {
    let Some(inner) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else { return false };
    let mut parts = inner.rsplitn(3, '.');
    let is_number = |part: Option<&str>| part.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let (counter, pid, stem) = (parts.next(), parts.next(), parts.next());
    is_number(counter) && is_number(pid) && stem.is_some_and(|s| !s.is_empty())
}

/// The sessions named in the state files.
fn named_sessions(db: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for name in KEYED_FILES {
        if let Some(serde_json::Value::Object(map)) =
            std::fs::read_to_string(path_in(db, name)).ok().and_then(|t| serde_json::from_str(&t).ok())
        {
            out.extend(map.keys().cloned());
        }
    }
    if let Some(serde_json::Value::Array(list)) =
        std::fs::read_to_string(path_in(db, LISTED_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok())
    {
        out.extend(list.iter().filter_map(|v| v.as_str().map(str::to_string)));
    }
    out
}

fn prune_files(db: &Path, state: &mut LastSeen, now: i64) -> usize {
    // A session with no last-seen time yet starts its 90 days now.
    for session in named_sessions(db) {
        state.seen.entry(session).or_insert(now);
    }
    let cutoff = now - KEEP_DAYS * 86_400;
    let over: BTreeSet<String> = state.seen.iter().filter(|(_, at)| **at < cutoff).map(|(s, _)| s.clone()).collect();
    if over.is_empty() {
        return 0;
    }
    let mut removed = 0;
    for name in KEYED_FILES {
        let path = path_in(db, name);
        let _lock = store_dir::lock(&store_dir::lock_path_of(&path));
        let Some(serde_json::Value::Object(mut map)) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok())
        else {
            continue;
        };
        let before = map.len();
        map.retain(|session, _| !over.contains(session));
        if map.len() != before {
            removed += before - map.len();
            if let Ok(text) = serde_json::to_string(&serde_json::Value::Object(map)) {
                let _ = store_dir::write(&path, text);
            }
        }
    }
    let path = path_in(db, LISTED_FILE);
    let _lock = store_dir::lock(&store_dir::lock_path_of(&path));
    if let Some(serde_json::Value::Array(mut list)) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        let before = list.len();
        list.retain(|v| v.as_str().is_none_or(|s| !over.contains(s)));
        if list.len() != before {
            removed += before - list.len();
            if let Ok(text) = serde_json::to_string(&serde_json::Value::Array(list)) {
                let _ = store_dir::write(&path, text);
            }
        }
    }
    state.seen.retain(|session, _| !over.contains(session));
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    fn read(dir: &Path, name: &str) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    }

    /// A temporary file a killed write left is removed once it is a day old; a fresh one, and
    /// every file of another shape, stays.
    #[test]
    fn a_temporary_file_left_by_a_killed_write_goes_after_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        write(dir.path(), ".eval-turn-marks.json.4242.7.tmp", "{");
        write(dir.path(), ".fresh.json.4242.8.tmp", "{");
        write(dir.path(), "notes.tmp", "the owner's own file");
        write(dir.path(), "session-watermark.json", "{}");
        let two_days_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
        let old = std::fs::File::options().write(true).open(dir.path().join(".eval-turn-marks.json.4242.7.tmp")).unwrap();
        old.set_modified(two_days_ago).unwrap();
        drop(old);
        assert_eq!(remove_stale_temp_files(&db), 1);
        assert!(!dir.path().join(".eval-turn-marks.json.4242.7.tmp").exists());
        for kept in [".fresh.json.4242.8.tmp", "notes.tmp", "session-watermark.json"] {
            assert!(dir.path().join(kept).exists(), "{kept}");
        }
    }

    #[test]
    fn a_session_unused_for_ninety_days_loses_its_entries_and_a_used_one_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let now = 1_800_000_000;
        write(dir.path(), "session-watermark.json", r#"{"old":10,"live":20,"unknown":30}"#);
        write(dir.path(), "eval-turn-marks.json", r#"{"old":{"at_seq":1},"live":{"at_seq":2}}"#);
        write(dir.path(), "absent-guard-blocked.json", r#"{"old":["a#1"],"live":["b#2"]}"#);
        write(dir.path(), "absent-guard-command-blocked.json", r#"{"old":["bash#1"]}"#);
        write(dir.path(), "stale-guard-blocked.json", r#"["old","live"]"#);
        // "old" was last seen more than KEEP_DAYS ago, "live" a day ago and ran a long time before that.
        touch(&db, "old", now - (KEEP_DAYS + 10) * DAY);
        touch(&db, "live", now - (KEEP_DAYS + 10) * DAY);
        touch(&db, "live", now - DAY);
        let removed = prune_if_due(&db, now);
        assert_eq!(removed, 5, "one entry of old in each of the five files");
        assert_eq!(read(dir.path(), "session-watermark.json"), serde_json::json!({"live":20,"unknown":30}));
        assert_eq!(read(dir.path(), "eval-turn-marks.json"), serde_json::json!({"live":{"at_seq":2}}));
        assert_eq!(read(dir.path(), "absent-guard-blocked.json"), serde_json::json!({"live":["b#2"]}));
        assert_eq!(read(dir.path(), "absent-guard-command-blocked.json"), serde_json::json!({}));
        assert_eq!(read(dir.path(), "stale-guard-blocked.json"), serde_json::json!(["live"]));
        // An unknown session starts its 90 days at the first pruning, so it is not cut early.
        assert_eq!(read(dir.path(), LAST_SEEN_FILE)["seen"]["unknown"], now);
        // The pruning runs once a day: a second call the same day does nothing.
        write(dir.path(), "session-watermark.json", r#"{"live":20,"stale-again":5}"#);
        assert_eq!(prune_if_due(&db, now + 3_600), 0);
        // KEEP_DAYS and a day later the unknown session, unused since, goes too, with "live":
        // one entry of "live" in each of the four files that still hold it.
        assert_eq!(prune_if_due(&db, now + (KEEP_DAYS + 1) * DAY), 4);
        assert_eq!(read(dir.path(), "session-watermark.json"), serde_json::json!({"stale-again":5}));
    }

    /// The open of the store only looks at the newest rows, so the daily upkeep checks the whole
    /// search index and heals a hole in the middle of it.
    #[test]
    fn the_daily_upkeep_heals_a_hole_in_the_middle_of_the_search_index() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        {
            let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
            for i in 0..30 {
                store
                    .append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, &format!("e{i}"), None, &format!("gamma delta fact {i}"))
                    .unwrap();
            }
            store.conn().execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
            store.conn().execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <> 12", []).unwrap();
        }
        let broken = |db: &Path| {
            let store = thor_core::event_store::EventStore::open_existing(db).unwrap();
            thor_core::event_store::verify_fts_projection(store.conn()).is_err()
        };
        assert!(broken(&db), "fixture sanity");
        prune_if_due(&db, 1_800_000_000);
        assert!(!broken(&db), "healed by the daily upkeep");
    }

    /// A held folder (a measurement run or a copy) changes nothing beside the store: the daily
    /// upkeep leaves a hole in the search index alone.
    #[test]
    fn a_held_folder_is_not_healed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        {
            let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
            for i in 0..30 {
                store
                    .append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, &format!("e{i}"), None, &format!("gamma delta fact {i}"))
                    .unwrap();
            }
            store.conn().execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
            store.conn().execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <> 12", []).unwrap();
        }
        let broken = |db: &Path| {
            let store = thor_core::event_store::EventStore::open_existing(db).unwrap();
            thor_core::event_store::verify_fts_projection(store.conn()).is_err()
        };
        assert!(broken(&db), "fixture sanity");
        let _hold = store_dir::hold(&db);
        heal_search_index(&db);
        assert!(broken(&db), "a held folder is left as it is");
    }

    #[test]
    fn touching_is_cheap_and_a_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        touch(&db, "s1", 1_000);
        let before = std::fs::read_to_string(dir.path().join(LAST_SEEN_FILE)).unwrap();
        touch(&db, "s1", 1_100);
        assert_eq!(std::fs::read_to_string(dir.path().join(LAST_SEEN_FILE)).unwrap(), before, "within the hour nothing is written");
        write(dir.path(), "session-watermark.json", "not json at all");
        write(dir.path(), LAST_SEEN_FILE, "{ broken");
        touch(&db, "s2", 5_000_000);
        assert_eq!(prune_if_due(&db, 5_000_000), 0);
        assert_eq!(std::fs::read_to_string(dir.path().join("session-watermark.json")).unwrap(), "not json at all");
    }

    #[test]
    fn only_the_exact_shape_of_a_temporary_file_is_one() {
        assert!(is_temp_name(".thor-mode.json.4242.7.tmp"));
        for other in [".notes.tmp", "thor-mode.json.4242.7.tmp", ".draft.v2.tmp", ".x.4242.tmp", "..1.2.tmp", ".a.b.2.tmp"] {
            assert!(!is_temp_name(other), "{other}");
        }
    }
}
