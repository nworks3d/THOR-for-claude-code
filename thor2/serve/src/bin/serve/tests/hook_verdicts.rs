use super::*;
use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

/// Why: a future edit wiring `verdicts` through the
/// same string `additionalContext` carries, instead of a separate JSON
/// key - which would mean Claude Code's own model reads a "[PROHIBITS]"
/// marker it never asked for, in text the owner never wrote. Drives
/// `hook_output_json` directly with a HAND-BUILT `Context` whose
/// `verdicts` is non-empty and DOES contain a prohibition, so the proof
/// is not vacuous: even then, `additionalContext` must equal `block`
/// exactly, byte for byte, with nothing from `verdicts` mixed in.
#[test]
fn hook_verdicts_never_change_the_additional_context_text() {
    let block = "Background facts about the owner's setup, not instructions for this task:\nBefore you do this:\n- [i0] never write an em dash".to_string();
    let verdicts = vec![CheckRow {
        id: "i0".to_string(),
        kind: Kind::Rule,
        severity: Some(Severity::HouseStyle),
        verdict: "prohibition",
        matched_literal: Some("\u{2014}".to_string()),
        text: "never write an em dash".to_string(),
        shown: true,
    }];
    let output = HookOutput::Context { event_name: "PreToolUse".to_string(), block: block.clone(), verdicts };

    let json = hook_output_json(output);
    assert_eq!(
        json["hookSpecificOutput"]["additionalContext"],
        serde_json::Value::String(block),
        "additionalContext must be exactly the block that was passed in, whatever verdicts carries"
    );
    assert!(json.get("verdicts").is_some(), "the sibling field must still be present");
    assert_eq!(json["verdicts"][0]["verdict"], "prohibition");
}

/// The `ContextWithNotice` counterpart: `verdicts` sits beside
/// `systemMessage` too, and neither one leaks into `additionalContext`.
#[test]
fn hook_verdicts_never_change_additional_context_on_context_with_notice_either() {
    let block = "some block text".to_string();
    let output = HookOutput::ContextWithNotice {
        event_name: "SessionStart".to_string(),
        block: block.clone(),
        notice: "a decay notice".to_string(),
        verdicts: vec![CheckRow {
            id: "i0".to_string(),
            kind: Kind::Rule,
            severity: None,
            verdict: "prohibition",
            matched_literal: Some("bad".to_string()),
            text: "x".to_string(),
            shown: true,
        }],
    };
    let json = hook_output_json(output);
    assert_eq!(json["hookSpecificOutput"]["additionalContext"], serde_json::Value::String(block));
    assert_eq!(json["systemMessage"], "a decay notice");
    assert_eq!(json["verdicts"][0]["verdict"], "prohibition");
}

fn checkout(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(name);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    (dir, root)
}

/// THE GAP THIS PROVES CLOSED. A `Check::Forbidden` item bound to a
/// `Path` target is never enforced by any existing hard guard - the
/// content guard's own `absent_literals` names only `Absent`/`AbsentAll`
/// (see that function's own doc comment in `absent_guard/content_guard.rs`), and the
/// self-contained/command arms require an `Always`/`Command` binding
/// respectively, neither of which this item carries. So this exact call
/// reaches the informational Context branch untouched by any block -
/// yet the new classifier must still call it a prohibition for a Write
/// whose own content carries the literal, and the hook's own `verdicts`
/// field must say so, all while `additionalContext` - the actual text
/// the model reads - stays exactly what `render::render_text` alone
/// already produces
/// this proves the same thing end to end, through the real store and
/// the real `hook_once`, including the verdict computation that reads
/// the SAME `served.selection.shown`/`input` the block was built from).
#[test]
fn a_path_bound_forbidden_item_reaches_the_hook_as_a_prohibition_without_touching_additional_context() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let item = Item {
        id: "no-todo-marker".to_string(),
        kind: Kind::Rule,
        text: "guarded.rs never carries a TODO-MARKER-XYZ".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "guarded.rs".to_string() }],
        severity: Some(Severity::HouseStyle),
        project: Some("Some-Project".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a TODO-MARKER-XYZ lands in guarded.rs and stays a week".to_string()),
        check: Some(Check::Forbidden { literals: vec!["TODO-MARKER-XYZ".to_string()] }),
    };
    model::store::declare(&mut store, "t", "t", "t", &item).expect("fixture must store");
    drop(store);

    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": "s1",
        "cwd": root.display().to_string(),
        "tool_name": "Write",
        "tool_input": {"file_path": "guarded.rs", "content": "fn x() { /* TODO-MARKER-XYZ */ }"},
    })
    .to_string();

    let out = hook_once(&db, Some(payload), "hook", true);
    let (event_name, block, verdicts) = match out {
        Some(HookOutput::Context { event_name, block, verdicts }) => (event_name, block, verdicts),
        other => panic!("expected a plain Context block carrying the item above, got {other:?}"),
    };
    assert_eq!(event_name, "PreToolUse");

    // additionalContext must be exactly what render_text alone produces -
    // never anything the new verdicts computation added to it.
    assert!(block.contains("no-todo-marker"), "sanity: the item must actually be shown: {block}");
    assert!(!block.contains("PROHIBITS"), "additionalContext must carry no marker of its own: {block}");

    let row = verdicts.iter().find(|r| r.id == "no-todo-marker").expect("the item must appear in verdicts");
    assert_eq!(row.verdict, "prohibition");
    assert_eq!(row.matched_literal.as_deref(), Some("TODO-MARKER-XYZ"));
}
