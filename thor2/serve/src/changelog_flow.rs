//! The changelog-and-version-numbers flow, asked once per code project.
//!
//! WHAT IT IS. A project that has its own memory (a scope) is asked ONE
//! question, with its two reasons: shall the assistant keep a changelog and
//! version numbers there? On yes, a few starter notes (`ops::install::
//! changelog_flow_notes` and the commit note) already know what has to happen
//! at a commit, a tag and a release. On no, those notes are not shown in that
//! project and the question never comes back there. It is never a hard stop:
//! nothing is refused, whatever the answer.
//!
//! THE ANSWER lives in one small file beside the store, `changelog-flow.json`:
//! `{"<project key>": "on" | "off"}`, the key being `checkout::project_match_key`
//! of the project name (case, spaces and hyphens do not open a second answer).
//! Written atomically through `store_dir`, under its lock. A project with no
//! entry has not been asked yet.
//!
//! THE FILTER. `DecayContext::load` reads the projects that said "off" once
//! per call, and `is_stale_at` hides the flow notes (`NOTE_IDS`) at those
//! projects only. No other note is touched, and a project with no answer or
//! with "on" still sees them.
//!
//! THE SAFETY NET. The installer prints the question when it registers a git
//! project for the first time. A git project that never got an answer is asked
//! again by one line at its first commit moment of a session, once per session,
//! until an answer is on record (`ask_once_this_session`). A folder that is not
//! a code project (`install --topic`) is never asked.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// The file beside the store.
pub const FILE: &str = "changelog-flow.json";

/// The file that remembers which session was already asked about which project.
pub const ASKED_FILE: &str = "changelog-flow-asked.json";

/// How many (session, project) pairs the asked file remembers; older ones are forgotten.
const ASKED_KEPT: usize = 200;

/// The tag every flow note carries, so they can be recognised.
pub const TAG: &str = "changelog-flow";

/// The ids of every flow note: the commit note (it keeps the id the starter
/// pack always had) and the three release notes. The filter works on these ids.
pub const NOTE_IDS: &[&str] = &[
    "changelog-with-every-user-visible-change",
    "changelog-flow-release-opens-with-what-changed",
    "changelog-flow-versions-move-in-small-steps",
    "changelog-flow-read-the-version-from-git",
];

/// The question, exactly as the assistant puts it to the person (it is
/// written in English here and the assistant says it in the person's language).
/// No figure stands behind either reason, so none is given.
pub const QUESTION: &str = "Shall I keep a changelog and version numbers for this project? Two reasons: a fault is found much faster, because you can see in which version it came in, and it saves effort and cost, because I read the changelog instead of digging through the whole history. Just say yes or no.";

/// The project key the answers are filed under.
pub fn key_of(project: &str) -> String {
    model::checkout::project_match_key(project)
}

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

fn read_map(file: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

/// The recorded answer of `project`: `Some(true)` yes, `Some(false)` no, `None`
/// not asked yet (or a file that cannot be read).
pub fn answer(db: &Path, project: &str) -> Option<bool> {
    let key = key_of(project);
    if key.is_empty() {
        return None;
    }
    match read_map(&path(db)).get(&key).map(String::as_str) {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    }
}

/// The keys of the projects that said no.
pub fn off_keys(db: &Path) -> HashSet<String> {
    read_map(&path(db)).into_iter().filter(|(_, v)| v == "off").map(|(k, _)| k).collect()
}

/// What `set` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A first answer for this project.
    Recorded,
    /// The answer was the other one and is now this one.
    Switched,
    /// The same answer was on record already: nothing written.
    Unchanged,
}

/// Record the answer of `project`. Atomic and locked; asking twice with the
/// same answer writes nothing the second time.
pub fn set(db: &Path, project: &str, on: bool) -> Result<Change, String> {
    let key = key_of(project);
    if key.is_empty() {
        return Err("this project has no name to record an answer under".to_string());
    }
    let file = path(db);
    let word = if on { "on" } else { "off" };
    let mut change = Change::Unchanged;
    crate::store_dir::update_json_durable(&file, |map: &mut BTreeMap<String, String>| {
        let before = map.get(&key).cloned();
        if before.as_deref() != Some(word) {
            map.insert(key.clone(), word.to_string());
            change = if before.is_none() { Change::Recorded } else { Change::Switched };
        }
    })
    .map_err(|e| format!("{} was not changed: {e}", file.display()))?;
    Ok(change)
}

/// Whether `id` is one of the flow notes.
pub fn is_flow_note(id: &str) -> bool {
    NOTE_IDS.contains(&id)
}

/// The installer, as the question block names it: the `install` program that
/// sits next to the running program, with forward slashes.
pub fn install_command() -> String {
    let name = if cfg!(windows) { "install.exe" } else { "install" };
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join(name)))
        .map(|p| p.display().to_string().replace('\\', "/"))
        .unwrap_or_else(|| "install".to_string())
}

/// The block that tells the assistant to ask the question now, and what to
/// run with the answer. `intro` says why it shows up here.
pub fn ask_block(intro: &str, install: &str, db: &Path) -> String {
    let db = db.display().to_string().replace('\\', "/");
    format!(
        "{intro}\n  Ask the person this ONE question now, in their own language, in your next reply:\n  \"{QUESTION}\"\n  On yes, from inside this project's folder run:  \"{install}\" --set-changelog-flow on --db \"{db}\"\n  On no, from inside this project's folder run:  \"{install}\" --set-changelog-flow off --db \"{db}\"\n  A no is final for this project: it is never raised there again, and nothing is ever blocked either way."
    )
}

