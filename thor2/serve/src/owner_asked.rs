//! A RULE YIELDS WHEN THE OWNER HIMSELF ASKED FOR THE STEP.
//!
//! WHY. A rule is too hard when it stops what the owner asked for himself, and that holds
//! for every rule: his own rule "never start a visible window" must not refuse a login page
//! he asked his assistant to open in the browser.
//!
//! THOR cannot tell what a sentence asks for (no word list, no model), so the judgement is the
//! assistant's and the proof is the owner's own words:
//! - a refusal that can yield ends with one sentence saying how (`HINT`);
//! - the assistant gives the owner's WHOLE message behind the words `owner asked:`, between
//!   double quotes, in one of two ways. A call that has text of its own (a shell command, a
//!   helper's brief) is run again with the quote in it (a shell command: as a comment at the
//!   end of its line). Any other call (a file edit has no place for a quote that would not
//!   end up in the file) is repeated UNCHANGED after a shell command that is nothing but the
//!   comment line `# owner asked: "..."`: that line runs nothing, and it lets the call this
//!   session had refused last go through once (`grant`, `take_grant`);
//! - the hook compares the quote with what the owner typed in his last two messages, read
//!   from the session's main conversation and confirmed by THOR's own record of his prompts
//!   (`prompt_record`), the same check a take-down on his words passes. A quote that is not a
//!   whole message of his changes nothing: the call is refused;
//! - a call let through is written into the log (`record`), and every one is listed for the
//!   owner in the next evaluation and in doctor (`passes`). The list is the protection: THOR
//!   proves the words are his and recent, never that they ask for this very step.
//!
//! WHAT NEVER YIELDS: the wall around THOR's own files and the forged-hook guard (they are no
//! rules of the memory and are decided before any rule is read), and a rule that needs the
//! owner's go-word (`owner-approval`): that one is answered by its word.

use serde_json::Value;
use thor_core::event_store::{EventKind, EventStore};

/// The words a call carries in front of the owner's quoted message.
pub const MARKER: &str = "owner asked:";

/// Who writes the record of a call that was let through.
pub const ACTOR: &str = "owner-asked";

/// The sentence a refusal ends with when it can yield this way.
pub const HINT: &str = "If this call cannot meet the rule without dropping what the owner asked for, and he himself asked \
for exactly this step in one of his last two messages, it goes through on his own words:  owner asked: \"<his whole message>\" . \
A shell command or a helper's brief: run the same call again with those words in it (a shell command: as a comment at the end \
of its line). Any other call, such as a file edit: first make one separate Bash or PowerShell call whose whole command is the \
line  # owner asked: \"<his whole message>\"  (it runs nothing), then repeat the refused call unchanged. THOR checks the quote \
against what he typed and lists for him every call let through this way. Never use it for a step he did not ask for.";

/// `reason` with the hint as its last paragraph (once).
pub fn with_hint(reason: String) -> String {
    match reason.contains(HINT) {
        true => reason,
        false => format!("{reason}\n\n{HINT}"),
    }
}

/// Every quoted stretch that follows the marker, on the marker's own line, anywhere in the
/// text of a call's input (`order_earlier::quote_candidates`: a message that holds quote
/// characters itself is found whole).
pub fn quotes_in(input: Option<&Value>) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => {
                let lower = text.to_ascii_lowercase();
                for (at, _) in lower.match_indices(MARKER) {
                    let rest = &text[at + MARKER.len()..];
                    let line = rest.lines().next().unwrap_or("");
                    for quote in crate::order_earlier::quote_candidates(line) {
                        if !out.contains(&quote) {
                            out.push(quote);
                        }
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|v| walk(v, out)),
            Value::Object(fields) => fields.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some(input) = input {
        walk(input, &mut out);
    }
    out
}

/// The owner's message that one of `quotes` repeats WHOLE (white space squashed, quote
/// characters ignored, case kept), or `None`. A piece of a message is no message.
pub fn confirmed<'a>(quotes: &[String], owner_messages: &'a [String]) -> Option<&'a str> {
    owner_messages.iter().map(String::as_str).find(|message| {
        let plain = crate::order_earlier::plain(message);
        !plain.is_empty() && quotes.contains(&plain)
    })
}

/// Whether a refusal that names `rule_ids` can yield at all: it names at least one rule, and
/// none of them is a rule that needs the owner's go-word (or cannot be read).
pub fn can_yield(store: &EventStore, rule_ids: &[String]) -> bool {
    !rule_ids.is_empty()
        && rule_ids.iter().all(|id| model::store::show(store, id).is_ok_and(|item| !model::store::is_owner_approval(&item)))
}

