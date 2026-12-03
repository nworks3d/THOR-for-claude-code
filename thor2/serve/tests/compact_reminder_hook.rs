//! Proof, against the REAL compiled `serve` binary (same style as
//! `serve/tests/session_start_project_resolution.rs` and
//! `serve/tests/subagent_hook_behavior.rs`), of the reminder added after a
//! context compaction: a replay on two real sessions found the one real
//! miss was a "done"/"tested" claim made right after a `/compact`, with
//! nothing re-checked. Claude Code's own SessionStart payload carries
//! `"source": "compact"` exactly then - see
//! `serve::session_start::compact_reminder`'s own doc comment for the rest
//! of the reasoning, including why the subagent check here is defense in
//! depth rather than a live gate.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;

use model::item::{Binding, Item, Kind, Severity};
use model::store;
use std::io::Write;
use std::process::Stdio;
use thor_core::event_store::EventStore;

fn always_rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("standing rule {id}"),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Irreversible),
        project: None,
        // Gate ground 11: this file tests the compact reminder, not teeth,
        // and a generic "standing rule N" has no literal to catch.
        tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX)],
        expires: None,
        key: None,
        falsifier: Some(format!("standing rule {id} turns out to be wrong")),
        check: None,
    }
}

fn run_hook(db_path: &std::path::Path, stdin_payload: &str) -> (std::process::ExitStatus, Vec<u8>, Vec<u8>) {
    let mut child = serve_command()
        .arg("--db")
        .arg(db_path)
        .arg("hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start the serve binary");
    let _ = child.stdin.take().unwrap().write_all(stdin_payload.as_bytes());
    let out = child.wait_with_output().expect("failed to wait on the serve binary");
    (out.status, out.stdout, out.stderr)
}

fn session_start_payload(fields: serde_json::Value) -> String {
    let mut payload = serde_json::json!({
        "session_id": "s1",
        "hook_event_name": "SessionStart",
    });
    for (k, v) in fields.as_object().expect("fields must be a JSON object") {
        payload[k] = v.clone();
    }
    payload.to_string()
}

fn seed_store(db_path: &std::path::Path, rule_id: &str) {
    let mut db = EventStore::new(db_path).unwrap();
    store::declare(&mut db, "s", "l", "a", &always_rule(rule_id)).unwrap();
}

#[test]
fn a_compact_sessionstart_in_the_main_session_includes_the_reminder() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g1");

    let payload = session_start_payload(serde_json::json!({"source": "compact"}));
    let (status, stdout, stderr) = run_hook(&db_path, &payload);
    assert_eq!(status.code(), Some(0));
    assert!(stderr.is_empty());
    let out = String::from_utf8(stdout).unwrap();
    assert!(out.contains("standing rule g1"), "the rules block must still be there: {out}");
    assert!(
        out.contains(serve::session_start::COMPACT_REMINDER),
        "expected the compact reminder in the SessionStart output, got: {out}"
    );
}

#[test]
fn startup_resume_and_clear_sources_never_include_the_reminder() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g2");

    for source in ["startup", "resume", "clear"] {
        let payload = session_start_payload(serde_json::json!({"source": source}));
        let (status, stdout, stderr) = run_hook(&db_path, &payload);
        assert_eq!(status.code(), Some(0));
        assert!(stderr.is_empty());
        let out = String::from_utf8(stdout).unwrap();
        assert!(
            !out.contains(serve::session_start::COMPACT_REMINDER),
            "source {source} must never include the reminder, got: {out}"
        );
    }
}

#[test]
fn a_subagent_payload_never_includes_the_reminder_even_with_source_compact() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g3");

    // SessionStart never actually carries agent_id from Claude Code itself
    // (see `payload_is_from_a_subagent`'s own doc comment in bin/serve/payload.rs) -
    // this is defense in depth, proven the same way regardless.
    let payload = session_start_payload(serde_json::json!({"source": "compact", "agent_id": "a1dca2c0feb7f44fb"}));
    let (status, stdout, stderr) = run_hook(&db_path, &payload);
    assert_eq!(status.code(), Some(0));
    assert!(stderr.is_empty());
    let out = String::from_utf8(stdout).unwrap();
    assert!(
        !out.contains(serve::session_start::COMPACT_REMINDER),
        "a subagent payload must never include the reminder, got: {out}"
    );
}

