//! WHAT A SESSION START AND THE HEALTH CHECK SAY ABOUT A SAFETY COPY THAT FAILS.
//!
//! The backup runs when a conversation starts. When it failed it said so on its
//! own error output and nowhere an assistant reads: the reason stood only in the
//! long health report, so a copy that stopped (a NAS that is off, a sign-in that
//! ran out) could stay stopped for weeks with nobody told (audit of 2026-11-29).
//! The backup already keeps what happened in a small file beside the memory
//! (`backup-state.json`, written by `ops::backup_state`). This module reads that
//! file and gives the one sentence that goes in front of the assistant at every
//! session start and into the short summary of the health check.
//!
//! Silent when no copy was ever set up, when the last attempt worked, and when
//! nothing has tried for more than two days (the copy was switched off: a
//! failure nobody is retrying is not news at every start).

use std::path::Path;

/// The file the backup keeps its last attempt in, beside the memory.
const FILE: &str = "backup-state.json";

/// A failure whose last attempt is older than this is no longer being retried.
const RETRIED_WITHIN_SECS: i64 = 2 * 86_400;

/// The longest reason quoted.
const REASON_CHARS: usize = 160;

fn date(unix: i64) -> String {
    crate::time::iso8601_from_unix(unix).chars().take(10).collect()
}

/// The sentence about a safety copy that is failing now, or `None`.
pub fn problem_words(db: &Path, now: i64) -> Option<String> {
    let text = std::fs::read_to_string(db.with_file_name(FILE)).ok()?;
    let state: serde_json::Value = serde_json::from_str(&text).ok()?;
    let number = |name: &str| state.get(name).and_then(|v| v.as_i64()).unwrap_or(0);
    let (since, attempt, last_ok) = (number("failing_since_unix"), number("last_attempt_unix"), number("last_ok_unix"));
    if since <= 0 || now - attempt > RETRIED_WITHIN_SECS {
        return None;
    }
    let reason: String = state.get("last_error").and_then(|v| v.as_str()).unwrap_or("").chars().take(REASON_CHARS).collect();
    let reason = match reason.trim() {
        "" => String::new(),
        why => format!(" ({why})"),
    };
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
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        if let Some(state) = state {
            std::fs::write(db.with_file_name(FILE), state.to_string()).unwrap();
        }
        (dir, db)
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
        let (_off, switched_off) = store(Some(serde_json::json!({
            "failing_since_unix": now - 30 * 86_400, "last_attempt_unix": now - 20 * 86_400, "last_error": "x"
        })));
        assert_eq!(session_line(&switched_off, now), None, "nothing has tried for weeks: the copy was switched off");
        let (_bad, broken) = store(None);
        std::fs::write(broken.with_file_name(FILE), "not json").unwrap();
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
