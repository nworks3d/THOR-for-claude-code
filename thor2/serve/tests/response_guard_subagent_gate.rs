//! A Task-tool subagent's Stop is judged differently from the owner's own
//! main session in two ways, and each is pinned here against the real
//! compiled `serve hook` binary.
//!
//! The Response Guard skips a rulebook rule marked `owner_reading_only: true`
//! for a subagent payload: such a rule is about how a reply reads to the owner
//! (length, a summary first). A rule that declares nothing, or declares a
//! malformed value, keeps applying to everyone, so the rules about whether the
//! agent told the truth still catch a subagent. The owner's own main session is
//! blocked by the same rule as before.
//!
//! The Stop-time debts that are settled through the tool server (crowding, the
//! false-proof debt) do not hold a subagent's turn: the tool server stamps its
//! writes with a session identity the subagent shares with its main session, so
//! a subagent paying one would leave a record that reads as though the owner
//! dealt with it. Each debt decides this at its own call site in `hook_once`'s
//! `Stop` arm, so each test proves its own gate. The judgement debt holds no
//! Stop at all; the evaluation asks it.
//!
//! The write gate takes no notion of a subagent, so a subagent's note is judged
//! like anyone's.

mod common;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;

use std::path::Path;

const BLOCK_TIER_RULEBOOK: &str = r#"[
  {"id":"hard-block","tier":"block","owner_reading_only":true,
   "any_of":["dat nooit meer doen"],"none_of":["any_of"],
   "reminder":"this is a hard rule, not a suggestion"}
]"#;

const BLOCK_MESSAGE: &str = "dat nooit meer doen, begrepen?";

/// The same rule as `BLOCK_TIER_RULEBOOK`, minus `owner_reading_only` -
/// declares nothing about reader scope at all,
/// the shape most rulebook rules have (honesty rules included).
const UNMARKED_BLOCK_TIER_RULEBOOK: &str = r#"[
  {"id":"unmarked-hard-block","tier":"block",
   "any_of":["dat nooit meer doen"],"none_of":["any_of"],
   "reminder":"this rule declares no owner_reading_only key at all"}
]"#;

/// Same trigger phrase again, this time with a MALFORMED `owner_reading_only`
/// (a JSON string, not a bool) - must not crash the guard and must be read
/// as not-marked, the same as `UNMARKED_BLOCK_TIER_RULEBOOK` above.
const MALFORMED_OWNER_READING_ONLY_RULEBOOK: &str = r#"[
  {"id":"malformed-owner-reading","tier":"block","owner_reading_only":"yes please",
   "any_of":["dat nooit meer doen"],"none_of":["any_of"],
   "reminder":"owner_reading_only is a string here, not a bool"}
]"#;

/// The payloads carry the test's own temporary folder as `cwd`: it has no
/// marker and no `.git` above it, so every payload resolves to no project and
/// no project's evaluation debt fires before the debt a test means to prove.
fn session_start_payload(cwd: &Path, session_id: &str) -> String {
    serde_json::json!({
        "hook_event_name": "SessionStart",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

fn subagent_stop_payload(cwd: &Path, session_id: &str, last_assistant_message: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": last_assistant_message,
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

fn main_session_stop_payload(cwd: &Path, session_id: &str, last_assistant_message: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": last_assistant_message,
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

/// A subagent's reply that breaks a rule marked `owner_reading_only` is not
/// blocked: the rule is about the owner's own reading of a reply.
#[test]
fn a_subagent_reply_that_breaks_a_block_tier_rule_is_never_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), BLOCK_TIER_RULEBOOK).unwrap();

    let out = run_hook(&db, &subagent_stop_payload(dir.path(), "s1", BLOCK_MESSAGE));
    assert!(out.trim().is_empty(), "a subagent's Stop must never be blocked by an owner_reading_only rule: {out}");
}

/// Scoped, not a kill switch: the SAME rulebook and the SAME message, minus
/// `agent_id`, still blocks the owner's own main session in the SAME store -
/// `owner_reading_only` never narrows what his own main session sees.
#[test]
fn the_owners_own_main_session_is_still_blocked_by_the_same_rule() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), BLOCK_TIER_RULEBOOK).unwrap();

    let out = run_hook(&db, &main_session_stop_payload(dir.path(), "s1", BLOCK_MESSAGE));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "the owner's own main session must still be blocked normally: {out}");
    assert!(v["reason"].as_str().unwrap().contains("hard rule"), "{out}");
}

