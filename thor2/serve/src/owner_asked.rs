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
/// Added to a refusal that could not be written down: his words given in a call of their own
/// then find nothing to let through.
pub const NOT_KEPT_NOTE: &str = "THOR could not write this refusal down, so his words in a call of their own cannot let it through. Repeat the call with his message quoted in the call itself, or tell the owner.";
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
/// owner's words given right after it (`grant`) can let it through. `false` when it could not
/// be kept: the refusal stands, but the owner's words will find nothing to let through.
pub fn remember_refused(db: &std::path::Path, session: &str, call: &str, now: i64) -> bool {
    update_grants(db, now, |all| {
        let calls = all.entry(session.to_string()).or_default();
        calls.retain(|c| c.call != call);
        calls.push(Refused { call: call.to_string(), at: now, words: None });
        let extra = calls.len().saturating_sub(KEPT_PER_SESSION);
        calls.drain(..extra);
    })
    .is_some()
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

/// The `rule` of the marker `passes` adds when a record cannot be read.
pub const UNREADABLE: &str = "(unreadable)";

/// Every such call recorded after log position `after_seq`, up to and including `until_seq`,
/// oldest first. What cannot be read is not dropped silently: one last marker pass (rule
/// `UNREADABLE`, `target` saying what) tells the owner's list that it may be incomplete.
pub fn passes(store: &EventStore, after_seq: i64, until_seq: i64) -> Vec<Pass> {
    let marker = |what: String| Pass {
        rule: UNREADABLE.to_string(),
        session: String::new(),
        at: crate::time::now_iso8601(),
        target: what,
        words: String::new(),
        seq: until_seq,
    };
    let Ok(events) = store.events_of_kinds_by_actor(&[EventKind::GateStoodAside], ACTOR) else {
        return vec![marker("the log could not be read".to_string())];
    };
    let mut found = Vec::new();
    let mut unreadable = 0;
    for e in events.into_iter().filter(|e| e.seq > after_seq && e.seq <= until_seq) {
        let Ok(body) = serde_json::from_str::<Value>(&e.body) else {
            unreadable += 1;
            continue;
        };
        let text = |key: &str| body.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        found.push(Pass { rule: e.entity_id.clone(), session: e.session_id.clone(), at: text("at"), target: text("target"), words: text("words"), seq: e.seq });
    }
    if unreadable > 0 {
        found.push(marker(format!("{unreadable} record(s) could not be read")));
    }
    found
}

/// The line the owner's list shows for one of them.
pub fn line(pass: &Pass) -> String {
    if pass.rule == UNREADABLE {
        return format!("the record of calls let through on the owner's words may be incomplete: {}", pass.target);
    }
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

    /// A grant that could not be written is no grant: `grant` and `remember_refused` say `false`,
    /// so nobody is told to repeat a call that will be refused again. A folder where the file
    /// should be makes every read and write of it fail, on every system.
    #[test]
    fn a_grant_that_could_not_be_kept_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(remember_refused(&db, "s1", "digest", 1_000));
        let file = grants_path(&db);
        let kept = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!remember_refused(&db, "s1", "digest-2", 1_001), "the refusal could not be kept");
        assert!(!grant(&db, "s1", "the owner's words", 1_001), "the words could not be kept");
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, kept).unwrap();
        assert!(grant(&db, "s1", "the owner's words", 1_001), "readable again: kept");
    }

    #[test]
    fn a_rule_that_needs_the_owners_go_word_never_yields() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
        let rule = |id: &str, command: &str, text: &str, tags: Vec<String>| model::item::Item {
            id: id.to_string(),
            kind: model::item::Kind::Rule,
            text: text.to_string(),
            bindings: vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: command.to_string() }],
            severity: Some(model::item::Severity::Costly),
            project: None,
            tags,
            expires: None,
            key: None,
            falsifier: Some("the owner stops asking for a go-word".to_string()),
            check: Some(model::item::Check::Requires { when: command.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }),
        };
        let plain = rule("plain-rule", "migrate-db", "A migrate-db call carries go-owner, so the migration is deliberate.", Vec::new());
        let needs_go = rule("needs-the-go", "deploy-prod", "Never touch the prod stack with deploy-prod without go-owner from him.", vec![model::store::OWNER_APPROVAL_TAG.to_string()]);
        model::store::declare(&mut store, "s", "l", "a", &plain).unwrap();
        model::store::declare(&mut store, "s", "l", "a", &needs_go).unwrap();
        let ids = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(can_yield(&store, &ids(&["plain-rule"])));
        assert!(!can_yield(&store, &ids(&["needs-the-go"])), "his go-word answers it, nothing else");
        assert!(!can_yield(&store, &ids(&["plain-rule", "needs-the-go"])), "one rule that never yields keeps the whole refusal");
        assert!(!can_yield(&store, &ids(&["no-such-rule"])), "a rule that cannot be read does not yield");
        assert!(!can_yield(&store, &[]), "a refusal that names no rule has nothing to yield");
    }

    #[test]
    fn only_the_last_eight_refused_calls_of_a_session_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        for n in 0..10 {
            assert!(remember_refused(&db, "s1", &format!("call-{n}"), 1_000 + n));
        }
        let kept: Grants = serde_json::from_str(&std::fs::read_to_string(grants_path(&db)).unwrap()).unwrap();
        let calls: Vec<&str> = kept["s1"].iter().map(|c| c.call.as_str()).collect();
        assert_eq!(calls, ["call-2", "call-3", "call-4", "call-5", "call-6", "call-7", "call-8", "call-9"], "the two oldest are gone");
    }

    #[test]
    fn a_record_keeps_at_most_three_hundred_characters_of_a_call_and_of_his_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
        let long = "word ".repeat(200);
        record(&mut store, "s1", "r1", &long, &long, None);
        let all = passes(&store, 0, store.get_next_seq().unwrap());
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].target.chars().count(), KEPT_CHARS + 3, "{}", all[0].target);
        assert!(all[0].target.ends_with("..."));
        assert_eq!(all[0].words.chars().count(), KEPT_CHARS + 3);
    }

    #[test]
    fn the_list_is_cut_to_the_log_positions_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
        record(&mut store, "s1", "r1", "first call", "first words", None);
        record(&mut store, "s1", "r2", "second call", "second words", None);
        record(&mut store, "s1", "r3", "third call", "third words", None);
        let all = passes(&store, 0, i64::MAX);
        let seqs: Vec<i64> = all.iter().map(|p| p.seq).collect();
        assert_eq!(all.iter().map(|p| p.rule.as_str()).collect::<Vec<_>>(), ["r1", "r2", "r3"], "oldest first");
        let rules = |after, until| passes(&store, after, until).into_iter().map(|p| p.rule).collect::<Vec<_>>();
        assert_eq!(rules(seqs[0], seqs[1]), ["r2"], "after the first position, up to and including the second");
        assert_eq!(rules(seqs[0], i64::MAX), ["r2", "r3"], "what came after the first");
        assert_eq!(rules(0, seqs[1]), ["r1", "r2"], "what came up to the second");
        assert!(rules(seqs[2], i64::MAX).is_empty(), "nothing after the last");
    }

    #[test]
    fn a_record_that_cannot_be_read_shows_as_a_marker_not_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
        record(&mut store, "s1", "r1", "a call", "his words", None);
        crate::deliver::record_owner_asked(&mut store, "s1", ACTOR, "r2", "this is not json");
        let all = passes(&store, 0, i64::MAX);
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[0].rule, "r1");
        assert_eq!(all[1].rule, UNREADABLE);
        let shown = line(&all[1]);
        assert!(shown.contains("may be incomplete") && shown.contains("1 record(s) could not be read"), "{shown}");
    }

    #[test]
    fn the_assistant_is_told_which_of_the_three_answers_it_got() {
        assert!(grant_note(true, true).contains("Repeat the refused call now"));
        assert!(grant_note(true, false).contains("no refused call of this session is waiting"));
        assert!(grant_note(false, true).contains("not a whole message among the last two"));
        assert_eq!(grant_note(false, false), grant_note(false, true), "a quote that is not his is the same answer either way");
        // The note names the window in words; this is the number it stands for.
        assert!(grant_note(true, false).contains("half an hour"));
        assert_eq!(GRANT_WINDOW_SECS, 30 * 60);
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
