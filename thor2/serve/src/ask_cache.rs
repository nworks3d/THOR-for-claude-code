//! The two slow readings behind the weekly-check ask, kept while nothing they read has changed.
//!
//! The ask says how many notes will be on the verdict list and, on a daily rhythm, why
//! (`eval_filing::project_rot`). Each reading walks the whole log. A held turn asks again at
//! every Stop, and between two Stops of the same conversation nothing they read has usually
//! changed, so a kept answer saves reading the log again at every Stop.
//!
//! The answer is kept in one small file beside the store, per project and session (the newest
//! eight, so two held conversations that end their turns in turn do not throw each other's
//! answer away), for one hour at the most, and for one of two things:
//! - the log position, together with the two small files the readings also read (the bug
//!   candidates and the sweep): anything else that is written changes it, and the readings are
//!   made again;
//! - the evaluation the ask started. While it is open the readings are the ones it was asked
//!   with, so every later Stop of the held turn finds them, whatever else the log gained
//!   meanwhile (the start's own records, its sweep).
//!
//! A file that cannot be read or written only means they are made again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thor_core::event_store::EventStore;

const FILE: &str = "eval-ask-cache.json";

/// How long a kept reading may be used at the most, in seconds.
const MAX_AGE_SECS: i64 = 3600;

/// How many conversations' answers are kept side by side.
const SLOTS_KEPT: usize = 8;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Kept {
    /// What the readings are about: `tip <seq>` or `start <record id>`.
    anchor: String,
    /// The project, the session and the hour they were made for.
    scope: String,
    /// The two small files they also read, as they were (not looked at for a `start` anchor).
    stamps: String,
    owed_words: String,
    /// Whether `rot` was worked out (only a project on the weekly rhythm needs it).
    rot_known: bool,
    rot: Option<String>,
}

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

/// A small stamp of a file: its size and modification time, or nothing when it is not there.
fn stamp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            format!("{}:{modified}", meta.len())
        }
        Err(_) => "-".to_string(),
    }
}

fn scope_of(project: &str, session: &str, now: i64) -> String {
    format!("{project}|{session}|{}", now / MAX_AGE_SECS)
}

fn stamps_of(db: &Path) -> String {
    let dir = db.parent().unwrap_or_else(|| Path::new("."));
    format!(
        "{}|{}|{}",
        stamp(&dir.join(crate::thor_bugs::FILE)),
        stamp(&dir.join(crate::thor_bugs::MODE_FILE)),
        stamp(&crate::sweep::state_path(db))
    )
}

fn tip_anchor(tip: i64) -> String {
    format!("tip {tip}")
}

fn start_anchor(start_id: &str) -> String {
    format!("start {start_id}")
}

/// The project and session of a scope (`project|session|hour`): what an answer is kept under.
fn slot_of(scope: &str) -> &str {
    scope.rsplit_once('|').map_or(scope, |(slot, _)| slot)
}

/// The hour of a scope, for dropping the oldest answer.
fn hour_of(scope: &str) -> i64 {
    scope.rsplit_once('|').and_then(|(_, hour)| hour.parse().ok()).unwrap_or(0)
}