/// A rule that declares no `owner_reading_only` key still blocks a subagent.
#[test]
fn a_subagent_reply_that_breaks_an_unmarked_rule_is_still_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), UNMARKED_BLOCK_TIER_RULEBOOK).unwrap();

    let out = run_hook(&db, &subagent_stop_payload(dir.path(), "s1", BLOCK_MESSAGE));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "an unmarked rule must still block a subagent: {out}");
    assert!(v["reason"].as_str().unwrap().contains("no owner_reading_only key"), "{out}");
}

/// The same unmarked rulebook and message block the owner's own main session.
#[test]
fn the_same_unmarked_rulebook_still_blocks_the_main_session() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), UNMARKED_BLOCK_TIER_RULEBOOK).unwrap();

    let out = run_hook(&db, &main_session_stop_payload(dir.path(), "s1", BLOCK_MESSAGE));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    assert!(v["reason"].as_str().unwrap().contains("no owner_reading_only key"), "{out}");
}

/// A malformed `owner_reading_only` value (a JSON string, not a bool) neither
/// crashes the hook nor reads as `true`: it counts as not marked, so a subagent
/// is still blocked.
#[test]
fn a_malformed_owner_reading_only_value_still_blocks_a_subagent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    std::fs::write(dir.path().join("guard-response-rulebook.json"), MALFORMED_OWNER_READING_ONLY_RULEBOOK).unwrap();

    let out = run_hook(&db, &subagent_stop_payload(dir.path(), "s1", BLOCK_MESSAGE));
    let v: serde_json::Value = serde_json::from_str(&out)
        .unwrap_or_else(|e| panic!("a malformed owner_reading_only must not crash the hook, and must still block: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
}

/// A crowded pool to write into: `MAX_ITEMS` items of equal weight already
/// claiming one moment, so the next arrival gets the crowding note rather
/// than an outright refusal.
fn crowd_a_moment(store: &mut thor_core::event_store::EventStore) {
    const DISTINCT: [&str; 5] = [
        "a webhook retry backs off before it gives up entirely",
        "the estimator rounds a quote up to whole cents",
        "a spool label carries the batch it came from",
        "the scheduler skips a printer that is on hold",
        "an invoice number never restarts inside a year",
    ];
    for i in 0..model::item::MAX_ITEMS {
        let item = model::item::Item {
            id: format!("holder-{i}"),
            kind: model::item::Kind::Rule,
            text: DISTINCT[i % DISTINCT.len()].to_string(),
            bindings: vec![model::item::Binding::Moment(intent::Action::Deploy)],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("holder {i} turns out not to matter")),
            check: None,
        };
        model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
    }
}

fn crowded_newcomer(id: &str) -> model::item::Item {
    model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: "a shipment label is printed once and never reprinted silently".to_string(),
        bindings: vec![model::item::Binding::Moment(intent::Action::Deploy)],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a label is reprinted without anyone noticing".to_string()),
        check: None,
    }
}

/// A subagent's Stop is not held for the crowding debt: settling it is a
/// `revise` or `retract` through the tool server, under a session identity the
/// subagent shares with its main session.
#[test]
fn a_subagents_stop_is_silent_for_the_crowding_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store);
    }
    // What SessionStart does: mark where the log stood when this session
    // began - crowding_debt refuses to speak at all without this watermark.
    run_hook(&db, &session_start_payload(dir.path(), "s1"));
    {
        let mut store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine")).unwrap();
    }

    let out = run_hook(&db, &subagent_stop_payload(dir.path(), "s1", ""));
    assert!(out.trim().is_empty(), "a subagent's Stop must never be held by the crowding debt: {out}");
}

