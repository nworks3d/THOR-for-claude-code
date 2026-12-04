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

type Lines = BTreeMap<String, String>;

/// What broke, for one rule that fired: the length rule says how long the
/// answer was against its limit, any other rule says its own (short) reminder.
pub fn detail(rule_id: &str, min_chars: usize, chars: usize, said: &str) -> String {
    if rule_id == crate::length_reminder::RULE_ID && min_chars > 0 {
        return format!("it was {chars} characters; the limit is {min_chars} unless the question really needs more");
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
    let _ = crate::store_dir::update_json(&path(db), |all: &mut Lines| {
        all.insert(session.to_string(), line.to_string());
        if all.len() > SESSIONS_KEPT {
            let first = all.keys().find(|k| k.as_str() != session).cloned();
            if let Some(first) = first {
                all.remove(&first);
            }
        }
    });
}

/// The line waiting for `session`, taken off the record: said once.
pub fn take(db: &Path, session: &str) -> Option<String> {
    if !std::fs::read_to_string(path(db)).is_ok_and(|text| text.contains(session)) {
        return None;
    }
    crate::store_dir::update_json(&path(db), |all: &mut Lines| all.remove(session)).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_rule_says_how_long_and_other_rules_say_their_own_words() {
        assert_eq!(
            detail("answer-is-too-long", 1000, 1430, "ignored"),
            "it was 1430 characters; the limit is 1000 unless the question really needs more"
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
}