// ------------------------------------------------------------ the grant (a call with no room for the quote)

/// The file beside the store that keeps, per session, the calls a rule refused that can yield,
/// and whether the owner's words were given for one: `<memory file>.owner-asked.json`. Named
/// after the memory file, so it is one of the memory's own files (the wall around THOR's
/// files covers it, and a removal of the memory takes it along).
const GRANTS_SUFFIX: &str = ".owner-asked.json";
/// How long a refused call can still be let through, in seconds.
pub const GRANT_WINDOW_SECS: i64 = 30 * 60;
// `grant_note` tells the assistant this window is half an hour.
const _: () = assert!(GRANT_WINDOW_SECS == 30 * 60);
/// How many refused calls are kept per session.
const KEPT_PER_SESSION: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Refused {
    /// `call_digest` of the refused call.
    call: String,
    at: i64,
    /// The owner's message it was granted on; `None` until `grant`.
    #[serde(default)]
    words: Option<String>,
}

type Grants = std::collections::BTreeMap<String, Vec<Refused>>;

fn grants_path(db: &std::path::Path) -> std::path::PathBuf {
    thor_core::sidecar::named_after(db, GRANTS_SUFFIX)
}

/// Read, change and write the grants under their lock; sessions and calls past the window go.
/// `None` when the file cannot be read or written, or the lock was not taken: nothing was
/// persisted then, and no caller may act as if it was.
fn update_grants<R>(db: &std::path::Path, now: i64, change: impl FnOnce(&mut Grants) -> R) -> Option<R> {
    crate::store_dir::update_json(&grants_path(db), |all: &mut Grants| {
        for calls in all.values_mut() {
            calls.retain(|c| (0..=GRANT_WINDOW_SECS).contains(&(now - c.at)));
        }
        all.retain(|_, calls| !calls.is_empty());
        change(all)
    })
    .ok()
}

/// What one call is, for finding it again when it is repeated unchanged: its tool and input.
pub fn call_digest(tool_name: &str, input: Option<&Value>) -> String {
    model::store::args_digest(&serde_json::json!([tool_name, input]))
}

/// A rule refused `call` in `session` and the refusal can yield: remembered, so that the
/// owner's words given right after it (`grant`) can let it through.
pub fn remember_refused(db: &std::path::Path, session: &str, call: &str, now: i64) {
    update_grants(db, now, |all| {
        let calls = all.entry(session.to_string()).or_default();
        calls.retain(|c| c.call != call);
        calls.push(Refused { call: call.to_string(), at: now, words: None });
        let extra = calls.len().saturating_sub(KEPT_PER_SESSION);
        calls.drain(..extra);
    });
}

/// Whether a call is nothing but the owner's words: it has a command, every line of it that
/// is not empty is a comment (`#`), and one of them carries the marker. It runs nothing.
pub fn is_grant_call(input: Option<&Value>) -> bool {
    let Some(command) = input.and_then(|i| i.get("command")).and_then(|c| c.as_str()) else { return false };
    let mut lines = command.lines().map(str::trim).filter(|l| !l.is_empty()).peekable();
    lines.peek().is_some() && lines.all(|l| l.starts_with('#')) && command.to_ascii_lowercase().contains(MARKER)
}

/// The owner's `words` were confirmed for `session`: the call a rule refused LAST there (one
/// call, never more) may go through once. `false` when nothing is waiting.
pub fn grant(db: &std::path::Path, session: &str, words: &str, now: i64) -> bool {
    update_grants(db, now, |all| match all.get_mut(session).and_then(|calls| calls.last_mut()) {
        Some(last) => {
            last.words = Some(words.to_string());
            true
        }
        None => false,
    })
    .unwrap_or(false)
}

/// The owner's words `call` was granted on, when it was: the grant is used up by this.
pub fn take_grant(db: &std::path::Path, session: &str, call: &str, now: i64) -> Option<String> {
    update_grants(db, now, |all| {
        let calls = all.get_mut(session)?;
        let at = calls.iter().position(|c| c.call == call && c.words.is_some())?;
        calls.remove(at).words
    })
    .flatten()
}

