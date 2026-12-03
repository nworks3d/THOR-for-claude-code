//! COPY MODE (`thor_core::copy_mode`): a store with a marker beside it is
//! only ever read by the hooks.
use super::*;
use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use thor_core::event_store::EventKind;

struct Fixture {
    _dir: tempfile::TempDir,
    db: PathBuf,
    root: PathBuf,
}

/// A store holding one pinned rule and one rule that refuses any write
/// under `frozen/`, plus a checkout the hooks run in.
fn fixture(copy: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("frozen")).unwrap();
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    let pinned = Item {
        id: "pinned-1".to_string(),
        kind: Kind::Rule,
        text: "a pinned rule that the copy must still serve at session start".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "seed", "seed", "seed", &pinned).unwrap();
    let frozen = Item {
        id: "frozen-dir".to_string(),
        kind: Kind::Rule,
        text: "never write under frozen/".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Dir, value: "frozen".to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("frozen/ turns out to be safe to touch".to_string()),
        check: Some(Check::PathExists { path: "frozen".to_string() }),
    };
    model::store::declare(&mut store, "seed", "seed", "seed", &frozen).unwrap();
    let cargo_note = Item {
        id: "cargo-note".to_string(),
        kind: Kind::Orientation,
        text: "cargo builds in this checkout take a while; run them in the background".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "cargo build".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("cargo builds become quick".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "seed", "seed", "seed", &cargo_note).unwrap();
    drop(store);
    if copy {
        thor_core::copy_mode::write_marker(&db, &Default::default()).unwrap();
    }
    point_the_home_at(dir.path());
    Fixture { _dir: dir, db, root }
}

/// The hooks run in this process, so what they read of the machine (the home folder, the
/// Claude Code settings, the scheduled tasks) is read from `home`, an empty folder, and
/// never from the real profile. A folder that is gone reads as empty too.
fn point_the_home_at(home: &Path) {
    for name in ["USERPROFILE", "HOME"] {
        std::env::set_var(name, home);
    }
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    std::env::set_var("THOR_SCHTASKS_XML", home.join("no-scheduled-tasks.xml"));
}

/// (event count, chain tip, the store file's bytes)
fn snapshot(db: &Path) -> (usize, (i64, String), Vec<u8>) {
    let store = EventStore::open_read_only(db).unwrap();
    (store.event_kinds().unwrap().len(), store.contiguous_tip().unwrap(), std::fs::read(db).unwrap())
}

