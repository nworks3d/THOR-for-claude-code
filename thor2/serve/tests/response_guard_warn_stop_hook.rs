//! Wires `respond::guard_verdict`'s WARN tier into `hook_once`'s `Stop` arm,
//! end to end through the real compiled `serve hook` binary, like the sibling
//! Stop-hook test files (`response_guard_stop_hook.rs` for BLOCK,
//! `capture_guard_hook.rs` / `capture_guard_self_adjudicate.rs` for the capture
//! check, `stale_guard_stop_hook.rs` for the maintenance guard).
//!
//! A rulebook rule can carry `"tier":"warn"`, and the Stop hook reads the text
//! of its warning. Each test pins one way that wiring could go wrong: the warn
//! leaks into a block, it swallows or delays a block that should fire after
//! it, a block stops being immediate, or the ordinary untiered rule regresses.
//!
//! All rulebook text and prompt/reply text here is generic and synthetic.

mod common;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/prompt_payload.rs"]
mod prompt_payload;
use prompt_payload::prompt_payload;

use std::path::Path;

/// The stdout of one `serve hook` run in the store's own folder: the Stop
/// payloads here carry no `cwd`, so the folder the process runs in must not be
/// the repository the tests were started from.
fn run_hook(db: &Path, payload: &str) -> String {
    hook::hook(db).current_dir(db.parent().unwrap()).run(payload).stdout_clean()
}

fn stop_payload(session_id: &str, last_assistant_message: &str, already_fired: bool) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": already_fired,
        "last_assistant_message": last_assistant_message,
    })
    .to_string()
}

fn subagent_stop_payload(session_id: &str, last_assistant_message: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": last_assistant_message,
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
    })
    .to_string()
}

/// Sends a real, decision-shaped prompt through `UserPromptSubmit`, so
/// `capture_stop_check` finds an unpaid capture debt at Stop. The phrase trips
/// the compiled-in narrow trigger under the default (nothing-configured)
/// `SelfAdjudicate` mode, as `capture_guard_self_adjudicate.rs` proves.
fn flag_a_real_capture_debt(db: &Path, session_id: &str, cwd: &Path) {
    run_hook(db, &prompt_payload(session_id, cwd, "from now on always run the linter first"));
}

/// Writes `absent-guard-stale.json` directly beside the store, with exactly
/// one outstanding entry, the way `stale_guard_stop_hook.rs` does: these tests
/// are about the Stop-time ordering, not about how an entry gets into the sidecar.
fn write_stale_sidecar(dir: &Path, id: &str) {
    let sidecar = serde_json::json!({
        id: {
            "outcome": "failed",
            "check": "Absent { path: \"NOTES.md\", literal: \"forbidden\" }",
            "file": "NOTES.md",
            "count": 1,
            "seq_at_record": 0,
        }
    });
    std::fs::write(dir.join("absent-guard-stale.json"), sidecar.to_string()).unwrap();
}

fn fresh_store(dir: &Path) -> std::path::PathBuf {
    let db = dir.join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    db
}

// `owner_reading_only: true` because this rule is about the shape of a reply
// for the owner's own reading (a tone he finds too directive); see
// `a_pending_warn_never_reaches_a_subagents_stop` below and the "reader scope"
// doc comment above `evaluate_opt_in` in `serve/src/respond/verdict.rs`.
const WARN_ONLY_RULEBOOK: &str = r#"[
  {"id":"prefer-warn","tier":"warn","owner_reading_only":true,
   "any_of":["ik zou liever dit anders zien"],"none_of":["any_of"],
   "reminder":"phrase this as a preference, not a directive"}
]"#;

const BLOCK_TIER_RULEBOOK: &str = r#"[
  {"id":"hard-block","tier":"block",
   "any_of":["dat nooit meer doen"],"none_of":["any_of"],
   "reminder":"this is a hard rule, not a suggestion"}
]"#;

const UNTIERED_RULEBOOK: &str = r#"[
  {"id":"no-tier-at-all",
   "any_of":["mystery phrase"],"none_of":["any_of"],
   "reminder":"no tier key at all, must still block"}
]"#;

const UNMARKED_WARN_RULEBOOK: &str = r#"[
  {"id":"unmarked-warn","tier":"warn",
   "any_of":["ik zou liever dit anders zien"],"none_of":["any_of"],
   "reminder":"this rule declares no owner_reading_only key at all"}
]"#;

const WARN_MESSAGE: &str = "ik zou liever dit anders zien, maar het is jouw project.";

// -------------------------------------------------------------------- warn