/// Every kept answer. A file that does not parse reads as none.
fn read_all(db: &Path) -> BTreeMap<String, Kept> {
    std::fs::read_to_string(path(db)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The answer kept for the project and session of `scope`.
fn read_kept(db: &Path, scope: &str) -> Option<Kept> {
    read_all(db).remove(slot_of(scope))
}

/// Keeps `kept` beside the other answers. A cache that cannot be written only costs the next
/// Stop its readings again, so a failure is not passed on.
fn write_kept(db: &Path, kept: &Kept) {
    let _ = crate::store_dir::update_json(&path(db), |all: &mut BTreeMap<String, Kept>| {
        all.insert(slot_of(&kept.scope).to_string(), kept.clone());
        while all.len() > SLOTS_KEPT {
            let Some(oldest) = all.iter().min_by_key(|(_, k)| hour_of(&k.scope)).map(|(slot, _)| slot.clone()) else { break };
            all.remove(&oldest);
        }
    });
}

/// The ask that made the readings goes on to start the evaluation it asks for. The readings
/// were kept under the log position before that; the list the ask names is the list the start
/// freezes, so they are now kept under the start itself and the next Stop of the held turn
/// finds them. Only readings kept under `tip_before` move; anything else is left as it is.
pub fn carry_over(db: &Path, project: &str, session: &str, now: i64, tip_before: Option<i64>, start_id: &str) {
    let Some(tip_before) = tip_before else { return };
    let Some(mut kept) = read_kept(db, &scope_of(project, session, now)) else { return };
    if kept.anchor != tip_anchor(tip_before) || kept.scope != scope_of(project, session, now) {
        return;
    }
    kept.anchor = start_anchor(start_id);
    write_kept(db, &kept);
}

/// How many verdicts the evaluation about to start will hold the report to, and
/// how many items are owed one that it will NOT list.
/// The evaluation lists what fired in the asked session or in another session
/// of the project (at most the cap). An item owed a verdict that fired in no
/// session of the project, or that did not fit under the cap, is counted
/// store-wide, asked of no report and needs nothing now. The list is computed as the start computes it.
pub fn verdict_list_words(store: &EventStore, project: &str, session_id: &str) -> String {
    let owed_in_project = match crate::usefulness::judgement_debt_counts(store, Some(project)) {
        Ok((_, in_project)) => in_project,
        Err(error) => return format!("The verdict list could not be counted: the log could not be read ({error})."),
    };
    let started_seq = match store.log_tip() {
        Ok(tip) => tip,
        Err(e) => return format!("The verdict list could not be counted: the log could not be read ({e})."),
    };
    let reachable = match model::store::evaluation_judgement_candidates(store, Some(project), session_id, started_seq) {
        Ok(candidates) => candidates.ids.len(),
        Err(error) => return format!("The verdict list could not be checked: the log cannot be read ({error})."),
    };
    let listed = reachable.min(model::store::judgement_list_cap(reachable));
    let unlisted = owed_in_project.saturating_sub(listed);
    let on_list = match listed {
        0 => "No item is on this evaluation's verdict list (the items that fired in this session or in another session of this project, and owe a verdict)".to_string(),
        n => format!("{n} item(s) will be on this evaluation's verdict list (the items that fired in this session or in another session of this project, and owe a verdict)"),
    };
    match unlisted {
        0 => format!("{on_list}."),
        n => format!(
            "{on_list}. {n} more item(s) of this project owe a verdict but are not on this list (they fired in no session of \
             this project, or did not fit under this evaluation's cap of {}, a quarter of what could be listed, \
             at least {} and at most {}); they hold no report and need nothing from you now.",
            model::store::judgement_list_cap(reachable),
            model::store::EVALUATION_JUDGEMENT_LIST_MIN,
            model::store::EVALUATION_JUDGEMENT_LIST_MAX
        ),
    }
}

/// The verdict-list words and (when `want_rot`) the reason for the daily rhythm, from the kept
/// answer when it is still valid, else worked out by the two functions and kept. `open_start`
/// is the record of the evaluation this session has open for the project, when it has one.
// Each argument is a different input of one operation, passed as they are by its 6 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn readings(
    db: &Path,
    store: &EventStore,
    project: &str,
    session: &str,
    now: i64,
    open_start: Option<&str>,
    want_rot: bool,
    owed_words: impl FnOnce() -> String,
    rot: impl FnOnce() -> Option<String>,
) -> (String, Option<String>) {
    let anchor = match open_start {
        Some(id) => Some(start_anchor(id)),
        None => store.cache_fingerprint().ok().map(tip_anchor),
    };
    let Some(anchor) = anchor else {
        return (owed_words(), if want_rot { rot() } else { None });
    };
    let scope = scope_of(project, session, now);
    let stamps = stamps_of(db);
    let follows_start = anchor.starts_with("start ");
    let still_valid = |k: &Kept| k.anchor == anchor && k.scope == scope && (follows_start || k.stamps == stamps);
    let mut kept = read_kept(db, &scope).filter(still_valid).unwrap_or_else(|| Kept { anchor, scope, stamps, ..Kept::default() });
    let mut changed = false;
    if kept.owed_words.is_empty() {
        kept.owed_words = owed_words();
        changed = true;
    }
    if want_rot && !kept.rot_known {
        kept.rot = rot();
        kept.rot_known = true;
        changed = true;
    }
    if changed {
        write_kept(db, &kept);
    }
    (kept.owed_words, if want_rot { kept.rot } else { None })
}

/// The file that keeps, per project, the last answer to "does this project show rot".
pub const ROT_FILE: &str = "eval-rot-cache.json";

/// How long that answer is used again, in seconds. Rot only moves a project between a weekly
/// and a daily check, so an answer half an hour old changes nothing a person would notice.
const ROT_KEPT_SECS: i64 = 30 * 60;

#[derive(Debug, Default, Serialize, Deserialize)]
struct RotKept {
    at: i64,
    rot: bool,
}

/// Whether `project` shows rot, from the answer kept in the last half hour, else worked out by
/// `rot` and kept. A file that cannot be read or written
/// only means it is worked out again.
pub fn rot_kept(store: &EventStore, project: &str, now: i64, rot: impl FnOnce() -> bool) -> bool {
    let Some(db) = store.path() else { return rot() };
    let file = thor_core::sidecar::beside(&db, ROT_FILE);
    let fresh = |kept: &RotKept| (0..ROT_KEPT_SECS).contains(&(now - kept.at));
    let all: BTreeMap<String, RotKept> =
        std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    if let Some(kept) = all.get(project).filter(|kept| fresh(kept)) {
        return kept.rot;
    }
    let answer = rot();
    // The answer is worked out outside the lock (it reads the whole log); only the insert is locked.
    let _ = crate::store_dir::update_json(&file, |all: &mut BTreeMap<String, RotKept>| {
        all.retain(|_, kept| fresh(kept));
        all.insert(project.to_string(), RotKept { at: now, rot: answer });
    });
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_rot_answer_is_worked_out_once_per_half_hour_and_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let (_db, store) = store_in(dir.path());
        let calls = Cell::new(0);
        let ask = |project: &str, now: i64, answer: bool| {
            rot_kept(&store, project, now, || {
                calls.set(calls.get() + 1);
                answer
            })
        };
        assert!(!ask("demo", 1_000, false));
        assert!(!ask("demo", 1_000 + ROT_KEPT_SECS - 1, true), "inside half an hour the kept answer is used");
        assert_eq!(calls.get(), 1);
        assert!(ask("other", 1_000, true), "another project has its own answer");
        assert!(ask("demo", 1_000 + ROT_KEPT_SECS, true), "after half an hour it is worked out again");
        assert_eq!(calls.get(), 3);
    }

    fn store_in(dir: &Path) -> (PathBuf, EventStore) {
        let db = dir.join("thor.db");
        let store = EventStore::new(&db).unwrap();
        (db, store)
    }

    /// Two conversations that end their turns in turn each keep their own answer.
    #[test]
    fn two_sessions_asking_in_turn_do_not_throw_each_others_readings_away() {
        let dir = tempfile::tempdir().unwrap();
        let (db, store) = store_in(dir.path());
        let calls = Cell::new(0);
        let ask = |session: &str| {
            readings(&db, &store, "demo", session, 1_000, None, false, || {
                calls.set(calls.get() + 1);
                "3 item(s)".to_string()
            }, || None)
        };
        for _ in 0..3 {
            ask("s1");
            ask("s2");
        }
        assert_eq!(calls.get(), 2, "one reading per session, not one per Stop");
        for n in 0..SLOTS_KEPT + 3 {
            readings(&db, &store, "demo", &format!("more-{n}"), 1_000, None, false, || "x".to_string(), || None);
        }
        assert_eq!(read_all(&db).len(), SLOTS_KEPT, "the file keeps a fixed number of answers");
    }

    #[test]
    fn the_second_ask_uses_the_kept_readings_until_the_log_moves() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_in(dir.path());
        let (owed_calls, rot_calls) = (Cell::new(0), Cell::new(0));
        let ask = |store: &EventStore, want_rot: bool| {
            readings(
                &db,
                store,
                "demo",
                "s1",
                1_000_000,
                None,
                want_rot,
                || {
                    owed_calls.set(owed_calls.get() + 1);
                    "3 item(s)".to_string()
                },
                || {
                    rot_calls.set(rot_calls.get() + 1);
                    Some("1 item(s) owe a verdict".to_string())
                },
            )
        };
        assert_eq!(ask(&store, true), ("3 item(s)".to_string(), Some("1 item(s) owe a verdict".to_string())));
        assert_eq!(ask(&store, true).0, "3 item(s)");
        assert_eq!((owed_calls.get(), rot_calls.get()), (1, 1), "the second ask worked nothing out");
        // A project on the weekly rhythm never asked for the rot: it is not worked out, and
        // asked later it is worked out once.
        assert_eq!(ask(&store, false).1, None);
        assert_eq!(rot_calls.get(), 1);
        // The log moved: both are made again.
        store.append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, "P:a", None, "a").unwrap();
        ask(&store, true);
        assert_eq!((owed_calls.get(), rot_calls.get()), (2, 2));
    }

    /// THE HELD TURN: the first ask makes the readings and starts the evaluation (which writes
    /// to the log); every later Stop of the turn asks again with the evaluation open and finds
    /// the same readings, however much the log gained in between.
    #[test]
    fn the_readings_follow_the_evaluation_the_ask_started() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_in(dir.path());
        let calls = Cell::new(0);
        let ask = |store: &EventStore, open: Option<&str>| {
            readings(&db, store, "demo", "s1", 1_000_000, open, true, || {
                calls.set(calls.get() + 1);
                "3 item(s)".to_string()
            }, || {
                calls.set(calls.get() + 1);
                None
            })
        };
        let tip_before = store.cache_fingerprint().ok();
        ask(&store, None);
        assert_eq!(calls.get(), 2);
        // The ask starts the evaluation: its records move the log.
        store.append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, "P:start", None, "a").unwrap();
        carry_over(&db, "demo", "s1", 1_000_000, tip_before, "evaluation-start-demo-1");
        // More writes, then the next Stop: the evaluation is open, the readings are the kept ones.
        store.append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, "P:later", None, "b").unwrap();
        assert_eq!(ask(&store, Some("evaluation-start-demo-1")).0, "3 item(s)");
        assert_eq!(calls.get(), 2, "nothing was worked out again");
        // Readings kept for something else are not moved: a later start finds none.
        assert_eq!(ask(&store, Some("evaluation-start-demo-2")).0, "3 item(s)");
        assert_eq!(calls.get(), 4, "another evaluation has readings of its own");
    }

    #[test]
    fn another_session_a_later_hour_or_a_changed_sidecar_asks_again() {
        let dir = tempfile::tempdir().unwrap();
        let (db, store) = store_in(dir.path());
        let owed_calls = Cell::new(0);
        let ask = |session: &str, now: i64| {
            readings(&db, &store, "demo", session, now, None, false, || {
                owed_calls.set(owed_calls.get() + 1);
                "x".to_string()
            }, || None)
        };
        ask("s1", 1_000_000);
        ask("s1", 1_000_100);
        assert_eq!(owed_calls.get(), 1);
        ask("s2", 1_000_100);
        assert_eq!(owed_calls.get(), 2, "another session");
        ask("s2", 1_000_100 + MAX_AGE_SECS);
        assert_eq!(owed_calls.get(), 3, "an hour later");
        std::fs::write(dir.path().join(crate::thor_bugs::FILE), "{}").unwrap();
        ask("s2", 1_000_100 + MAX_AGE_SECS);
        assert_eq!(owed_calls.get(), 4, "a new bug candidate file");
    }

    /// Readings kept in one hour are not moved to an evaluation started in another hour: the
    /// scope no longer matches, so `carry_over` leaves them as they are.
    #[test]
    fn readings_of_another_hour_are_not_carried_over_to_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_in(dir.path());
        let tip_before = store.cache_fingerprint().ok();
        readings(&db, &store, "demo", "s1", 1_000_000, None, false, || "3 item(s)".to_string(), || None);
        store.append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, "P:start", None, "a").unwrap();

        carry_over(&db, "demo", "s1", 1_000_000 + MAX_AGE_SECS, tip_before, "evaluation-start-demo-1");
        let anchor = read_all(&db)["demo|s1"].anchor.clone();
        assert!(anchor.starts_with("tip "), "readings of an earlier hour stay under their log position: {anchor}");

        carry_over(&db, "demo", "s1", 1_000_000, tip_before, "evaluation-start-demo-1");
        assert_eq!(read_all(&db)["demo|s1"].anchor, "start evaluation-start-demo-1", "the same hour moves them");
    }

    /// When more answers are kept than fit, the one made in the oldest hour goes first.
    #[test]
    fn the_answer_of_the_oldest_hour_is_the_one_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let (db, store) = store_in(dir.path());
        readings(&db, &store, "demo", "oldest", 1_000, None, false, || "x".to_string(), || None);
        for n in 0..SLOTS_KEPT {
            readings(&db, &store, "demo", &format!("newer-{n}"), 1_000_000, None, false, || "x".to_string(), || None);
        }
        let kept = read_all(&db);
        assert_eq!(kept.len(), SLOTS_KEPT);
        assert!(!kept.contains_key("demo|oldest"), "the oldest hour was evicted: {:?}", kept.keys().collect::<Vec<_>>());
        assert!(kept.contains_key("demo|newer-0"), "the newer answers stay");
    }
}