fn files_beside(db: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(db.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    names
}

fn payload(event: &str, root: &Path, extra: Value) -> String {
    let mut p = serde_json::json!({ "hook_event_name": event, "session_id": "s-copy", "cwd": root.display().to_string() });
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    p.to_string()
}

/// One whole session: start, several tool calls, a refusal, a prompt, a stop.
/// Returns the SessionStart block and whether the Write was refused.
fn run_session(f: &Fixture) -> (String, bool) {
    let start = hook_once(&f.db, Some(payload("SessionStart", &f.root, serde_json::json!({}))), "hook", false);
    let block = match start {
        Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
        other => panic!("expected a session start block, got {other:?}"),
    };
    for command in ["ls", "git status", "cargo build"] {
        let input = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": command } });
        hook_once(&f.db, Some(payload("PreToolUse", &f.root, input)), "hook", false);
    }
    let write = serde_json::json!({
        "tool_name": "Write",
        "tool_use_id": "toolu_1",
        "tool_input": { "file_path": "frozen/x.rs", "content": "fn x() {}" },
    });
    let refused = matches!(
        hook_once(&f.db, Some(payload("PreToolUse", &f.root, write)), "hook", false),
        Some(HookOutput::Decision(_))
    );
    hook_once(&f.db, Some(payload("UserPromptSubmit", &f.root, serde_json::json!({ "prompt": "please carry on" }))), "hook", false);
    hook_once(&f.db, Some(payload("Stop", &f.root, serde_json::json!({ "last_assistant_message": "Done." }))), "hook", false);
    (block, refused)
}

/// A laptop's hooks must not append to its copy of the
/// log, which would fork the chain from the main machine's.
#[test]
fn a_full_session_on_a_copy_leaves_the_store_byte_for_byte_and_keeps_its_telemetry_beside_it() {
    let f = fixture(true);
    let files_before = files_beside(&f.db);
    let before = snapshot(&f.db);

    let (block, refused) = run_session(&f);

    let after = snapshot(&f.db);
    assert_eq!(before.0, after.0, "the event count must not change");
    assert_eq!(before.1, after.1, "the chain tip must not change");
    assert!(before.2 == after.2, "the store file must be byte-identical");
    assert!(refused, "a rule still refuses a forbidden call on a copy");
    assert!(block.contains("pinned rule"), "the pinned rules are still served: {block}");
    assert!(block.contains("runs a copy of the memory"), "the session says it is a copy: {block}");
    assert!(block.contains("weekly check runs on the main machine"), "{block}");

    let served = thor_core::copy_mode::telemetry_lines(&f.db, "item_served");
    assert!(!served.is_empty(), "served items are noted in the sidecar");
    assert!(served.iter().any(|l| l["ids"].to_string().contains("pinned-1")));
    let refusals = thor_core::copy_mode::telemetry_lines(&f.db, "gate_refused");
    assert_eq!(refusals.len(), 1, "the refusal is noted in the sidecar");
    assert_eq!(refusals[0]["rule"], "frozen-dir");
    assert_eq!(refusals[0]["tool_use_id"], "toolu_1");

    let new_files: Vec<String> = files_beside(&f.db).into_iter().filter(|n| !files_before.contains(n)).collect();
    assert!(
        new_files.iter().all(|n| n == "copy-telemetry.jsonl" || n == "shown-counts"),
        "a copy writes nothing beside the store but its telemetry and the once-per-context counts: {new_files:?}"
    );
}

/// AN OVERFLOW PIN is not in the session start block, but the first
/// prompt of each context carries it whole, once; a new session start (or a resume) resets that.
#[test]
fn an_overflow_pin_is_left_out_of_the_start_block_and_delivered_whole_at_the_first_prompt_once() {
    let f = fixture(false);
    let text = "Answer in the owner's language, whatever the language of the machine text that arrives.";
    {
        let mut store = EventStore::new(&f.db).unwrap();
        let pin = Item {
            id: "overflow-language".to_string(),
            kind: Kind::Rule,
            text: text.to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: None,
            tags: vec![model::store::OVERFLOW_PIN_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: Some("the owner stops caring which language it is".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "seed", &pin).unwrap();
    }
    let block_of = |out: Option<HookOutput>| match out {
        Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
        _ => String::new(),
    };
    let run = |event: &str, session: &str, extra: Value| {
        let mut p: Value = serde_json::from_str(&payload(event, &f.root, extra)).unwrap();
        p["session_id"] = serde_json::json!(session);
        block_of(hook_once(&f.db, Some(p.to_string()), "hook", false))
    };
    let start = run("SessionStart", "s-over", serde_json::json!({}));
    assert!(start.contains("pinned rule") && !start.contains(text), "the block keeps its pins and not the overflow pin: {start}");
    let first = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "please carry on" }));
    assert!(first.contains(&format!("- [overflow-language] {text}")), "the first prompt carries it whole: {first}");
    let second = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "and another thing" }));
    assert!(!second.contains(text), "once per context: {second}");
    run("SessionStart", "s-over", serde_json::json!({ "source": "resume" }));
    let again = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "after the resume" }));
    assert!(again.contains(text), "a resume loses what was shown, so it comes again: {again}");
    let other = run("UserPromptSubmit", "s-other", serde_json::json!({ "prompt": "a fresh conversation" }));
    assert!(other.contains(text), "another context gets it too: {other}");
}

