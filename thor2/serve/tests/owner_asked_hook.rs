//! A RULE YIELDS WHEN THE OWNER HIMSELF ASKED FOR THE STEP (`serve::owner_asked`), end to end
//! through the real `serve hook` program.
//!
//! A rule of the memory must not stop a step the owner asked
//! for himself, and that holds for every rule. The assistant repeats the refused call with his
//! whole message behind `owner asked:`; the hook checks the quote against what he typed in his
//! last two messages (the saved conversation, confirmed by THOR's own record of his prompts)
//! and lets the call through, writing it down for his list. A quote that is not a whole message
//! of his, a rule that needs his go-word and the wall around THOR's own files do not yield.

mod common;
#[path = "common/rules.rs"]
mod rules;
#[path = "common/named.rs"]
mod named;
use named::named;
#[path = "common/hook.rs"]
mod hook;

use std::path::PathBuf;

use model::item::{Binding, Check, Item, Severity, TargetKind};
use thor_core::event_store::EventStore;

const SESSION: &str = "0b0b0b0b-1111-4222-8333-555555555555";
const ASKED: &str = "Open the report in a window, I want to see it.";

struct Fx {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
}

fn rule(id: &str, anchor: &str, check: Check, tags: &[&str]) -> Item {
    named(&Item {
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: anchor.to_string() }],
        severity: Some(Severity::Costly),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        falsifier: Some("the guard turns out to refuse nothing of this kind".to_string()),
        check: Some(check),
        ..rules::rule_item(id, &format!("probe rule {id}: the {anchor} call has its own condition, nothing else will do"))
    })
}

impl Fx {
    fn new() -> Fx {
        let fx = Fx { dir: tempfile::tempdir().unwrap(), home: tempfile::tempdir().unwrap() };
        let mut store = EventStore::new(&fx.db()).unwrap();
        let needs = |when: &str, answer: &str| Check::Requires { when: when.to_string(), required: vec![answer.to_string()], exempt: Vec::new() };
        for item in [
            rule("acme-open-stays-hidden", "acme-open", needs("acme-open", "--hidden"), &[]),
            rule("acme-wipe-ban", "acme-tool", Check::Forbidden { literals: vec!["--wipe".to_string()] }, &[]),
            rule("acme-publish-needs-the-owner", "acme-publish", needs("acme-publish", "go-owner"), &[model::store::OWNER_APPROVAL_TAG]),
        ] {
            model::store::declare(&mut store, "s", "l", "a", &item).unwrap_or_else(|e| panic!("{}: {e}", item.id));
        }
        fx
    }
    fn db(&self) -> PathBuf {
        self.dir.path().join("thor.db")
    }
    fn transcript(&self) -> PathBuf {
        let folder = self.home.path().join(".claude").join("projects").join("C--fx");
        std::fs::create_dir_all(&folder).unwrap();
        folder.join(format!("{SESSION}.jsonl"))
    }
    /// What the owner typed, oldest first: saved in the conversation AND in THOR's own record.
    fn owner_typed(&self, messages: &[&str]) {
        self.saved_only(messages);
        let _ = std::fs::remove_file(self.db().with_file_name(serve::prompt_record::FILE));
        for text in messages {
            serve::prompt_record::record(&self.db(), SESSION, text, 0);
        }
    }
    /// Lines in the saved conversation that THOR's own record of his prompts does not hold.
    fn saved_only(&self, messages: &[&str]) {
        let text: String = messages
            .iter()
            .map(|m| {
                let line = serde_json::json!({
                    "type": "user", "isSidechain": false, "origin": {"kind": "human"}, "userType": "external",
                    "message": {"role": "user", "content": m}, "timestamp": "2026-11-30T09:00:00.000Z",
                });
                format!("{line}\n")
            })
            .collect();
        std::fs::write(self.transcript(), text).unwrap();
    }
    fn hook(&self, tool: &str, input: serde_json::Value) -> String {
        let payload = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": SESSION,
            "transcript_path": self.transcript().to_string_lossy(),
            "cwd": self.dir.path().to_string_lossy(),
            "tool_name": tool,
            "tool_use_id": "toolu_asked_1",
            "tool_input": input,
        });
        hook::hook(&self.db()).home(self.home.path()).env_remove("CLAUDE_CONFIG_DIR").run(payload).stdout_ok()
    }
    fn bash(&self, command: &str) -> String {
        self.hook("Bash", serde_json::json!({ "command": command }))
    }
    fn passes(&self) -> Vec<serve::owner_asked::Pass> {
        let store = EventStore::open_existing(&self.db()).unwrap();
        serve::owner_asked::passes(&store, 0, i64::MAX)
    }
}