/// A rule marked `tier: "warn"` that matches a reply, with nothing else pending,
/// produces visible text on the `Stop` event that carries no `"decision"` key
/// (see `HookOutput::Warn` in `serve/hook_output.rs`). A warn is for the owner:
/// a top-level `systemMessage` only, never `hookSpecificOutput.additionalContext`
/// (at Stop that continues the conversation, so a notice that says "this Stop
/// does not hold the turn" would hold it anyway). It is also the main-session
/// control of the subagent tests below.
#[test]
fn a_warn_emits_a_top_level_system_message_and_never_carries_additional_context() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), WARN_ONLY_RULEBOOK).unwrap();

    let out = run_hook(&db, &stop_payload("s1", WARN_MESSAGE, false));
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected JSON output, got {out:?}: {e}"));

    assert!(v.get("decision").is_none(), "a warn must never carry a \"decision\" key: {out}");
    assert!(v.get("hookSpecificOutput").is_none(), "a warn must never carry additionalContext (it continues the turn): {out}");
    let system_message = v["systemMessage"]
        .as_str()
        .unwrap_or_else(|| panic!("expected a top-level systemMessage: {out}"));
    assert!(system_message.contains("preference"), "{system_message}");
}

/// A warn-tier match at Stop does not eat an unpaid capture debt: the capture
/// check still blocks in the same Stop call.
#[test]
fn a_warn_does_not_suppress_a_later_capture_guard_block() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), WARN_ONLY_RULEBOOK).unwrap();
    flag_a_real_capture_debt(&db, "s1", dir.path());

    let out = run_hook(&db, &stop_payload("s1", WARN_MESSAGE, false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "the capture guard's block must still fire after a warn: {out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("from now on always run the linter first"),
        "must be the capture guard's own block, naming its own quote, not lost: {reason}"
    );
}

/// The same guarantee for the other surface after the Response Guard in the
/// `Stop` arm, the stale-rule maintenance guard: a warn neither suppresses
/// nor delays its block past this Stop call.
#[test]
fn a_warn_does_not_delay_the_maintenance_guards_block() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), WARN_ONLY_RULEBOOK).unwrap();
    write_stale_sidecar(dir.path(), "r1");

    let out = run_hook(&db, &stop_payload("s1", WARN_MESSAGE, false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "the maintenance guard's block must still fire in this same Stop call: {out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("r1"), "must be the maintenance guard's own block, naming its id: {reason}");
}

// ------------------------------------------------------------------- block

/// A BLOCK returns immediately: a later surface's block neither overwrites nor
/// merges with it, and the capture and maintenance guards are never reached.
/// Both are armed here, so either would also block if reached; the capture
/// marker's raw bytes are compared before and after to prove
/// `capture_stop_check` never ran (it rewrites that file on every invocation).
#[test]
fn a_block_still_returns_immediately_and_nothing_after_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), BLOCK_TIER_RULEBOOK).unwrap();

    flag_a_real_capture_debt(&db, "s1", dir.path());
    let marker_path = dir.path().join(serve::capture::MARKER_FILE_NAME);
    let marker_before = std::fs::read_to_string(&marker_path).expect("the capture debt must have written a marker");
    write_stale_sidecar(dir.path(), "r1");

    let out = run_hook(&db, &stop_payload("s1", "dat nooit meer doen, begrepen?", false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("hard rule"), "must be the Response Guard's own block: {reason}");
    assert!(!reason.contains("from now on"), "must not be the capture guard's reason: {reason}");
    assert!(!reason.contains("r1"), "must not be the maintenance guard's reason: {reason}");

    let marker_after = std::fs::read_to_string(&marker_path).unwrap();
    assert_eq!(
        marker_before, marker_after,
        "capture_stop_check must never have run or touched the marker file once the Response Guard blocked"
    );
}

/// An ordinary untiered rule still blocks. `respond/tests/basics.rs` proves the
/// pure default (`an_unknown_or_missing_tier_defaults_to_block`); this proves
/// the wiring in `hook_once` still reaches it.
#[test]
fn a_rule_with_no_tier_still_blocks_exactly_as_today() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), UNTIERED_RULEBOOK).unwrap();

    let out = run_hook(&db, &stop_payload("s1", "a mystery phrase appears here", false));
    let v: serde_json::Value = serde_json::from_str(&out).expect("a decision JSON");
    assert_eq!(v["decision"], "block", "{out}");
    assert!(v["reason"].as_str().unwrap().contains("no tier key at all"), "{out}");
}

// ---------------------------------------------------------------- subagent

/// The Response Guard's rulebook judges the shape of a reply for the owner's
/// reading. An agent's reply is read by the main session, so a rule marked
/// `owner_reading_only` (`prefer-warn` is one) does not reach a subagent's own
/// Stop, warn tier included. `response_guard_subagent_gate.rs` covers the block
/// tier and says why only a marked rule is exempt; `JUDGE-TRANSPORT.md`'s
/// "Subagent gating" section describes the behaviour.
#[test]
fn a_pending_warn_never_reaches_a_subagents_stop() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), WARN_ONLY_RULEBOOK).unwrap();

    let out = run_hook(&db, &subagent_stop_payload("s1", WARN_MESSAGE));
    assert!(out.trim().is_empty(), "a subagent's Stop must never carry a Response Guard warn: {out}");
}

