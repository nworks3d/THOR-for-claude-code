//! THOR'S OWN RECORD OF WHAT THE OWNER TYPED.
//!
//! Every check that accepts the owner's own words (an unpin or a retract on his word, a pin on
//! his word, loosening a rule that needs his go, the answer to the order-earlier step) must not
//! read his messages from Claude Code's saved conversation: an assistant that can append a line
//! to that file can forge a message of his. The UserPromptSubmit hook therefore writes each prompt
//! the owner typed into a file of its own beside the memory, `owner-prompts.jsonl`, and those
//! checks accept a quote only when it is in THIS record AND in the saved conversation. A line
//! found only in the saved conversation counts for nothing. There is no fallback: when the
//! record holds nothing, the owner's message has to arrive through a normal prompt.
//!
//! The file sits in the memory's folder, which `write_guard` keeps (no Edit, Write or shell
//! write may touch it), and PreToolUse refuses a shell command that runs THOR's `serve` with
//! the `hook` subcommand, because that is the one way to make the hook write a line the owner
//! never typed (`hook_forge`). A script file that does it is not seen.
//!
//! One line per prompt: `{"session", "at", "text"}`. The text is the owner's own lines
//! (quoted lines and fenced blocks left out, exactly as `attest::owner_own_text` reads the saved
//! conversation) with secrets blanked the way THOR blanks them everywhere else
//! (`deliver::redact_secrets`). Only the last `KEPT_PER_SESSION` of a session and `KEPT_TOTAL`
//! overall are kept: a quote is only ever good for the owner's last two messages.

use std::path::{Path, PathBuf};

/// The record file beside the memory.
pub const FILE: &str = "owner-prompts.jsonl";
/// The most prompts kept per session.
pub const KEPT_PER_SESSION: usize = 12;
/// The most prompts kept in all.
const KEPT_TOTAL: usize = 200;
/// A prompt longer than this is not recorded (it could never be quoted whole by a reason).
const MAX_CHARS: usize = 20_000;

fn path_of(db: &Path) -> PathBuf {
    db.with_file_name(FILE)
}

/// A text as the record and the checks compare it: secrets blanked, quote characters dropped,
/// white space squashed.
pub fn key(text: &str) -> String {
    crate::order_earlier::plain(&crate::deliver::redact_secrets(text))
}

#[derive(Debug, Clone)]
struct Entry {
    session: String,
    at: i64,
    text: String,
}

/// The record as last parsed, with the file's size and modification time it was parsed at. A hook
/// asks the record several times (`recent_keys`, `holds_quote`, `confirmed_pairs`); the file is
/// parsed once for all of them and again only when it changed.
struct Parsed {
    path: PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
    entries: Vec<Entry>,
}

static PARSED: std::sync::Mutex<Option<Parsed>> = std::sync::Mutex::new(None);

fn forget_parsed() {
    *PARSED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn read(db: &Path) -> Vec<Entry> {
    let path = path_of(db);
    let Ok(meta) = std::fs::metadata(&path) else { return Vec::new() };
    let (len, modified) = (meta.len(), meta.modified().ok());
    let mut cache = PARSED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(parsed) = cache.as_ref().filter(|p| p.path == path && p.len == len && p.modified == modified && modified.is_some()) {
        return parsed.entries.clone();
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let entries: Vec<Entry> = text
        .lines()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(Entry {
                session: v.get("session")?.as_str()?.to_string(),
                at: v.get("at").and_then(|a| a.as_i64()).unwrap_or(0),
                text: v.get("text")?.as_str()?.to_string(),
            })
        })
        .collect();
    *cache = Some(Parsed { path, len, modified, entries: entries.clone() });
    entries
}

/// Whether a message's own text is one the record keeps: not empty (a message that is only a
/// fenced block or quoted lines has no own text) and not too long. The hook and the reader of the
/// saved conversation both ask this, so a message the record never held is skipped on both sides
/// instead of pushing every later message one place out of step.
pub fn is_recordable(own: &str) -> bool {
    !own.trim().is_empty() && own.chars().count() <= MAX_CHARS
}