/// What the assistant is told after a call that was nothing but the owner's words.
pub fn grant_note(confirmed: bool, waiting: bool) -> &'static str {
    match (confirmed, waiting) {
        (true, true) => "[THOR] Those are the owner's own words. Repeat the refused call now, unchanged: it goes through once, and it is listed for him.",
        (true, false) => "[THOR] Those are the owner's own words, but no refused call of this session is waiting for them (it was refused more than half an hour ago, or by something that never yields). Nothing changed.",
        (false, _) => "[THOR] That quote is not a whole message among the last two the owner typed, so nothing changed. Quote one of them whole, exactly as he typed it, or leave the step.",
    }
}

/// How much of a call and of the owner's words a record keeps.
const KEPT_CHARS: usize = 300;

fn kept(text: &str) -> String {
    let one_line = crate::deliver::redact_secrets(text).split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.chars().count() > KEPT_CHARS {
        true => format!("{}...", one_line.chars().take(KEPT_CHARS).collect::<String>()),
        false => one_line,
    }
}

/// Write down that `rule` let a call through on the owner's words: the call (`target`, as the
/// refusal would have been filed), his words, and the call's id. Secrets are blanked and both
/// texts are cut. Fail-silent, like every record the hook writes.
pub fn record(store: &mut EventStore, session: &str, rule: &str, target: &str, words: &str, tool_use_id: Option<&str>) {
    let mut body = serde_json::json!({ "at": crate::time::now_iso8601(), "target": kept(target), "words": kept(words) });
    if let Some(id) = tool_use_id.filter(|id| !id.trim().is_empty()) {
        body["tool_use_id"] = Value::String(id.to_string());
    }
    crate::deliver::record_owner_asked(store, session, ACTOR, rule, &body.to_string());
}

/// One call a rule let through on the owner's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub rule: String,
    pub session: String,
    pub at: String,
    pub target: String,
    pub words: String,
    pub seq: i64,
}

/// Every such call recorded after log position `after_seq`, up to and including `until_seq`,
/// oldest first. FAILS OPEN to none.
pub fn passes(store: &EventStore, after_seq: i64, until_seq: i64) -> Vec<Pass> {
    let Ok(events) = store.events_of_kinds_by_actor(&[EventKind::GateStoodAside], ACTOR) else { return Vec::new() };
    events
        .into_iter()
        .filter(|e| e.seq > after_seq && e.seq <= until_seq)
        .filter_map(|e| {
            let body: Value = serde_json::from_str(&e.body).ok()?;
            let text = |key: &str| body.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            Some(Pass { rule: e.entity_id.clone(), session: e.session_id.clone(), at: text("at"), target: text("target"), words: text("words"), seq: e.seq })
        })
        .collect()
}