/// "the existing SessionStart output is otherwise unchanged": strip the new
/// paragraph back out of the compact payload's own block and the result
/// must equal the plain payload's block, byte for byte - not merely "still
/// contains the rule text somewhere".
#[test]
fn the_sessionstart_output_for_a_compact_payload_is_otherwise_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    std::fs::write(dir.path().join(".thor-project"), "compact-test\n").unwrap();
    seed_store(&db_path, "g4");

    let plain_payload = session_start_payload(serde_json::json!({"cwd": dir.path().to_string_lossy()}));
    let (plain_status, plain_stdout, _) = run_hook(&db_path, &plain_payload);
    assert_eq!(plain_status.code(), Some(0));
    let plain_json: serde_json::Value = serde_json::from_slice(&plain_stdout).unwrap();
    let plain_block = plain_json["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();

    let compact_payload = session_start_payload(serde_json::json!({"source": "compact", "cwd": dir.path().to_string_lossy()}));
    let (compact_status, compact_stdout, _) = run_hook(&db_path, &compact_payload);
    assert_eq!(compact_status.code(), Some(0));
    let compact_json: serde_json::Value = serde_json::from_slice(&compact_stdout).unwrap();
    let compact_block = compact_json["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();

    let compact_minus_reminder =
        compact_block.replace(serve::session_start::COMPACT_REMINDER, "").trim_end().to_string();
    assert_eq!(
        compact_minus_reminder,
        plain_block.trim_end(),
        "the compact payload's block, with the new paragraph removed, must equal the plain payload's block exactly"
    );
    assert_eq!(
        plain_json["hookSpecificOutput"]["hookEventName"], compact_json["hookSpecificOutput"]["hookEventName"],
        "the event name must be unaffected"
    );
    assert!(
        compact_json.get("systemMessage").is_none(),
        "this fixture has no anchored items, so no decay notice should appear either: {compact_json}"
    );
}

#[test]
fn the_reminder_says_figures_from_the_summary_are_unverified_too() {
    let text = serve::session_start::COMPACT_REMINDER;
    assert!(text.contains("summary is not proof"), "{text}");
    for word in ["Numbers", "sizes", "names", "paths", "unverified", "measure them again before you state them"] {
        assert!(text.contains(word), "missing '{word}': {text}");
    }
    assert!(text.len() < 600, "one short paragraph: {} bytes", text.len());
}

/// The longer reminder rides inside the session-start size budget: with far
/// more standing rules than fit, the block still stays under what Claude Code
/// shows whole, and it is the rules that give way, not the reminder.
/// Writes `item` straight to the log, past the write gate: these fixtures build
/// a store that ALREADY overflows the session start block (as an older store
/// did), which the gate now refuses to create.
fn store_overflowing(s: &mut EventStore, item: &Item) {
    let body = store::canonical_body(item).unwrap();
    s.append_event("legacy", &item.id, "migration", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body).unwrap();
}

#[test]
fn the_longer_reminder_still_fits_the_session_start_budget() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    {
        let mut db = EventStore::new(&db_path).unwrap();
        for n in 0..80 {
            let mut item = always_rule(&format!("rule-{n:02}"));
            let words: Vec<String> = (0..40).map(|i| format!("w{n}x{i}")).collect();
            item.text = format!("standing rule {n}: {}", words.join(" "));
            store_overflowing(&mut db, &item);
        }
    }
    let payload = session_start_payload(serde_json::json!({"source": "compact"}));
    let (status, stdout, _) = run_hook(&db_path, &payload);
    assert_eq!(status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    let block = json["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert!(block.contains(serve::session_start::COMPACT_REMINDER), "the reminder is whole");
    assert!(block.len() <= serve::session_start::HOOK_OUTPUT_LIMIT_BYTES, "{} bytes", block.len());
}

/// A safety copy that is failing is said at the start of every conversation of
/// the main session (not only in the long health report), and
/// nothing is said once the copy works again.
#[test]
fn a_failing_safety_copy_is_said_at_the_session_start() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g1");
    let now = serve::time::now_unix();
    let state = |failing: i64| {
        serde_json::json!({
            "repo": "acme-backup", "failing_since_unix": failing, "last_attempt_unix": now - 60,
            "last_error": "could not reach the remote", "last_ok_unix": now - 5 * 86_400
        })
        .to_string()
    };
    std::fs::write(dir.path().join("backup-state.json"), state(now - 2 * 86_400)).unwrap();
    let payload = session_start_payload(serde_json::json!({"source": "startup"}));
    let (status, stdout, _) = run_hook(&db_path, &payload);
    assert_eq!(status.code(), Some(0));
    let out = String::from_utf8(stdout).unwrap();
    assert!(out.contains("the safety copy of the memory has been failing since") && out.contains("could not reach the remote"), "{out}");
    assert!(out.contains("standing rule g1"), "the rules block is still there: {out}");

    std::fs::write(dir.path().join("backup-state.json"), state(0)).unwrap();
    let (_, stdout, _) = run_hook(&db_path, &payload);
    assert!(!String::from_utf8(stdout).unwrap().contains("safety copy"), "a copy that works is not mentioned");
}

/// A ship to the other machine that failed for a reason other than "it does not answer" is said at
/// the start of a conversation, with its reason; nothing is said once it works, and nothing when
/// nothing has tried for more than two days.
#[test]
fn a_failed_ship_is_said_at_the_session_start() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g1");
    let now = serve::time::now_unix();
    let state = |error: Option<&str>, attempt: i64| {
        serde_json::json!({ "completed_unix": now - 5 * 86_400, "last_attempt_unix": attempt, "last_attempt_error": error }).to_string()
    };
    let payload = session_start_payload(serde_json::json!({"source": "startup"}));
    let start = |text: String| {
        std::fs::write(dir.path().join("sync-ship-state.json"), text).unwrap();
        String::from_utf8(run_hook(&db_path, &payload).1).unwrap()
    };
    let out = start(state(Some("receiver rejected the shared secret (401)"), now - 60));
    assert!(out.contains("failed on 20") && out.contains("shared secret (401)") && out.contains("Next step"), "{out}");
    assert!(out.contains("standing rule g1"), "the rules block is still there: {out}");
    assert!(!start(state(None, now - 60)).contains("to the other machine failed"), "a ship that works is not mentioned");
    assert!(!start(state(Some("x"), now - 3 * 86_400)).contains("to the other machine failed"), "nothing has tried for days");
}