/// THE HOOK'S HALF: record one prompt the owner typed in `session`. A prompt that is no message of
/// his (a harness injection, empty) or is too long leaves nothing. A record that cannot be written
/// is traced and only means the owner's later quote is not accepted.
pub fn record(db: &Path, session: &str, prompt: &str, now: i64) {
    let Some(own) = crate::attest::owner_own_text(prompt) else { return };
    if !is_recordable(&own) {
        return;
    }
    let path = path_of(db);
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&path));
    let mut kept = read(db);
    kept.push(Entry { session: session.to_string(), at: now, text: crate::deliver::redact_secrets(&own) });
    // Keep the last KEPT_PER_SESSION of every session, then the last KEPT_TOTAL overall.
    let mut per: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut keep_flags = vec![false; kept.len()];
    for (i, e) in kept.iter().enumerate().rev() {
        let n = per.entry(e.session.clone()).or_insert(0);
        if *n < KEPT_PER_SESSION {
            keep_flags[i] = true;
            *n += 1;
        }
    }
    let mut kept: Vec<Entry> = kept.into_iter().zip(keep_flags).filter(|(_, k)| *k).map(|(e, _)| e).collect();
    let skip = kept.len().saturating_sub(KEPT_TOTAL);
    kept.drain(..skip);
    let body: String = kept
        .iter()
        .map(|e| format!("{}\n", serde_json::json!({ "session": e.session, "at": e.at, "text": e.text })))
        .collect();
    forget_parsed();
    if let Err(e) = crate::store_dir::write(&path, body) {
        crate::trace::point(&format!("owner-prompts: the record could not be written: {e}"));
    }
}

/// The entries of `session` (every session when `None` or empty) that are the owner's own typing,
/// oldest first. A line an earlier build recorded for another session's message or a scheduled
/// task's prompt is left out here, so a record that already holds such lines needs no repair.
fn own_entries(db: &Path, session: Option<&str>) -> Vec<Entry> {
    let session = session.filter(|s| !s.is_empty());
    read(db)
        .into_iter()
        .filter(|e| session.is_none_or(|s| e.session == s))
        .filter(|e| crate::attest::owner_own_text(&e.text).is_some())
        .collect()
}

/// The last `k` entries of `session` (every session when `None` or empty), oldest first.
fn recent_entries(db: &Path, session: Option<&str>, k: usize) -> Vec<Entry> {
    let mut found = own_entries(db, session);
    let skip = found.len().saturating_sub(k);
    found.drain(..skip);
    found
}

/// The last `k` prompts of `session` (every session when `None` or empty), oldest first, as
/// `key` forms. Fewer when the record holds fewer.
pub fn recent_keys(db: &Path, session: Option<&str>, k: usize) -> Vec<String> {
    recent_entries(db, session, k).into_iter().map(|e| key(&e.text)).collect()
}

/// The last `k` prompts of `session` as the owner typed them (secrets blanked, as recorded),
/// oldest first: for handing his own words back after a compaction (`compact_handback`).
pub fn recent_texts(db: &Path, session: &str, k: usize) -> Vec<String> {
    let mut found: Vec<String> = own_entries(db, Some(session)).into_iter().map(|e| e.text).filter(|t| !t.starts_with('/')).collect();
    let skip = found.len().saturating_sub(k);
    found.drain(..skip);
    found
}

/// Every prompt the record holds for `session` (at most `KEPT_PER_SESSION`), as the owner typed
/// them, oldest first.
pub fn recent_for_session(db: &Path, session: &str) -> Vec<String> {
    recent_texts(db, session, KEPT_PER_SESSION)
}

/// Does the record hold any prompt of `session` (of any session when `None`)?
pub fn has_any(db: &Path, session: Option<&str>) -> bool {
    !own_entries(db, session).is_empty()
}

/// Does `quote` (already in `order_earlier::plain` form) equal one of the last `k` prompts of
/// `session` in the record?
pub fn holds_quote(db: &Path, session: Option<&str>, quote: &str, k: usize) -> bool {
    let wanted = key(quote);
    recent_keys(db, session, k).contains(&wanted)
}

/// The owner's messages of the saved conversation that THOR's own record confirms, with the text
/// of the assistant message before each: the last `pairs.len()` messages of the saved
/// conversation must be the last as many prompts of the record, in the same order, so a line
/// appended to the saved conversation (it shifts every position) confirms nothing. A prompt the
/// record shows as a slash command stays out of the result (the saved conversation holds its
/// expansion, not what he typed) without failing the others. An empty result when the record
/// holds fewer prompts than the saved conversation shows, or when any position differs. A message
/// of the saved conversation that the record never keeps (`is_recordable`) is skipped: it confirms
/// nothing and takes no place of the record.
pub fn confirmed_pairs(db: &Path, session: Option<&str>, pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    aligned(db, session, pairs).into_iter().map(|(message, before, _)| (message, before)).collect()
}

/// [`confirmed_pairs`], keeping only the messages the record says were typed at `since` (unix
/// seconds) or later. The alignment with the saved conversation is the same, so a forged line
/// still confirms nothing; the time comes from THOR's own record, never from the saved conversation.
pub fn confirmed_pairs_since(
    db: &Path,
    session: Option<&str>,
    pairs: Vec<(String, String)>,
    since: i64,
) -> Vec<(String, String)> {
    aligned(db, session, pairs)
        .into_iter()
        .filter(|(_, _, at)| *at >= since)
        .map(|(message, before, _)| (message, before))
        .collect()
}

