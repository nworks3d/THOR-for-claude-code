//! WHAT A SESSION START AND THE HEALTH CHECK SAY ABOUT A SHIP THAT FAILS.
//!
//! `sync ship` sends the memory to the other machine and records its last attempt in a small file
//! beside the memory (`sync-ship-state.json`, written by `ops::ship_state`). A receiver that does not
//! answer is already said in plain words (`replica_reach`). Any OTHER reason a ship failed (the
//! shared secret was refused, the store could not be opened, the receiver rejected a batch) stood
//! only in the long health report, so the other machine could fall behind for weeks with nobody
//! told. This module reads that file, as `backup_seen` reads the safety copy's, and gives the one
//! sentence for the session start and for the short summary of the health check.
//!
//! Silent when this machine never shipped, when the last attempt worked, and when nothing has tried
//! for more than two days (the ship was switched off: a failure nobody retries is not news at every
//! start). The caller says nothing from here while the receiver is known not to answer, since that
//! line already names it.

use crate::failing_run::{date, quoted_reason, read_state, still_tried};
use std::path::Path;

/// The file `sync ship` keeps its last attempt in, beside the memory.
const FILE: &str = "sync-ship-state.json";

/// The sentence about a ship that is failing now, or `None`.
pub fn problem_words(db: &Path, now: i64) -> Option<String> {
    let state = read_state(db, FILE)?;
    let reason = quoted_reason(state.get("last_attempt_error").and_then(|v| v.as_str())?);
    let attempt = state.get("last_attempt_unix").and_then(|v| v.as_i64()).unwrap_or(0);
    if !still_tried(attempt, now) {
        return None;
    }
    let covered = match state.get("completed_unix").and_then(|v| v.as_i64()).unwrap_or(0) {
        0 => "no copy has reached the other machine yet".to_string(),
        at => format!("the last copy that reached it is of {}", date(at)),
    };
    Some(format!(
        "the last attempt to send the memory to the other machine failed on {}{reason}; {covered}. Next step: ask your assistant to run \
         the ship by hand and read what it says.",
        date(attempt)
    ))
}

/// The line a session start puts in front of the assistant.
pub fn session_line(db: &Path, now: i64) -> Option<String> {
    problem_words(db, now).map(|words| format!("[THOR] PROBLEM: {words} Tell the person in one plain sentence."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_000_000;
    /// A session-start line stays short enough to read at a glance.
    const MAX_LINE_BYTES: usize = 600;

    fn store(state: Option<serde_json::Value>) -> (tempfile::TempDir, std::path::PathBuf) {
        crate::failing_run::fixture(FILE, state)
    }

    #[test]
    fn a_failed_ship_is_said_with_its_date_reason_and_last_success() {
        let (_dir, db) = store(Some(serde_json::json!({
            "completed_unix": NOW - 4 * 86_400, "last_attempt_unix": NOW - 600, "last_attempt_error": "receiver rejected the shared secret (401)"
        })));
        let line = session_line(&db, NOW).expect("a failed ship is said");
        assert!(line.contains(&format!("failed on {}", date(NOW - 600))) && line.contains("shared secret (401)"), "{line}");
        assert!(line.contains(&format!("the last copy that reached it is of {}", date(NOW - 4 * 86_400))) && line.contains("Next step"), "{line}");
        assert!(line.is_ascii() && line.len() < MAX_LINE_BYTES, "{} bytes", line.len());
    }

    #[test]
    fn a_ship_that_never_worked_says_so() {
        let (_dir, db) = store(Some(serde_json::json!({ "last_attempt_unix": NOW - 60, "last_attempt_error": "connection refused" })));
        let words = problem_words(&db, NOW).unwrap();
        assert!(words.contains("no copy has reached the other machine yet"), "{words}");
    }

    #[test]
    fn nothing_is_said_when_the_ship_works_was_never_set_up_or_is_no_longer_tried() {
        let (_none, no_file) = store(None);
        assert_eq!(session_line(&no_file, NOW), None, "this machine never shipped");
        let (_ok, works) = store(Some(serde_json::json!({ "completed_unix": NOW - 60, "last_attempt_unix": NOW - 60 })));
        assert_eq!(session_line(&works, NOW), None, "the last attempt worked");
        let (_off, switched_off) = store(Some(serde_json::json!({
            "completed_unix": NOW - 30 * 86_400, "last_attempt_unix": NOW - 20 * 86_400, "last_attempt_error": "x"
        })));
        assert_eq!(session_line(&switched_off, NOW), None, "nothing has tried for weeks: the ship was switched off");
        let (_bad, broken) = store(None);
        std::fs::write(thor_core::sidecar::beside(&broken, FILE), "not json").unwrap();
        assert_eq!(session_line(&broken, NOW), None);
    }
}