/// An unmarked warn-tier rule (no `owner_reading_only` key) still reaches a
/// subagent's own Stop: the warn tier's counterpart of
/// `a_subagent_reply_that_breaks_an_unmarked_rule_is_still_blocked` in
/// `response_guard_subagent_gate.rs`, which covers the block tier.
#[test]
fn an_unmarked_warn_tier_rule_still_reaches_a_subagents_stop() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), UNMARKED_WARN_RULEBOOK).unwrap();

    let out = run_hook(&db, &subagent_stop_payload("s1", WARN_MESSAGE));
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected JSON output, got {out:?}: {e}"));
    assert!(v.get("decision").is_none(), "a warn must never carry a \"decision\" key: {out}");
    let text = v["systemMessage"].as_str().unwrap_or_else(|| panic!("expected a string systemMessage: {out}"));
    assert!(text.contains("no owner_reading_only key"), "{text}");
}

// -------------------------------------------------------- other surfaces

/// `Warn` has its own top-level `systemMessage`, and it does not leak onto
/// `Context`, the shape `SessionStart`, `UserPromptSubmit` and `PreToolUse`
/// share (see `HookOutput::Context`). All three render through one match arm,
/// so proving it for `PreToolUse`, the one that needs the least fixture, proves
/// it for all three.
#[test]
fn a_context_surface_still_renders_with_no_system_message() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
        let item = model::item::Item {
            id: "never-force-push".to_string(),
            kind: model::item::Kind::Rule,
            text: "never force-push to main".to_string(),
            bindings: vec![model::item::Binding::Moment(intent::Action::Push)],
            severity: Some(model::item::Severity::Irreversible),
            project: None,
            // This file tests the response guard, and the rule is bound to a
            // moment with no literal to catch.
            tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX)],
            expires: None,
            key: None,
            falsifier: Some("a force-push to main lands clean with nobody reverting it".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
    }

    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": "s1",
        "tool_name": "Bash",
        "tool_input": { "command": "git push --force origin main" },
    })
    .to_string();

    let out = run_hook(&db, &payload);
    let v: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected JSON output, got {out:?}: {e}"));
    assert!(v.get("systemMessage").is_none(), "a Context surface must never carry systemMessage: {out}");
    assert!(v.get("decision").is_none(), "a Context surface must never carry a decision key: {out}");
    let context = v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_else(|| panic!("expected hookSpecificOutput.additionalContext: {out}"));
    assert!(context.contains("never force-push to main"), "{context}");
}

fn context_of(out: &str) -> String {
    serde_json::from_str::<serde_json::Value>(out.trim())
        .ok()
        .and_then(|v| v["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string))
        .unwrap_or_default()
}

/// A Stop warning is the owner's line at Stop (it may not wake the model),
/// but the agent still has to learn it. It is queued once and handed
/// to the same session as context when its next turn starts - at most three,
/// never twice, never to another session.
#[test]
fn a_stop_warning_reaches_the_agent_at_its_next_prompt_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), WARN_ONLY_RULEBOOK).unwrap();
    let cwd = dir.path().join("no-project");
    std::fs::create_dir_all(&cwd).unwrap();

    let out = run_hook(&db, &stop_payload("s1", WARN_MESSAGE, false));
    assert!(out.contains("systemMessage"), "{out}");
    // The same warning at a second Stop is queued once.
    run_hook(&db, &stop_payload("s1", WARN_MESSAGE, false));

    let other = run_hook(&db, &prompt_payload("s2", &cwd, "something unrelated to anything"));
    assert!(!context_of(&other).contains("preference"), "never another session's: {other}");

    let next = run_hook(&db, &prompt_payload("s1", &cwd, "something unrelated to anything"));
    let context = context_of(&next);
    assert!(context.contains("phrase this as a preference"), "the agent learns the warning at its next turn: {next}");
    assert_eq!(context.matches("phrase this as a preference").count(), 1, "queued once: {context}");

    let again = run_hook(&db, &prompt_payload("s1", &cwd, "something unrelated to anything"));
    assert!(!context_of(&again).contains("preference"), "delivered once: {again}");
}

/// A subagent's Stop warning is never queued for the session: its reply is
/// read by the session that spawned it, not handed back at the owner's turn.
/// The rule is unmarked, so the subagent's Stop does warn (the control below
/// asserts it), and the same warning from a main session is queued
/// (`a_stop_warning_reaches_the_agent_at_its_next_prompt_once`).
#[test]
fn a_subagents_stop_warning_is_not_queued() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_store(dir.path());
    std::fs::write(dir.path().join("guard-response-rulebook.json"), UNMARKED_WARN_RULEBOOK).unwrap();
    let cwd = dir.path().join("no-project");
    std::fs::create_dir_all(&cwd).unwrap();
    let stop = run_hook(&db, &subagent_stop_payload("s1", WARN_MESSAGE));
    assert!(stop.contains("no owner_reading_only key"), "control: the subagent's Stop does warn: {stop}");
    let next = run_hook(&db, &prompt_payload("s1", &cwd, "something unrelated to anything"));
    assert!(!context_of(&next).contains("At the end of your last turn"), "{next}");
    assert!(!context_of(&next).contains("no owner_reading_only key"), "{next}");
}