/// The line the owner's list shows for one of them.
pub fn line(pass: &Pass) -> String {
    format!(
        "'{}' let this through on {} (session {}): '{}' - on the owner's words \"{}\"",
        pass.rule,
        pass.at.chars().take(10).collect::<String>(),
        pass.session.chars().take(8).collect::<String>(),
        pass.target,
        pass.words
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_quote_is_read_behind_the_marker_wherever_the_call_holds_it() {
        let shell = json!({ "command": "Start-Process 'http://example.test/login' -WindowStyle Normal # owner asked: \"open the login page in the browser\"" });
        assert_eq!(quotes_in(Some(&shell)), vec!["open the login page in the browser".to_string()]);
        let agent = json!({ "prompt": "Do the work.\nOwner asked: \"start one helper, no report file\"\nThen stop.", "description": "x" });
        assert_eq!(quotes_in(Some(&agent)), vec!["start one helper, no report file".to_string()]);
        // A quote that is not behind the marker, or on another line than the marker, is none.
        let other = json!({ "command": "echo \"open the login page\" # owner asked:\n\"on the next line\"" });
        assert!(quotes_in(Some(&other)).is_empty(), "{:?}", quotes_in(Some(&other)));
        assert!(quotes_in(None).is_empty());
    }

    /// A grant that could not be written is no grant: `grant` says `false`, so nobody is told to
    /// repeat a call that will be refused again. Writing over a read-only file fails on Windows,
    /// which is the way to make a write fail here; elsewhere a rename replaces it.
    #[cfg(windows)]
    #[allow(clippy::permissions_set_readonly_false)] // the flag is the whole mode on Windows
    #[test]
    fn a_grant_that_could_not_be_kept_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        remember_refused(&db, "s1", "digest", 1_000);
        let file = grants_path(&db);
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).unwrap();
        assert!(!grant(&db, "s1", "the owner's words", 1_001), "the words could not be kept");
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(&file, permissions).unwrap();
        assert!(grant(&db, "s1", "the owner's words", 1_001), "writable again: kept");
    }

    #[test]
    fn only_a_whole_message_of_the_owner_confirms() {
        let typed = vec!["Open de loginpagina   nu in je gewone browser op de pc.".to_string(), "ja".to_string()];
        let quotes = |text: &str| quotes_in(Some(&json!({ "command": text })));
        let whole = quotes("x # owner asked: \"Open de loginpagina nu in je gewone browser op de pc.\"");
        assert_eq!(confirmed(&whole, &typed), Some(typed[0].as_str()), "white space is squashed");
        let piece = quotes("x # owner asked: \"Open de loginpagina\"");
        assert_eq!(confirmed(&piece, &typed), None, "a piece of his message is not his message");
        let invented = quotes("x # owner asked: \"start a visible window please\"");
        assert_eq!(confirmed(&invented, &typed), None);
        assert_eq!(confirmed(&whole, &[]), None, "nothing he typed, nothing confirmed");
    }

    #[test]
    fn a_pass_is_recorded_with_secrets_blanked_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
        let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
        record(&mut store, "0de7dc52-1b97-4b66-948f-61e4438043b2", "no-visible-window", &format!("gh auth login --with-token {token}"), "open  the\nbrowser", Some("toolu_1"));
        let tip = store.get_next_seq().unwrap();
        let all = passes(&store, 0, tip);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].rule.as_str(), all[0].words.as_str()), ("no-visible-window", "open the browser"));
        assert!(!all[0].target.contains(&token), "{}", all[0].target);
        assert!(line(&all[0]).contains("on the owner's words \"open the browser\""), "{}", line(&all[0]));
        assert!(passes(&store, tip, tip).is_empty(), "nothing after that position");
    }

    #[test]
    fn a_call_that_is_only_the_owners_words_grants_the_last_refused_call_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let edit = call_digest("Edit", Some(&json!({ "file_path": "NOTES.md", "old_string": "a", "new_string": "b" })));
        let other = call_digest("Edit", Some(&json!({ "file_path": "OTHER.md", "old_string": "a", "new_string": "b" })));
        assert_ne!(edit, other);
        assert!(!grant(&db, "s1", "do it", 1_000), "nothing was refused yet");
        remember_refused(&db, "s1", &other, 1_000);
        remember_refused(&db, "s1", &edit, 1_010);
        assert_eq!(take_grant(&db, "s1", &edit, 1_020), None, "refused, and no words given yet");
        assert!(grant(&db, "s1", "do it", 1_030));
        assert_eq!(take_grant(&db, "s2", &edit, 1_040), None, "another session's grant is not this one's");
        assert_eq!(take_grant(&db, "s1", &other, 1_040), None, "only the call refused last is granted");
        assert_eq!(take_grant(&db, "s1", &edit, 1_040).as_deref(), Some("do it"));
        assert_eq!(take_grant(&db, "s1", &edit, 1_050), None, "a grant is used once");
        // A grant that is not used within the window is gone.
        remember_refused(&db, "s1", &edit, 2_000);
        assert!(grant(&db, "s1", "do it", 2_010));
        assert_eq!(take_grant(&db, "s1", &edit, 2_000 + GRANT_WINDOW_SECS + 1), None);
        assert!(grants_path(&db).ends_with("thor.db.owner-asked.json"));
    }

    #[test]
    fn only_a_command_of_comment_lines_with_the_marker_is_the_owners_words_alone() {
        let command = |text: &str| json!({ "command": text });
        assert!(is_grant_call(Some(&command("# owner asked: \"put the old line back\""))));
        assert!(is_grant_call(Some(&command("\n  # Owner asked: \"put the old line back\"\n# second comment\n"))));
        assert!(!is_grant_call(Some(&command("rm x # owner asked: \"put the old line back\""))), "a command that does something");
        assert!(!is_grant_call(Some(&command("# only a comment"))), "no marker");
        assert!(!is_grant_call(Some(&command(""))));
        assert!(!is_grant_call(Some(&json!({ "prompt": "# owner asked: \"x\"" }))), "no command");
    }

    #[test]
    fn the_hint_is_added_once() {
        let once = with_hint("[THOR] rule r1 applies here.".to_string());
        assert!(once.ends_with(HINT));
        assert_eq!(with_hint(once.clone()), once);
    }
}