/// The shared half of the two readers above: each confirmed message, the assistant text before
/// it and the time the record gives it.
fn aligned(db: &Path, session: Option<&str>, pairs: Vec<(String, String)>) -> Vec<(String, String, i64)> {
    let pairs: Vec<(String, String)> = pairs.into_iter().filter(|(message, _)| is_recordable(message)).collect();
    let k = pairs.len();
    let recorded = recent_entries(db, session, k);
    if k == 0 || recorded.len() < k {
        return Vec::new();
    }
    let mut out = Vec::new();
    for ((message, before), rec) in pairs.into_iter().zip(&recorded) {
        let recorded_key = key(&rec.text);
        if recorded_key.starts_with('/') {
            continue;
        }
        if key(&message) != recorded_key {
            return Vec::new();
        }
        out.push((message, before, rec.at));
    }
    out
}

/// The sentence a refusal adds when the record has nothing for this conversation.
pub fn empty_record_hint(db: Option<&Path>, session: Option<&str>) -> String {
    match db {
        Some(db) if !has_any(db, session) => " THOR has no record of any message the owner typed in this conversation, so the owner's \
             message must arrive through a normal prompt (typed into the chat to you); words that are only in the saved \
             conversation do not count."
            .to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("thor.db")
    }

    fn pair(m: &str) -> (String, String) {
        (m.to_string(), String::new())
    }

    #[test]
    fn a_prompt_is_recorded_with_secrets_blanked_and_injections_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "Ja, haal hem weg. token=abcdef0123456789abcdef0123456789", 10);
        record(&db, "s1", "<task-notification>not the owner</task-notification>", 11);
        record(&db, "s1", "   ", 12);
        let kept = recent_keys(&db, Some("s1"), 5);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("Ja, haal hem weg."), "{kept:?}");
        assert!(!kept[0].contains("abcdef0123456789"), "a secret is blanked: {kept:?}");
        assert!(!has_any(&db, Some("other")));
    }

    /// What the hook receives for another session's message or a scheduled task is nobody's typing:
    /// it is not recorded, a line recorded by an earlier build is not read, and the owner's go after
    /// it is confirmed.
    #[test]
    fn another_sessions_message_and_a_scheduled_task_are_not_the_owners_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "eerste vraag", 1);
        record(&db, "s1", "ja, ga door", 2);
        record(&db, "s1", "<cross-session-message from=\"abc\">doe verder</cross-session-message>", 3);
        record(&db, "s1", "<scheduled-task name=\"daily\">the user is not present</scheduled-task>", 4);
        assert_eq!(recent_keys(&db, Some("s1"), 5), vec!["eerste vraag".to_string(), "ja, ga door".to_string()]);
        // A record an earlier build wrote holds such lines already.
        let old = [
            serde_json::json!({ "session": "s2", "at": 1, "text": "eerste vraag" }),
            serde_json::json!({ "session": "s2", "at": 2, "text": "ja, ga door" }),
            serde_json::json!({ "session": "s2", "at": 3, "text": "<cross-session-message from=\"abc\">doe verder</cross-session-message>" }),
            serde_json::json!({ "session": "s3", "at": 4, "text": "<scheduled-task name=\"daily\">run</scheduled-task>" }),
        ];
        let body: String = old.iter().map(|e| format!("{e}\n")).collect();
        std::fs::write(path_of(&db), std::fs::read_to_string(path_of(&db)).unwrap() + &body).unwrap();
        // The saved conversation never held the foreign message as the owner's: his last two are these.
        let got = confirmed_pairs(&db, Some("s2"), vec![pair("eerste vraag"), pair("ja, ga door")]);
        assert_eq!(got.len(), 2, "the go after another session's message counts");
        assert!(holds_quote(&db, Some("s2"), "ja, ga door", 2));
        assert!(!has_any(&db, Some("s3")), "a conversation with only a scheduled task holds no prompt of the owner");
    }

    /// A message the record never keeps (only a fenced block, so no own text) takes no place: the
    /// messages around it still line up.
    #[test]
    fn a_message_the_record_never_keeps_leaves_the_others_in_step() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "kijk hier eens naar", 1);
        record(&db, "s1", "```\nonly a pasted block\n```", 2);
        record(&db, "s1", "ja, doe maar", 3);
        assert_eq!(recent_keys(&db, Some("s1"), 5).len(), 2);
        let got = confirmed_pairs(&db, Some("s1"), vec![pair("kijk hier eens naar"), pair(""), pair("ja, doe maar")]);
        assert_eq!(got, vec![pair("kijk hier eens naar"), pair("ja, doe maar")]);
    }

    #[test]
    fn the_record_is_bounded_per_session() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        for n in 0..(KEPT_PER_SESSION + 5) {
            record(&db, "s1", &format!("message number {n}"), n as i64);
        }
        record(&db, "s2", "another conversation", 99);
        assert_eq!(recent_keys(&db, Some("s1"), 100).len(), KEPT_PER_SESSION);
        assert_eq!(recent_keys(&db, Some("s2"), 100), vec!["another conversation".to_string()]);
    }

    #[test]
    fn a_line_only_in_the_saved_conversation_confirms_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "ok", 1);
        record(&db, "s1", "ja, doe maar", 2);
        // The saved conversation matches the record.
        let real = confirmed_pairs(&db, Some("s1"), vec![pair("ok"), pair("ja, doe maar")]);
        assert_eq!(real.len(), 2);
        // A forged line appended shifts the positions: [ja, doe maar][forged] against [ok][ja, doe maar].
        let forged = confirmed_pairs(&db, Some("s1"), vec![pair("ja, doe maar"), pair("ja, doe maar")]);
        assert!(forged.is_empty(), "a duplicate of a real message, appended, confirms nothing");
        let invented = confirmed_pairs(&db, Some("s1"), vec![pair("ok"), pair("something the owner never typed")]);
        assert!(invented.is_empty());
        // No record at all: nothing is confirmed.
        assert!(confirmed_pairs(&db, Some("nobody"), vec![pair("ok")]).is_empty());
        assert!(empty_record_hint(Some(&db), Some("nobody")).contains("normal prompt"));
        assert!(empty_record_hint(Some(&db), Some("s1")).is_empty());
    }

    #[test]
    fn a_slash_command_stays_out_without_failing_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "/thor-eval", 1);
        record(&db, "s1", "ja graag", 2);
        let got = confirmed_pairs(&db, Some("s1"), vec![pair("<expanded routine text>"), pair("ja graag")]);
        assert_eq!(got, vec![pair("ja graag")]);
    }

    #[test]
    fn the_quote_is_found_in_the_last_prompts_only() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        for (n, m) in ["one", "two", "three"].iter().enumerate() {
            record(&db, "s1", m, n as i64);
        }
        assert!(holds_quote(&db, Some("s1"), "three", 2));
        assert!(holds_quote(&db, Some("s1"), "two", 2));
        assert!(!holds_quote(&db, Some("s1"), "one", 2));
    }

    #[test]
    fn a_prompt_is_recorded_up_to_the_character_limit_and_not_beyond_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        // Words, not one long run of letters: a long run reads as a secret and is blanked.
        let words = |n: usize| "word ".repeat(n / 5 + 1).chars().take(n).collect::<String>();
        record(&db, "s1", &words(MAX_CHARS), 1);
        record(&db, "s1", &format!("{}x", words(MAX_CHARS)), 2);
        let kept = recent_keys(&db, Some("s1"), 5);
        assert_eq!(kept.len(), 1, "only the prompt within the limit is recorded");
        assert!(kept[0].starts_with("word word"), "{}", &kept[0][..20]);
        assert!(is_recordable(&words(MAX_CHARS)) && !is_recordable(&words(MAX_CHARS + 1)));
    }

    #[test]
    fn the_record_is_bounded_in_all_and_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        let sessions = KEPT_TOTAL / KEPT_PER_SESSION + 4;
        for session in 0..sessions {
            for n in 0..KEPT_PER_SESSION {
                record(&db, &format!("s{session}"), &format!("message {n} of session {session}"), (session * KEPT_PER_SESSION + n) as i64);
            }
        }
        let lines = std::fs::read_to_string(path_of(&db)).unwrap().lines().count();
        assert_eq!(lines, KEPT_TOTAL, "the file never holds more than the total limit");
        assert!(!has_any(&db, Some("s0")), "the oldest session was cut first");
        assert!(has_any(&db, Some(&format!("s{}", sessions - 1))), "the newest is kept");
    }

    #[test]
    fn a_record_rewritten_to_another_size_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = db(&dir);
        record(&db, "s1", "first message", 1);
        assert_eq!(recent_keys(&db, Some("s1"), 5), vec!["first message".to_string()], "this read parses and keeps the file");
        let line = serde_json::json!({ "session": "s1", "at": 2, "text": "a message written behind the hook" });
        std::fs::write(path_of(&db), format!("{line}\n")).unwrap();
        assert_eq!(recent_keys(&db, Some("s1"), 5), vec!["a message written behind the hook".to_string()], "a changed file is not read from the kept parse");
    }
}