/// Scoped, not a kill switch: the IDENTICAL store and payload, minus
/// `agent_id`, still blocks the owner's own main session on the crowding
/// debt with the crowding debt's own message.
#[test]
fn the_owners_own_main_session_still_gets_the_crowding_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store);
    }
    run_hook(&db, &session_start_payload(dir.path(), "s1"));
    {
        let mut store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine")).unwrap();
    }

    let out = run_hook(&db, &main_session_stop_payload(dir.path(), "s1", ""));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("mine"), "must name the crowded item: {reason}");
    assert!(reason.contains("(2) fold it"), "must be the crowding debt's own message: {reason}");
}

fn declare_watched_rule(store: &mut thor_core::event_store::EventStore, id: &str) {
    let item = model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: "a rule this fixture serves over and over".to_string(),
        // Not `Binding::Always`: a pinned item is excluded from the judgement
        // debt (`serve::usefulness::is_pinned`), so it could not stand in for an
        // owed item.
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "fixture-watched-command".to_string(),
        }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this rule turns out not to matter".to_string()),
        check: None,
    };
    model::store::declare(store, "s", "l", "a", &item).unwrap();
}

/// No Stop is held for the judgement debt, for a subagent or for the owner's
/// own main session: the evaluation asks it
/// (`serve/tests/no_upkeep_hold_at_stop.rs`). The deliveries are written
/// straight into the store with `record_delivery`, each under its own session,
/// so the debt is owed without 40 hook runs.
#[test]
fn no_stop_is_held_for_the_judgement_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
        declare_watched_rule(&mut store, "watched-rule");
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s1", i), "s1", "hook", "2026-09-09T00:00:00Z", &["watched-rule".to_string()]);
        }
    }

    for (who, payload) in [
        ("a subagent", subagent_stop_payload(dir.path(), "s1", "")),
        ("the owner's main session", main_session_stop_payload(dir.path(), "s1", "")),
    ] {
        let out = run_hook(&db, &payload);
        assert!(out.trim().is_empty(), "no Stop of {who} may be held by the judgement debt: {out}");
    }
}

/// Write `absent-guard-stale.json` directly beside the store, with exactly
/// one outstanding entry - the same fixture shape
/// `stale_guard_stop_hook.rs`'s own `write_stale_sidecar` uses.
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

/// A subagent's Stop is not held for the false-proof debt: settling an
/// outstanding entry is a `revise` or `retract` through the tool server, under
/// a session identity the subagent shares with its main session.
#[test]
fn a_subagents_stop_is_silent_for_the_false_proof_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    write_stale_sidecar(dir.path(), "r1");

    let out = run_hook(&db, &subagent_stop_payload(dir.path(), "s1", ""));
    assert!(out.trim().is_empty(), "a subagent's Stop must never be held by the false-proof debt: {out}");
}

/// Scoped, not a kill switch: the IDENTICAL sidecar, minus `agent_id`, still
/// blocks the owner's own main session on the false-proof debt with the
/// debt's own text.
#[test]
fn the_owners_own_main_session_still_gets_the_false_proof_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    write_stale_sidecar(dir.path(), "r1");

    let out = run_hook(&db, &main_session_stop_payload(dir.path(), "s1", ""));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a decision JSON: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    assert!(v["reason"].as_str().unwrap().contains("r1"), "must name the stale item: {out}");
}

/// The write gate takes no notion of a subagent: its only input is the item. A
/// note over `MAX_TEXT_CHARS` is refused through `model::store::declare`, the
/// entry point the tool server's `remember` calls, whoever writes it.
#[test]
fn a_note_over_the_length_limit_is_refused_by_the_write_gate() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();

    let mut item = crowded_newcomer("agent-written");
    item.text = "x".repeat(model::gate::MAX_TEXT_CHARS + 1);

    let err = model::store::declare(&mut store, "mcp", "mcp", "t", &item)
        .expect_err("an over-long note must be refused regardless of who wrote it");
    let message = format!("{err}");
    assert!(message.contains(&model::gate::MAX_TEXT_CHARS.to_string()), "{message}");
    assert!(message.contains("character"), "{message}");
}
