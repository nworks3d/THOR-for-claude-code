//! The Response Guard, end to end through the real `serve hook` binary on a
//! Stop payload. It watches the assistant's reply, not the store (see
//! `serve::respond`).
//!
//! Every case drives the actual compiled binary the hook fires, with a real
//! rulebook file beside a real (empty) store, exactly as production does.

mod common;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;
#[path = "common/prompt_payload.rs"]
mod prompt_payload;
#[path = "common/store.rs"]
mod store;
use store::store_with;


const RULEBOOK: &str = r#"[
  {"id":"no-plain-language-tldr",
   "any_of":["md5","commit ","gepusht","fsck","exit=0"],
   "none_of":["tldr","kort:","any_of"],
   "min_chars":600,
   "reminder":"open with a TLDR in plain language"},
  {"id":"ask-user-to-check",
   "any_of":["kun je checken","can you check"],
   "none_of":["any_of"],
   "reminder":"check whether you can reach it yourself first"}
]"#;

/// A store the hook can open, plus the rulebook beside it.
fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    store_with(&[("guard-response-rulebook.json", RULEBOOK)])
}

fn stop_payload(message: &str, already_fired: bool) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": "t",
        "stop_hook_active": already_fired,
        "last_assistant_message": message,
    })
    .to_string()
}

/// A long technical answer with a commit hash and no TLDR is held.
#[test]
fn a_long_technical_reply_without_tldr_is_blocked() {
    let (_dir, db) = fixture();
    let msg = format!("the commit fsck run is done, all gepusht. {}", "detail ".repeat(120));
    let out = run_hook(&db, &stop_payload(&msg, false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "{out}");
    assert!(v["reason"].as_str().unwrap().contains("TLDR"), "{out}");
}

#[test]
fn the_same_reply_with_a_tldr_yields_silently() {
    let (_dir, db) = fixture();
    let msg = format!("TLDR: het werkt. the commit fsck run is done, gepusht. {}", "detail ".repeat(120));
    let out = run_hook(&db, &stop_payload(&msg, false));
    assert!(out.trim().is_empty(), "a clean reply must produce no decision: {out}");
}

/// Loop safety: once a guard has fired this turn, it must never re-block - a
/// still-imperfect revised answer would otherwise loop forever.
#[test]
fn a_guard_that_already_fired_this_turn_never_re_blocks() {
    let (_dir, db) = fixture();
    let msg = format!("the commit fsck run is done, all gepusht. {}", "detail ".repeat(120));
    let out = run_hook(&db, &stop_payload(&msg, true));
    assert!(!out.contains("\"decision\":\"block\""), "a second pass must never hold the turn: {out}");
}

/// ...but it must not go blind either: a follow-up reply right after a nudge
/// arrives with stop_hook_active set, and those are the replies most likely to
/// need the guard. A warning cannot hold the turn, so saying it costs no loop
/// safety.
#[test]
fn a_second_pass_still_says_what_it_found_as_a_warning() {
    let (_dir, db) = fixture();
    let msg = format!("the commit fsck run is done, all gepusht. {}", "detail ".repeat(120));
    let out = run_hook(&db, &stop_payload(&msg, true));
    assert!(!out.trim().is_empty(), "the second pass must not stay silent about a reply it faults");
    assert!(
        out.to_lowercase().contains("tldr"),
        "and it must name what is missing, not just make a noise: {out}"
    );
}

/// Asking the owner to do what the assistant can do itself is held too.
#[test]
fn asking_the_user_to_do_what_i_can_is_blocked() {
    let (_dir, db) = fixture();
    let out = run_hook(&db, &stop_payload("kun je checken of dat bestand er staat?", false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "{out}");
}

/// Fail-open: no rulebook beside the store means the guard blocks nothing,
/// never errors, still exits 0.
#[test]
fn a_missing_rulebook_blocks_nothing_and_exits_zero() {
    // deliberately NO rulebook file beside it
    let (_dir, db) = store_with(&[]);
    let msg = format!("the commit fsck run is done, gepusht. {}", "detail ".repeat(120));
    let out = run_hook(&db, &stop_payload(&msg, false));
    assert!(out.trim().is_empty(), "no rulebook = no block: {out}");
}

// ------------------------------------------------------------- a rule that is ignored

/// A rulebook entry that carries no reminder is dropped by the loader. The Stop tells the person
/// once per session in one short sentence of the recorded language, with no rule id and no file
/// name, and never holds the turn for it. The detail (rule, file, reason) goes to the assistant
/// at its next prompt.
#[test]
fn a_rule_that_is_ignored_is_named_once_per_session_and_never_blocks() {
    let (dir, db) = store_with(&[(
        "guard-response-rulebook.json",
        r#"[{"id":"broken-rule","any_of":["md5"]},{"id":"fine","any_of":["never-said"],"reminder":"x"}]"#,
    )]);
    serve::plan::set_reply_language(&db, Some("nl")).unwrap();
    let cwd = dir.path().join("no-project");
    std::fs::create_dir_all(&cwd).unwrap();
    let say = |session: &str| {
        let payload = serde_json::json!({
            "hook_event_name": "Stop", "session_id": session, "stop_hook_active": false, "last_assistant_message": "klaar, alles staat erin.",
        })
        .to_string();
        run_hook(&db, &payload)
    };
    let first = say("ignored-1");
    let v: serde_json::Value = serde_json::from_str(&first).unwrap_or_else(|e| panic!("a systemMessage was expected: {e}: {first}"));
    assert!(v.get("decision").is_none(), "the turn is never held for it: {first}");
    let line = v["systemMessage"].as_str().unwrap_or_default();
    assert_eq!(line, serve::person_line::line(serve::person_line::Hold::RulesIgnored, Some("nl")), "{first}");
    assert!(!line.contains("broken-rule") && !line.contains(".json") && !line.contains("no reminder text"), "the person gets no rule id, file or reason: {first}");
    assert!(say("ignored-1").trim().is_empty(), "the same session is told once");
    assert!(say("ignored-2").contains("Een paar van de geschreven instructies"), "another session is told again");

    let next = run_hook(&db, &prompt_payload::prompt_payload("ignored-1", &cwd, "something unrelated to anything"));
    let next: serde_json::Value = serde_json::from_str(&next).unwrap();
    let context = next["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default();
    assert!(
        context.contains("broken-rule") && context.contains("guard-response-rulebook.json") && context.contains("no reminder text"),
        "the assistant learns which rule, which file and why: {context}"
    );
}
