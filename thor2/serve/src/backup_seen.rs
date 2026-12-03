//! WHAT A SESSION START AND THE HEALTH CHECK SAY ABOUT A SAFETY COPY THAT FAILS.
//!
//! The backup runs when a conversation starts. When it failed it said so on its
//! own error output and nowhere an assistant reads: the reason stood only in the
//! long health report, so a copy that stopped (a NAS that is off, a sign-in that
//! ran out) could stay stopped for weeks with nobody told.
//! The backup already keeps what happened in a small file beside the memory
//! (`backup-state.json`, written by `ops::backup_state`). This module reads that
//! file and gives the one sentence that goes in front of the assistant at every
//! session start and into the short summary of the health check.
//!
//! Silent when no copy was ever set up, when the last attempt worked, and when
//! nothing has tried for more than two days (the copy was switched off: a
//! failure nobody is retrying is not news at every start).

use crate::failing_run::{date, quoted_reason, read_state, still_tried};
use std::path::Path;

/// The file the backup keeps its last attempt in, beside the memory.
const FILE: &str = "backup-state.json";

/// The sentence about a safety copy that is failing now, or `None`.
pub fn problem_words(db: &Path, now: i64) -> Option<String> {
    let state = read_state(db, FILE)?;
    let number = |name: &str| state.get(name).and_then(|v| v.as_i64()).unwrap_or(0);
    let (since, attempt, last_ok) = (number("failing_since_unix"), number("last_attempt_unix"), number("last_ok_unix"));
    if since <= 0 || !still_tried(attempt, now) {
        return None;
    }
    let reason = quoted_reason(state.get("last_error").and_then(|v| v.as_str()).unwrap_or(""));
    let covered = match last_ok {
        0 => "no copy has been made yet".to_string(),
        at => format!("the last copy that worked is of {}", date(at)),
    };
    Some(format!(
        "the safety copy of the memory has been failing since {}{reason}; {covered}. What was remembered after that is on this \
         computer only, so a dead disk would lose it.",
        date(since)
    ))
}

/// The line a session start puts in front of the assistant.
pub fn session_line(db: &Path, now: i64) -> Option<String> {
    problem_words(db, now).map(|words| {
        format!("[THOR] PROBLEM: {words} Tell the person in one plain sentence, then see what the copy needs (the health check names it).")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(state: Option<serde_json::Value>) -> (tempfile::TempDir, std::path::PathBuf) {
        crate::failing_run::fixture(FILE, state)
    }

    #[test]
    fn a_failing_copy_is_said_with_its_date_and_reason() {
        let now = 1_796_000_000;
        let (_dir, db) = store(Some(serde_json::json!({
            "repo": "acme-backup", "failing_since_unix": now - 3 * 86_400, "last_attempt_unix": now - 600,
            "last_error": "could not reach the remote 'nas'", "last_ok_unix": now - 4 * 86_400
        })));
        let line = session_line(&db, now).expect("a failing copy is said");
        assert!(line.contains("has been failing since 20") && line.contains("could not reach the remote 'nas'"), "{line}");
        assert!(line.contains("the last copy that worked is of 20") && line.contains("Tell the person"), "{line}");
        assert!(line.is_ascii() && line.len() < 600, "{} bytes", line.len());
    }

    #[test]
    fn nothing_is_said_when_the_copy_works_was_never_set_up_or_is_no_longer_tried() {
        let now = 1_796_000_000;
        let (_none, no_file) = store(None);
        assert_eq!(session_line(&no_file, now), None, "no copy was ever set up");
        let (_ok, works) = store(Some(serde_json::json!({ "failing_since_unix": 0, "last_ok_unix": now - 3600 })));
        assert_eq!(session_line(&works, now), None, "the last attempt worked");
        let last_attempt = now - 20 * 86_400;
        assert!(!crate::failing_run::still_tried(last_attempt, now), "a try three weeks ago is no longer being retried");
        let (_off, switched_off) = store(Some(serde_json::json!({
            "failing_since_unix": now - 30 * 86_400, "last_attempt_unix": last_attempt, "last_error": "x"
        })));
        assert_eq!(session_line(&switched_off, now), None, "nothing has tried for weeks: the copy was switched off");
        let (_bad, broken) = store(None);
        std::fs::write(thor_core::sidecar::beside(&broken, FILE), "not json").unwrap();
        assert_eq!(session_line(&broken, now), None);
    }

    #[test]
    fn a_copy_that_never_worked_says_so() {
        let now = 1_796_000_000;
        let (_dir, db) = store(Some(serde_json::json!({ "failing_since_unix": now - 100, "last_attempt_unix": now - 100, "last_error": "" })));
        let words = problem_words(&db, now).unwrap();
        assert!(words.contains("no copy has been made yet") && !words.contains("()"), "{words}");
    }
}