fn blocked(out: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(out.trim()).ok().and_then(|v| v.get("decision").cloned()) == Some(serde_json::json!("block"))
}

fn quoting(command: &str, words: &str) -> String {
    format!("{command} # owner asked: \"{words}\"")
}

#[test]
fn a_refusal_says_how_it_yields_and_the_owners_own_message_lets_the_call_through() {
    let fx = Fx::new();
    fx.owner_typed(&["first look at the numbers", ASKED]);
    let refused = fx.bash("acme-open report.html");
    assert!(blocked(&refused), "{refused}");
    assert!(refused.contains("acme-open-stays-hidden") && refused.contains("owner asked:"), "the refusal says how it yields: {refused}");
    assert!(fx.passes().is_empty());

    let out = fx.bash(&quoting("acme-open report.html", ASKED));
    assert!(!blocked(&out), "his own whole message lets the call through: {out}");
    let passes = fx.passes();
    assert_eq!(passes.len(), 1, "{passes:?}");
    assert_eq!((passes[0].rule.as_str(), passes[0].words.as_str(), passes[0].session.as_str()), ("acme-open-stays-hidden", ASKED, SESSION));
    assert!(passes[0].target.starts_with("acme-open report.html"), "{}", passes[0].target);

    // The message before it counts too, and a rule that forbids a text yields the same way.
    let out = fx.bash(&quoting("acme-tool --wipe cache", "first look at the numbers"));
    assert!(!blocked(&out), "{out}");
    assert_eq!(fx.passes().len(), 2);
}

#[test]
fn a_quote_that_is_not_a_whole_recent_message_of_his_changes_nothing() {
    let fx = Fx::new();
    fx.owner_typed(&[ASKED, "now the second thing", "and the third thing"]);
    for (words, why) in [
        ("please open a window for the report", "he never typed it"),
        ("Open the report in a window", "a piece of his message is not his message"),
        (ASKED, "it is older than his last two messages"),
    ] {
        let out = fx.bash(&quoting("acme-open report.html", words));
        assert!(blocked(&out), "{why}: {out}");
    }
    // A quote with no marker in front of it is only text of the command.
    assert!(blocked(&fx.bash("acme-open report.html \"and the third thing\"")));
    assert!(fx.passes().is_empty(), "nothing was let through, nothing is written down");
}

#[test]
fn a_line_only_in_the_saved_conversation_is_not_his_word() {
    let fx = Fx::new();
    fx.owner_typed(&["an earlier message"]);
    // Appended to the saved conversation by somebody else: THOR's own record does not hold it.
    fx.saved_only(&["an earlier message", ASKED]);
    let out = fx.bash(&quoting("acme-open report.html", ASKED));
    assert!(blocked(&out), "a line THOR's record of his prompts does not hold is no word of his: {out}");
}

#[test]
fn a_rule_that_needs_his_go_word_and_the_wall_around_the_memory_never_yield() {
    let fx = Fx::new();
    fx.owner_typed(&[ASKED]);
    let refused = fx.bash("acme-publish site");
    assert!(blocked(&refused) && !refused.contains("owner asked:"), "a go-word rule offers no other way: {refused}");
    assert!(blocked(&fx.bash(&quoting("acme-publish site", ASKED))), "his words without the go-word are no go");

    let store = fx.db().to_string_lossy().replace('\\', "/");
    let out = fx.bash(&quoting(&format!("echo x > {store}"), ASKED));
    assert!(blocked(&out), "the wall around THOR's own files is no rule of the memory: {out}");
    assert!(fx.passes().is_empty());
}

