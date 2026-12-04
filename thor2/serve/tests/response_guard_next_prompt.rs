//! `on_break` of a reply rule: "hold" (today's behaviour, the default) holds the
//! turn at Stop and the answer is written again under the first; "next_prompt"
//! holds nothing at Stop and says the breach once, in one line, at the
//! session's next prompt. End to end through the real compiled `serve hook`
//! binary, plus the rulebook parser for the old shape.
//!
//! All rulebook and reply text is generic and synthetic.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn run_hook(db: &Path, payload: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_serve"))
        .arg("--db")
        .arg(db)
        .arg("hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
    assert!(out.stderr.is_empty(), "the hook must never write to stderr: {:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap()
}

fn stop_payload(session: &str, reply: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session,
        "stop_hook_active": false,
        "last_assistant_message": reply,
    })
    .to_string()
}

fn prompt_payload(session: &str, root: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": session,
        "cwd": root.to_string_lossy(),
        "prompt": "please carry on with the next step",
    })
    .to_string()
}

fn rulebook(on_break: &str) -> String {
    format!(
        r#"[{{"id":"answer-is-too-long","tier":"block",{on_break}"any_of":[],"none_of":["```"],"min_chars":1000,"reminder":"This answer is over 1000 characters."}}]"#
    )
}

fn fixture(rulebook: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), rulebook).unwrap();
    std::fs::write(dir.path().join("no-project-ask-mode.json"), r#"{"mode": "off"}"#).unwrap();
    (dir, db)
}

fn long_reply() -> String {
    "This sentence is plain and says nothing special at all. ".repeat(25)
}

const BREACH: &str = "Your last answer broke a reply rule";

#[test]
fn next_prompt_holds_nothing_at_stop_and_the_next_prompt_carries_the_line_once() {
    let (dir, db) = fixture(&rulebook(r#""on_break":"next_prompt","#));
    let stop = run_hook(&db, &stop_payload("s1", &long_reply()));
    assert!(stop.trim().is_empty(), "the answer is not held, so it is not written twice: {stop}");

    let first = run_hook(&db, &prompt_payload("s1", dir.path()));
    assert_eq!(first.matches(BREACH).count(), 1, "the next prompt carries the line once: {first}");
    assert!(first.contains("characters; the limit is 1000 unless the question really needs more"), "{first}");
    assert!(first.contains("Do not write that answer again"), "{first}");

    let second = run_hook(&db, &prompt_payload("s1", dir.path()));
    assert!(!second.contains(BREACH), "a breach is said once, not at every prompt: {second}");
}

#[test]
fn a_breach_is_said_only_to_its_own_session_and_a_short_answer_says_nothing() {
    let (dir, db) = fixture(&rulebook(r#""on_break":"next_prompt","#));
    assert!(run_hook(&db, &stop_payload("s1", "A short answer.")).trim().is_empty());
    assert!(!run_hook(&db, &prompt_payload("s1", dir.path())).contains(BREACH), "nothing broke, nothing is said");
    assert!(run_hook(&db, &stop_payload("s1", &long_reply())).trim().is_empty());
    assert!(!run_hook(&db, &prompt_payload("s2", dir.path())).contains(BREACH), "another session is not told");
    assert!(run_hook(&db, &prompt_payload("s1", dir.path())).contains(BREACH));
}

#[test]
fn hold_still_holds_and_says_nothing_at_the_next_prompt() {
    for field in [r#""on_break":"hold","#, ""] {
        let (dir, db) = fixture(&rulebook(field));
        let stop = run_hook(&db, &stop_payload("s1", &long_reply()));
        let v: serde_json::Value = serde_json::from_str(&stop).expect("a decision JSON");
        assert_eq!(v["decision"], "block", "field {field:?}: {stop}");
        assert!(!run_hook(&db, &prompt_payload("s1", dir.path())).contains(BREACH), "field {field:?}");
    }
}

/// A rulebook written before the field existed loads and acts as it always did,
/// and a value this parser does not know fails toward holding.
#[test]
fn an_entry_without_the_field_keeps_holding() {
    use serve::respond::{guard_verdict, parse_opt_in_rules, OnBreak};
    let old = rulebook("");
    assert_eq!(parse_opt_in_rules(&old)[0].on_break, OnBreak::Hold);
    let verdict = guard_verdict(Some(&old), &long_reply(), "", false, None);
    assert!(verdict.block_reason.is_some() && verdict.next_prompt_reason.is_none());

    let odd = rulebook(r#""on_break":"later","#);
    assert_eq!(parse_opt_in_rules(&odd)[0].on_break, OnBreak::Hold, "an unknown value holds");
    let odd_type = rulebook(r#""on_break":true,"#);
    assert_eq!(parse_opt_in_rules(&odd_type)[0].on_break, OnBreak::Hold, "a malformed value holds");

    let next = rulebook(r#""on_break":"next_prompt","#);
    let verdict = guard_verdict(Some(&next), &long_reply(), "", false, None);
    assert!(verdict.block_reason.is_none(), "{verdict:?}");
    assert!(verdict.next_prompt_reason.as_deref().is_some_and(|l| l.starts_with("[THOR] Your last answer broke")), "{verdict:?}");
}

/// The shipped example rulebook: the pure length and shape entries are said at
/// the next prompt, the entries whose wrong answer misleads still hold.
#[test]
fn the_example_rulebook_holds_only_what_would_mislead() {
    let text = include_str!("../../guard-response-rulebook.example.json");
    let rules = serve::respond::parse_opt_in_rules(text);
    let mode = |id: &str| rules.iter().find(|r| r.base.id == id).unwrap_or_else(|| panic!("{id}")).on_break;
    use serve::respond::OnBreak::{Hold, NextPrompt};
    assert_eq!(mode("answer-is-too-long"), NextPrompt);
    assert_eq!(mode("no-plain-language-tldr"), NextPrompt);
    assert_eq!(mode("no-reflexive-disclaimers"), NextPrompt);
    assert_eq!(mode("ask-user-to-check-or-fetch"), NextPrompt);
    assert_eq!(mode("checked-claim-needs-evidence"), Hold);
    assert_eq!(mode("absolute-verification-claim"), Hold);
}

/// The length the line reports is the one the limit was judged on: the address of a markdown link
/// is not read, so it is not counted.
#[test]
fn the_reported_length_is_the_visible_one() {
    use serve::respond::{guard_verdict, haystack, visible_chars};
    let reply = format!("{}[a link](https://example.test/{})", "word ".repeat(210), "p".repeat(400));
    let hay = haystack(&reply).to_lowercase();
    let (visible, raw) = (visible_chars(&hay), hay.chars().count());
    assert!(visible > 1000 && raw > visible + 300, "{visible} {raw}");
    let verdict = guard_verdict(Some(&rulebook(r#""on_break":"next_prompt","#)), &reply, "", false, None);
    let line = verdict.next_prompt_reason.expect("the answer is over the limit");
    assert!(line.contains(&format!("it was {visible} characters")), "{line}");
    assert!(!line.contains(&format!("it was {raw} characters")), "{line}");
}
