//! What `backup_seen` and `ship_seen` share: reading the small state file a scheduled run keeps
//! beside the memory, and the words of a failure that is still being retried.

use std::path::Path;

/// A failure whose last attempt is older than this is no longer being retried.
const RETRIED_WITHIN_SECS: i64 = 2 * 86_400;

/// The longest reason quoted.
const REASON_CHARS: usize = 160;

/// The state file `file` beside the memory `db`, as JSON; a byte-order mark in front is ignored.
/// `None` when it is missing or is not JSON.
pub(crate) fn read_state(db: &Path, file: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(thor_core::sidecar::beside(db, file)).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The date (`YYYY-MM-DD`) of a unix time.
pub(crate) fn date(unix: i64) -> String {
    crate::time::iso8601_from_unix(unix).chars().take(10).collect()
}

/// Whether a run whose last attempt was at `attempt` is still being tried: a failure nobody
/// retries (the run was switched off) is not news at every start.
pub(crate) fn still_tried(attempt: i64, now: i64) -> bool {
    attempt > 0 && now - attempt <= RETRIED_WITHIN_SECS
}

/// The reason of a failure, cut to `REASON_CHARS` and put in brackets after a space; empty when
/// there is none.
pub(crate) fn quoted_reason(reason: &str) -> String {
    let cut: String = reason.chars().take(REASON_CHARS).collect();
    match cut.trim() {
        "" => String::new(),
        why => format!(" ({why})"),
    }
}

/// A memory file in a new folder, with the state file `file` holding `state` when there is one.
#[cfg(test)]
pub(crate) fn fixture(file: &str, state: Option<serde_json::Value>) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    if let Some(state) = state {
        std::fs::write(thor_core::sidecar::beside(&db, file), state.to_string()).unwrap();
    }
    (dir, db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_file_with_a_byte_order_mark_is_read_like_one_without() {
        let (dir, db) = fixture("state.json", None);
        std::fs::write(dir.path().join("state.json"), "\u{feff}{\"a\": 1}").unwrap();
        assert_eq!(read_state(&db, "state.json"), Some(serde_json::json!({"a": 1})));
        std::fs::write(dir.path().join("state.json"), "not json").unwrap();
        assert_eq!(read_state(&db, "state.json"), None);
        assert_eq!(read_state(&db, "missing.json"), None);
    }

    #[test]
    fn a_run_is_still_tried_for_two_days_after_its_last_attempt() {
        let now = 1_796_000_000;
        assert!(still_tried(now - 600, now));
        assert!(still_tried(now - 2 * 86_400, now));
        assert!(!still_tried(now - 2 * 86_400 - 1, now));
        assert!(!still_tried(0, now));
    }

    #[test]
    fn a_reason_is_bracketed_cut_and_left_out_when_empty() {
        assert_eq!(quoted_reason(" no route "), " (no route)");
        assert_eq!(quoted_reason("  "), "");
        assert_eq!(quoted_reason(&"x".repeat(500)).len(), 160 + 3);
    }
}
