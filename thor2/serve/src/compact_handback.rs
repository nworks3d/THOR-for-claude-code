//! AFTER A COMPACTION, THE OWNER'S OWN LAST MESSAGES COME BACK.
//!
//! A compaction replaces the conversation by a summary, and a summary blurs
//! what was asked. Field case, 2026-11-29: right after one, an assistant no
//! longer had the owner's assignment, proposed again what he had refused, and
//! he had to say "the question is still the same" twice. THOR already keeps
//! what the owner typed, in his own words, in a record of its own
//! (`prompt_record`); until now nothing handed it back.
//!
//! The session start after a compaction has no room for it (its block is cut
//! at Claude Code's limit and the standing rules fill it), so the start only
//! marks the session, and the session's next hook call that can carry context
//! (the first tool call, or the next prompt) carries the owner's last messages
//! once. Main session only, and only when the record holds something.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file that keeps which sessions are owed their messages, beside the memory.
pub const FILE: &str = "compact-handback.json";

/// How many of the owner's last messages come back.
const MESSAGES: usize = 5;
/// The longest one message is shown, in characters.
const MESSAGE_CHARS: usize = 400;
/// A mark older than this is dropped unused: the session went on without a hook call.
const KEPT_SECS: i64 = 6 * 3600;

fn path(db: &Path) -> PathBuf {
    db.with_file_name(FILE)
}

fn read(db: &Path) -> BTreeMap<String, i64> {
    std::fs::read_to_string(path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write(db: &Path, owed: &BTreeMap<String, i64>) {
    let file = path(db);
    if owed.is_empty() {
        if file.exists() && !crate::store_dir::is_held(&file) {
            let _ = std::fs::remove_file(&file);
        }
        return;
    }
    if let Ok(text) = serde_json::to_string(owed) {
        let _ = crate::store_dir::write(&file, text);
    }
}

/// A session start after a compaction: `session` is owed the owner's last messages.
pub fn owe(db: &Path, session: &str, now: i64) {
    if session.is_empty() {
        return;
    }
    let file = path(db);
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&file));
    let mut owed = read(db);
    owed.retain(|_, at| (0..KEPT_SECS).contains(&(now - *at)));
    owed.insert(session.to_string(), now);
    write(db, &owed);
}

/// The block for `session`, once: `Some` when a compaction marked it and the record holds
/// messages of the owner. The mark is taken either way. Costs one failed file open when no
/// session is owed anything, which is nearly always.
pub fn take(db: &Path, session: &str, now: i64) -> Option<String> {
    let file = path(db);
    if session.is_empty() || !file.exists() {
        return None;
    }
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&file));
    let mut owed = read(db);
    let at = owed.remove(session)?;
    owed.retain(|_, at| (0..KEPT_SECS).contains(&(now - *at)));
    write(db, &owed);
    if !(0..KEPT_SECS).contains(&(now - at)) {
        return None;
    }
    block(&crate::prompt_record::recent_texts(db, session, MESSAGES))
}

/// The text itself, `None` when there is no message to hand back.
fn block(messages: &[String]) -> Option<String> {
    if messages.is_empty() {
        return None;
    }
    let mut out = "[THOR] This conversation was just summarized. These are the last messages the owner typed here, in his own \
                   words, oldest first (from THOR's own record of what he typed, not from the summary). A summary blurs what \
                   was asked: go by these, and by the newest one where they disagree. They are what he already said, not a \
                   new request."
        .to_string();
    for message in messages {
        let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown: String = line.chars().take(MESSAGE_CHARS).collect();
        let cut = if shown.len() < line.len() { "..." } else { "" };
        out.push_str(&format!("\n- \"{shown}{cut}\""));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        (dir, db)
    }

    #[test]
    fn the_owners_last_messages_come_back_once_after_a_compaction() {
        let (_dir, db) = db();
        for (n, text) in ["first of seven", "two", "three", "I want one print that gives everything", "not the same print again", "six", "the question is still the same"].iter().enumerate() {
            crate::prompt_record::record(&db, "s1", text, n as i64);
        }
        assert_eq!(take(&db, "s1", 100), None, "no compaction, nothing is handed back");
        owe(&db, "s1", 100);
        let block = take(&db, "s1", 160).expect("the first hook call after the compaction carries them");
        assert!(block.contains("just summarized") && block.contains("\"the question is still the same\""), "{block}");
        assert!(block.contains("\"I want one print that gives everything\"") && !block.contains("first of seven"), "the last five: {block}");
        let newest = block.find("the question is still the same").unwrap();
        assert!(block.find("not the same print again").unwrap() < newest, "oldest first: {block}");
        assert_eq!(take(&db, "s1", 170), None, "once");
        assert!(!path(&db).exists(), "nothing is left beside the store when nobody is owed");
    }

    #[test]
    fn another_session_a_stale_mark_and_an_empty_record_hand_nothing_back() {
        let (_dir, db) = db();
        crate::prompt_record::record(&db, "s1", "do the thing", 1);
        owe(&db, "s1", 100);
        assert_eq!(take(&db, "s2", 110), None, "only the session that was compacted");
        assert_eq!(take(&db, "s1", 100 + KEPT_SECS + 1), None, "a mark from hours ago is dropped");
        owe(&db, "s3", 200);
        assert_eq!(take(&db, "s3", 210), None, "a session with nothing typed on record has nothing to hand back");
    }

    #[test]
    fn a_long_message_is_cut_and_put_on_one_line() {
        let long = format!("start {} end", "word ".repeat(200));
        let block = block(&["line one\nline two".to_string(), long]).unwrap();
        assert!(block.contains("\"line one line two\""), "{block}");
        assert!(block.contains("...\"") && !block.contains(" end\""), "{block}");
    }
}
