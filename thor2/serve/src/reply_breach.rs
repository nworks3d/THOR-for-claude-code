//! A BREACH OF A REPLY RULE THAT IS SAID AT THE NEXT PROMPT, NOT HELD.
//!
//! A reply rule that holds the turn at Stop (`on_break: "hold"`, the default)
//! makes the assistant write its answer a second time under the first, so the
//! owner reads everything twice. Claude Code has no hook before an answer is
//! shown, so the hold cannot be prevented, only avoided. A rule with
//! `on_break: "next_prompt"` is avoided: Stop holds nothing, the breach is
//! recorded here, and the session's next `UserPromptSubmit` hands the
//! assistant one plain line about it, once. The record is then cleared.
//!
//! One small sidecar beside the store, one line per session (the newest breach
//! replaces an older one that was never handed over: it is said once, never
//! twice). Best effort like every other sidecar: one that cannot be read or
//! written loses a line, never a turn.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The sidecar beside the store.
pub const FILE: &str = "reply-breach-notes.json";

/// How many sessions the sidecar keeps a line for (the most recent ones).
const SESSIONS_KEPT: usize = 50;

/// The longest the line is, in characters.
const LINE_MAX_CHARS: usize = 700;

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

/// One session's waiting line and when it was recorded (unix seconds).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Entry {
    t: i64,
    line: String,
}

type Lines = BTreeMap<String, Entry>;

/// What broke, for one rule that fired: the length rule says how long the
/// answer was against its limit, any other rule says its own (short) reminder.
pub fn detail(rule_id: &str, min_chars: usize, chars: usize, said: &str) -> String {
    if rule_id == crate::length_reminder::RULE_ID && min_chars > 0 {
        return format!(
            "it was {chars} characters; the limit is {min_chars} unless the question really needs more; cut the run-up, the restating and what was not asked"
        );
    }
    said.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').to_string()
}

/// The one line handed over at the next prompt, from the details of every rule
/// that broke on the last answer. `None` when nothing broke.
pub fn line(details: &[&str]) -> Option<String> {
    if details.is_empty() {
        return None;
    }
    let broke = details.join("; ");
    let line = format!(
        "[THOR] Your last answer broke a reply rule: {broke}. Do not write that answer again; keep this one within the rule."
    );
    match line.chars().count() <= LINE_MAX_CHARS {
        true => Some(line),
        false => Some(format!("{}...", line.chars().take(LINE_MAX_CHARS).collect::<String>())),
    }
}

/// Keep `line` for `session`'s next prompt, replacing one not yet handed over.
pub fn record(db: &Path, session: &str, line: &str) {
    record_at(db, session, line, thor_core::time::now_unix());
}

/// `record` with the time given: past `SESSIONS_KEPT` sessions the one recorded longest ago goes.
fn record_at(db: &Path, session: &str, line: &str, now: i64) {
    let _ = crate::store_dir::update_json(&path(db), |all: &mut Lines| {
        all.insert(session.to_string(), Entry { t: now, line: line.to_string() });
        if all.len() > SESSIONS_KEPT {
            let oldest = all.iter().filter(|(k, _)| k.as_str() != session).min_by_key(|(_, e)| e.t).map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                all.remove(&oldest);
            }
        }
    });
}

/// The line waiting for `session`, taken off the record: said once.
pub fn take(db: &Path, session: &str) -> Option<String> {
    if !std::fs::read_to_string(path(db)).is_ok_and(|text| text.contains(session)) {
        return None;
    }
    crate::store_dir::update_json(&path(db), |all: &mut Lines| all.remove(session)).ok().flatten().map(|e| e.line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_rule_says_how_long_and_other_rules_say_their_own_words() {
        assert_eq!(
            detail("answer-is-too-long", 1000, 1430, "ignored"),
            "it was 1430 characters; the limit is 1000 unless the question really needs more; cut the run-up, the restating and what was not asked"
        );
        assert_eq!(detail("other", 600, 900, "Open with  a TLDR.\n"), "Open with a TLDR");
        assert_eq!(line(&[]), None);
        let said = line(&["a", "b"]).unwrap();
        assert!(said.starts_with("[THOR] Your last answer broke a reply rule: a; b. "), "{said}");
        assert!(said.is_ascii());
    }

    #[test]
    fn a_line_is_recorded_per_session_and_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert_eq!(take(&db, "s1"), None);
        assert!(!path(&db).exists(), "nothing is written when nothing is said");
        record(&db, "s1", "old");
        record(&db, "s1", "new");
        record(&db, "s2", "other");
        assert_eq!(take(&db, "s1").as_deref(), Some("new"), "the newest breach replaces an unsaid one");
        assert_eq!(take(&db, "s1"), None, "said once");
        assert_eq!(take(&db, "s2").as_deref(), Some("other"));
    }

    /// Past the limit the session recorded longest ago goes, not the one that sorts first.
    #[test]
    fn the_oldest_session_is_dropped_not_the_first_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        // "a-old" sorts first but is the newest; "z-oldest" sorts last but is the oldest.
        record_at(&db, "z-oldest", "oldest", 1);
        record_at(&db, "a-old", "newest", 1_000_000);
        for n in 0..(SESSIONS_KEPT as i64 - 2) {
            record_at(&db, &format!("m{n:03}"), "mid", 10 + n);
        }
        assert!(take(&db, "z-oldest").is_some(), "still within the limit");
        record_at(&db, "z-oldest", "oldest", 1);
        record_at(&db, "m-extra", "mid", 500);
        assert_eq!(take(&db, "z-oldest"), None, "the oldest one was dropped");
        assert_eq!(take(&db, "a-old").as_deref(), Some("newest"), "the first by name is kept");
    }
}