/// The one line the first commit of a session carries while a git project has
/// no answer on record.
pub fn commit_line(project: &str, install: &str, db: &Path) -> String {
    ask_block(
        &format!("THOR: the project '{project}' has not been asked yet whether to keep a changelog and version numbers."),
        install,
        db,
    )
}

/// Whether the question may ride along with this session's commit moment: true
/// the first time for (session, project), and with `record` the pair is
/// remembered so the rest of the session stays quiet. A file that cannot be
/// read or written means the line is shown, never lost.
pub fn ask_once_this_session(db: &Path, session_id: &str, project: &str, record: bool) -> bool {
    let file = thor_core::sidecar::beside(db, ASKED_FILE);
    let entry = format!("{session_id}\t{}", key_of(project));
    let seen = |asked: &Vec<String>| asked.contains(&entry);
    if !record {
        let asked: Vec<String> = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        return !seen(&asked);
    }
    crate::store_dir::update_json(&file, |asked: &mut Vec<String>| {
        if seen(asked) {
            return false;
        }
        asked.push(entry.clone());
        let skip = asked.len().saturating_sub(ASKED_KEPT);
        asked.drain(..skip);
        true
    })
    .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_recorded_read_back_and_a_repeat_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        assert_eq!(answer(&db, "Alpha tool"), None);
        assert_eq!(set(&db, "Alpha tool", false), Ok(Change::Recorded));
        assert_eq!(answer(&db, "alpha-tool"), Some(false), "case and spaces do not open a second answer");
        assert_eq!(set(&db, "Alpha tool", false), Ok(Change::Unchanged));
        assert_eq!(set(&db, "Alpha tool", true), Ok(Change::Switched));
        assert_eq!(answer(&db, "Alpha tool"), Some(true));
        assert_eq!(answer(&db, "beta"), None, "another project is not asked about");
        assert!(off_keys(&db).is_empty());
        set(&db, "beta", false).unwrap();
        assert_eq!(off_keys(&db), HashSet::from(["beta".to_string()]));
    }

    #[test]
    fn the_question_names_both_reasons_and_no_figure() {
        assert!(QUESTION.contains("a fault is found much faster") && QUESTION.contains("saves effort and cost"));
        assert!(QUESTION.contains("yes or no"));
        assert!(!QUESTION.chars().any(|c| c.is_ascii_digit()), "no figure stands behind either reason");
    }

    #[test]
    fn a_session_is_asked_once_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        assert!(ask_once_this_session(&db, "s1", "alpha", true));
        assert!(!ask_once_this_session(&db, "s1", "Alpha", true), "same session, same project");
        assert!(ask_once_this_session(&db, "s2", "alpha", true), "a new session is asked again");
        assert!(ask_once_this_session(&db, "s1", "beta", true), "another project is its own question");
        assert!(ask_once_this_session(&db, "s3", "alpha", false) && ask_once_this_session(&db, "s3", "alpha", false), "no record, no silence");
    }

    #[test]
    fn an_answer_file_with_a_byte_order_mark_is_read_and_a_broken_one_means_not_asked() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        std::fs::write(thor_core::sidecar::beside(&db, FILE), "\u{feff}{\"alpha\": \"on\"}").unwrap();
        assert_eq!(answer(&db, "alpha"), Some(true), "a file written with a BOM is still read");
        std::fs::write(thor_core::sidecar::beside(&db, FILE), "not json").unwrap();
        assert_eq!(answer(&db, "alpha"), None, "an unreadable file means not asked yet");
        assert!(off_keys(&db).is_empty());
    }

    #[test]
    fn a_project_with_no_name_has_no_answer_and_none_can_be_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        assert_eq!(answer(&db, ""), None);
        let err = set(&db, "", true).unwrap_err();
        assert!(err.contains("no name"), "{err}");
        assert!(!thor_core::sidecar::beside(&db, FILE).exists(), "nothing was written");
    }

    #[test]
    fn the_asked_file_forgets_the_oldest_pairs_beyond_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        for n in 0..ASKED_KEPT + 5 {
            assert!(ask_once_this_session(&db, &format!("s{n}"), "alpha", true));
        }
        let text = std::fs::read_to_string(thor_core::sidecar::beside(&db, ASKED_FILE)).unwrap();
        let kept: Vec<String> = serde_json::from_str(&text).unwrap();
        assert_eq!(kept.len(), ASKED_KEPT);
        assert!(ask_once_this_session(&db, "s0", "alpha", false), "the oldest pair was forgotten");
        assert!(!ask_once_this_session(&db, &format!("s{}", ASKED_KEPT + 4), "alpha", false), "the newest is remembered");
    }

    #[test]
    fn the_question_block_names_the_project_the_question_and_both_installer_calls() {
        let db = Path::new("C:/data/thor.db");
        let block = commit_line("alpha", "C:/thor2/install.exe", db);
        assert!(block.contains("the project 'alpha' has not been asked yet"), "{block}");
        assert!(block.contains(QUESTION), "{block}");
        assert!(block.contains("\"C:/thor2/install.exe\" --set-changelog-flow on --db \"C:/data/thor.db\""), "{block}");
        assert!(block.contains("\"C:/thor2/install.exe\" --set-changelog-flow off --db \"C:/data/thor.db\""), "{block}");
    }

    #[test]
    fn the_installer_command_is_a_forward_slash_path_to_the_install_program() {
        let command = install_command();
        assert!(!command.contains('\\'),"{command}");
        let name = if cfg!(windows) { "install.exe" } else { "install" };
        assert!(command.ends_with(name), "{command}");
    }
}