/// THE LENGTH REMINDER: every prompt the owner types carries the
/// rulebook's own limit in one line, a helper agent and a copy get nothing,
/// and without the length rule in the rulebook nothing is said.
#[test]
fn every_typed_prompt_carries_the_length_reminder() {
    let prompt = |f: &Fixture, session: &str, extra: Value| {
        let mut p = serde_json::json!({ "prompt": "please carry on" });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let mut text: Value = serde_json::from_str(&payload("UserPromptSubmit", &f.root, p)).unwrap();
        text["session_id"] = serde_json::json!(session);
        match hook_once(&f.db, Some(text.to_string()), "hook", false) {
            Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
            _ => String::new(),
        }
    };
    let f = fixture(false);
    assert!(!prompt(&f, "s-len", serde_json::json!({})).contains("Keep this answer under"), "no rulebook, no line");

    let rulebook = r#"[{"id":"answer-is-too-long","tier":"block","min_chars":1200,"reminder":"r"}]"#;
    std::fs::write(serve::respond::default_rulebook_path(&f.db), rulebook).unwrap();
    let first = prompt(&f, "s-len", serde_json::json!({}));
    assert!(first.contains("Keep this answer under 1200 characters"), "{first}");
    assert!(prompt(&f, "s-len", serde_json::json!({})).contains("Keep this answer under"), "and at the next prompt again");
    assert!(prompt(&f, "s-other", serde_json::json!({})).contains("Keep this answer under"), "another session");
    assert!(
        !prompt(&f, "s-helper", serde_json::json!({ "agent_id": "agent-1" })).contains("Keep this answer under"),
        "a helper agent is not the owner"
    );
    assert!(
        !prompt(&f, "s-notice", serde_json::json!({ "prompt": "<task-notification>done</task-notification>" })).contains("Keep this answer under"),
        "a notification is not the owner typing"
    );
    assert!(
        !prompt(&f, "s-other-session", serde_json::json!({ "prompt": "<cross-session-message from=\"a\">go on</cross-session-message>" }))
            .contains("Keep this answer under"),
        "another conversation's message is not the owner typing"
    );

    let copy = fixture(true);
    std::fs::write(serve::respond::default_rulebook_path(&copy.db), rulebook).unwrap();
    assert!(!prompt(&copy, "s-copy", serde_json::json!({})).contains("Keep this answer under"), "a copy records nothing");
}

/// The once-per-context showing still works on a copy.
#[test]
fn a_copy_still_shows_a_fact_once_per_context() {
    let f = fixture(true);
    let call = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": "cargo build" } });
    let show = |f: &Fixture| match hook_once(&f.db, Some(payload("PreToolUse", &f.root, call.clone())), "hook", false) {
        Some(HookOutput::Context { block, .. }) => block,
        _ => String::new(),
    };
    assert!(show(&f).contains("cargo-note"), "the first showing carries the fact");
    assert!(!show(&f).contains("cargo-note"), "the second showing in the same context carries nothing");
    assert!(f.db.parent().unwrap().join("shown-counts").is_dir(), "the once-per-context counts are kept beside the copy");
}

/// The same session on a plain store records as it always did.
#[test]
fn a_plain_store_still_records_and_writes_no_telemetry() {
    let f = fixture(false);
    let before = snapshot(&f.db).0;
    let (block, refused) = run_session(&f);
    let store = EventStore::open_existing(&f.db).unwrap();
    let kinds: Vec<EventKind> = store.event_kinds().unwrap().into_iter().map(|(k, _)| k).collect();
    assert!(kinds.len() > before, "a normal session appends events");
    assert!(kinds.contains(&EventKind::ItemServed));
    assert!(kinds.contains(&EventKind::GateRefused));
    assert!(refused);
    assert!(!block.contains("runs a copy of the memory"));
    assert!(!thor_core::copy_mode::telemetry_path(&f.db).exists());
}

/// A SELECTIVE copy (its marker names a selection; its store holds only that
/// part of the memory) is read-only in exactly the same way, and the session
/// start says what it holds.
#[test]
fn a_selective_copy_never_appends_either_and_says_what_it_holds() {
    let f = fixture(true);
    let mut marker = thor_core::copy_mode::read_marker(&f.db);
    marker.set_selection(&thor_core::copy_mode::Selection { scopes: vec!["alpha".to_string()], include_global: true });
    marker.built_selection = marker.selection().canonical();
    thor_core::copy_mode::write_marker(&f.db, &marker).unwrap();
    let before = snapshot(&f.db);

    let (block, refused) = run_session(&f);

    let after = snapshot(&f.db);
    assert_eq!(before.0, after.0, "the event count must not change");
    assert_eq!(before.1, after.1, "the chain tip must not change");
    assert!(before.2 == after.2, "the store file must be byte-identical");
    assert!(refused, "a rule still refuses a forbidden call on a selective copy");
    assert!(block.contains("holds only: project alpha, general rules (no project)"), "{block}");
    assert!(thor_core::copy_mode::read_marker(&f.db).selection().is_active(), "the hooks do not touch the marker");
}

/// A copy asks for no evaluation and holds no stop for a debt only a log
/// write can settle.
#[test]
fn a_copy_asks_no_evaluation_at_stop() {
    let f = fixture(true);
    let stop = payload("Stop", &f.root, serde_json::json!({ "last_assistant_message": "Done." }));
    let out = hook_once(&f.db, Some(stop), "hook", false);
    assert!(!matches!(out, Some(HookOutput::Decision(_))), "a copy never holds the turn: {out:?}");
}