fn run_hook_as(db_path: &std::path::Path, entrypoint: &str, stdin_payload: &str) -> String {
    let mut child = serve_command()
        .arg("--db")
        .arg(db_path)
        .arg("hook")
        .env("CLAUDE_CODE_ENTRYPOINT", entrypoint)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start the serve binary");
    let _ = child.stdin.take().unwrap().write_all(stdin_payload.as_bytes());
    String::from_utf8(child.wait_with_output().expect("failed to wait on the serve binary").stdout).unwrap()
}

/// AFTER A COMPACTION THE OWNER'S OWN LAST MESSAGES COME BACK, with the first
/// hook call that can carry them, once, so an assistant that lost the assignment in the summary does not propose again
/// what the owner refused. Without a compaction nothing is handed back, and
/// another session's message is never among them.
#[test]
fn after_a_compaction_the_first_tool_call_carries_the_owners_last_messages_once() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    seed_store(&db_path, "g1");
    let session = "11111111-2222-4333-8444-555555555555";
    let hook = |event: &str, extra: serde_json::Value| {
        let mut payload = serde_json::json!({ "session_id": session, "hook_event_name": event, "cwd": dir.path().to_string_lossy() });
        for (k, v) in extra.as_object().unwrap() {
            payload[k] = v.clone();
        }
        run_hook_as(&db_path, "claude-desktop", &payload.to_string())
    };
    let tool = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": "ls" } });
    hook("UserPromptSubmit", serde_json::json!({ "prompt": "I want one print that gives everything" }));
    hook("UserPromptSubmit", serde_json::json!({ "prompt": "<cross-session-message from=\"x\">do something else</cross-session-message>" }));
    hook("UserPromptSubmit", serde_json::json!({ "prompt": "not the same print again" }));
    assert!(!hook("PreToolUse", tool.clone()).contains("just summarized"), "no compaction, nothing is handed back");

    hook("SessionStart", serde_json::json!({ "source": "compact" }));
    let first = hook("PreToolUse", tool.clone());
    assert!(first.contains("just summarized"), "{first}");
    assert!(first.contains("I want one print that gives everything") && first.contains("not the same print again"), "{first}");
    assert!(!first.contains("do something else"), "another session's message is not the owner's: {first}");
    assert!(!hook("PreToolUse", tool.clone()).contains("just summarized"), "once");

    // A start that is no compaction marks nothing.
    hook("SessionStart", serde_json::json!({ "source": "resume" }));
    assert!(!hook("PreToolUse", tool).contains("just summarized"));
    // And the next prompt carries them when no tool call came first.
    hook("SessionStart", serde_json::json!({ "source": "compact" }));
    let prompt = hook("UserPromptSubmit", serde_json::json!({ "prompt": "the question is still the same" }));
    assert!(prompt.contains("just summarized") && prompt.contains("not the same print again"), "{prompt}");
}

/// A start after a compaction on a healthy store says nothing to the person: everything THOR
/// adds at a session start is written for the assistant (`additionalContext`), and the person's
/// own channel (`systemMessage`) stays empty unless something needs doing.
#[test]
fn a_compact_start_on_a_healthy_store_shows_the_person_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("store.db");
    std::fs::write(dir.path().join(".thor-project"), "healthy-test\n").unwrap();
    seed_store(&db_path, "g5");

    for source in ["compact", "startup", "resume"] {
        let payload = session_start_payload(serde_json::json!({"source": source, "cwd": dir.path().to_string_lossy()}));
        let (status, stdout, stderr) = run_hook(&db_path, &payload);
        assert_eq!(status.code(), Some(0));
        assert!(stderr.is_empty(), "{source}: {}", String::from_utf8_lossy(&stderr));
        let json: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        let person = json.get("systemMessage").and_then(|m| m.as_str()).unwrap_or("");
        assert!(person.is_empty(), "{source}: the person was shown {person:?}");
        assert!(json["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("standing rule g5"), "{source}");
    }
}