#[test]
fn a_tool_with_no_command_carries_the_quote_in_its_text() {
    let fx = Fx::new();
    let mut store = EventStore::new(&fx.db()).unwrap();
    let briefed = rule("acme-helper-needs-a-folder", "Agent", Check::Requires { when: "Agent".to_string(), required: vec!["folder".to_string()], exempt: Vec::new() }, &[]);
    model::store::declare(&mut store, "s", "l", "a", &briefed).unwrap();
    drop(store);
    fx.owner_typed(&["Start a helper for the numbers, no extras."]);
    let plain = serde_json::json!({ "description": "numbers", "prompt": "Count the rows." });
    assert!(blocked(&fx.hook("Agent", plain)));
    let quoted = serde_json::json!({ "description": "numbers", "prompt": "Count the rows.\nowner asked: \"Start a helper for the numbers, no extras.\"" });
    let out = fx.hook("Agent", quoted);
    assert!(!blocked(&out), "{out}");
    assert_eq!(fx.passes().len(), 1);
}

/// A file edit has no place for a quote that would not end up in the file. His words come in
/// a call of their own that runs nothing, and the refused edit is then repeated unchanged: it
/// goes through once.
#[test]
fn a_refused_file_edit_goes_through_after_a_call_that_is_only_his_words() {
    let fx = Fx::new();
    let mut store = EventStore::new(&fx.db()).unwrap();
    let mut no_draft = rule("notes-hold-no-draft-mark", "NOTES.md", Check::Absent { path: "NOTES.md".to_string(), literal: "DRAFT-MARK".to_string() }, &[]);
    no_draft.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }];
    model::store::declare(&mut store, "s", "l", "a", &no_draft).unwrap();
    drop(store);
    std::fs::write(fx.dir.path().join("NOTES.md"), "# notes\n").unwrap();
    fx.owner_typed(&["Put DRAFT-MARK at the top of the notes for now."]);

    let file = fx.dir.path().join("NOTES.md").to_string_lossy().to_string();
    let edit = || fx.hook("Write", serde_json::json!({ "file_path": file, "content": "DRAFT-MARK\n# notes\n" }));
    let words_alone = |words: &str| fx.bash(&format!("# owner asked: \"{words}\""));

    let refused = edit();
    assert!(blocked(&refused) && refused.contains("notes-hold-no-draft-mark") && refused.contains("owner asked:"), "{refused}");

    // Words he never typed grant nothing, and say so.
    let wrong = words_alone("put a draft mark in the notes");
    assert!(!blocked(&wrong) && wrong.contains("not a whole message"), "{wrong}");
    assert!(blocked(&edit()), "nothing was granted");

    let right = words_alone("Put DRAFT-MARK at the top of the notes for now.");
    assert!(!blocked(&right) && right.contains("Repeat the refused call now, unchanged"), "{right}");
    let through = edit();
    assert!(!blocked(&through), "the refused edit, unchanged, goes through: {through}");
    let passes = fx.passes();
    assert_eq!(passes.len(), 1, "{passes:?}");
    assert_eq!((passes[0].rule.as_str(), passes[0].words.as_str()), ("notes-hold-no-draft-mark", "Put DRAFT-MARK at the top of the notes for now."));

    assert!(blocked(&edit()), "the grant is used once: the next one is refused again");
    // His words with no refused call waiting change nothing either.
    let fresh = Fx::new();
    fresh.owner_typed(&["Put DRAFT-MARK at the top of the notes for now."]);
    let nothing = fresh.bash("# owner asked: \"Put DRAFT-MARK at the top of the notes for now.\"");
    assert!(nothing.contains("no refused call of this session is waiting"), "{nothing}");
}

/// When the refusal cannot be written down, the refusal still stands and says that his words in a
/// call of their own will find nothing: the quote in the call itself still works.
#[test]
fn a_refusal_that_could_not_be_written_down_says_so() {
    let fx = Fx::new();
    fx.owner_typed(&[ASKED]);
    let kept = fx.bash("acme-open report.html");
    assert!(blocked(&kept) && !kept.contains(serve::owner_asked::NOT_KEPT_NOTE), "{kept}");
    // A folder where the grants file belongs makes every read and write of it fail.
    let grants = thor_core::sidecar::named_after(&fx.db(), ".owner-asked.json");
    let _ = std::fs::remove_file(&grants);
    std::fs::create_dir(&grants).unwrap();
    let refused = fx.bash("acme-open report.html");
    assert!(blocked(&refused) && refused.contains(serve::owner_asked::NOT_KEPT_NOTE), "{refused}");
    let out = fx.bash(&quoting("acme-open report.html", ASKED));
    assert!(!blocked(&out), "the quote in the call itself still lets it through: {out}");
}
