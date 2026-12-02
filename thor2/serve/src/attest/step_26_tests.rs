use super::*;

fn line(v: serde_json::Value) -> String {
    format!("{v}\n")
}

/// Field test 2, defect 5: the routine was rewritten after the session
/// read it, and the Stop never said so.
#[test]
fn a_routine_rewritten_after_it_was_read_is_named_and_one_read_since_is_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let routine = dir.path().join("t-eval.md");
    std::fs::write(&routine, "the owner's own routine\n").unwrap();
    let command = dir.path().join("thor-eval.md");
    std::fs::write(&command, format!("This machine runs {} - read it whole.\n", routine.display())).unwrap();
    let transcript = dir.path().join("s.jsonl");
    let read = |path: &Path, at: &str| {
        line(serde_json::json!({
            "type": "assistant",
            "timestamp": at,
            "message": {"content": [{"type": "tool_use", "name": "Read", "input": {"file_path": path.to_string_lossy()}}]},
        }))
    };
    // Read long ago: both files changed since.
    std::fs::write(&transcript, read(&routine, "2026-01-01T10:00:00.000Z")).unwrap();
    let lines = routine_reread_lines(&command, &transcript);
    assert_eq!(lines.len(), 1, "only the file that was read is named: {lines:?}");
    assert!(lines[0].contains("t-eval.md changed since you last read it"), "{lines:?}");
    // Read again after the change: quiet.
    let later = crate::time::iso8601_from_unix(crate::time::now_unix() + 3600);
    std::fs::write(&transcript, format!("{}{}", read(&routine, "2026-01-01T10:00:00.000Z"), read(&routine, &format!("{}.000Z", later.trim_end_matches('Z'))))).unwrap();
    assert!(routine_reread_lines(&command, &transcript).is_empty());
    // The skill of the same name counts as a read.
    let skill = line(serde_json::json!({
        "type": "assistant",
        "timestamp": "2026-01-01T10:00:00.000Z",
        "message": {"content": [{"type": "tool_use", "name": "Skill", "input": {"skill": "t-eval"}}]},
    }));
    std::fs::write(&transcript, skill).unwrap();
    assert_eq!(routine_reread_lines(&command, &transcript).len(), 1);
    // Never read: nothing to say.
    std::fs::write(&transcript, "").unwrap();
    assert!(routine_reread_lines(&command, &transcript).is_empty());
}

#[test]
fn the_owners_words_are_his_typed_turns_only() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("s.jsonl");
    let user = |text: &str, extra: serde_json::Value| {
        let mut v = serde_json::json!({"type": "user", "message": {"role": "user", "content": text}});
        if let (Some(map), Some(more)) = (v.as_object_mut(), extra.as_object()) {
            map.extend(more.clone());
        }
        line(v)
    };
    let text = [
        user("first go-owner", serde_json::json!({"origin": {"kind": "human"}})),
        user("hand-back go-owner", serde_json::json!({"isMeta": true, "origin": {"kind": "peer"}})),
        user("peer go-owner", serde_json::json!({"origin": {"kind": "peer"}})),
        user("second\n> quoted go-owner\n```\ngo-owner\n```\nend", serde_json::json!({"origin": {"kind": "human"}})),
        line(serde_json::json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "go-owner"}]}})),
        user("third", serde_json::json!({})),
    ]
    .concat();
    std::fs::write(&transcript, text).unwrap();
    let words = owner_messages(&transcript, 2).unwrap();
    assert_eq!(words.len(), 2, "{words:?}");
    assert!(!words.iter().any(|w| says_marker(w, "go-owner")), "quoted, fenced, meta and peer text are not his: {words:?}");
    let all = owner_messages(&transcript, 10).unwrap();
    assert!(says_marker(&all[0], "go-owner"), "{all:?}");
    assert!(owner_messages(&dir.path().join("missing.jsonl"), 2).is_err());
    assert!(says_marker("ok, Go-Owner.", "go-owner") && !says_marker("go-owners", "go-owner") && !says_marker("nogo-owner", "go-owner"));
}

#[test]
fn a_message_typed_while_a_turn_runs_is_his_and_keeps_the_record_in_step() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("s.jsonl");
    let db = dir.path().join("thor.db");
    let user = |text: &str| line(serde_json::json!({"type": "user", "origin": {"kind": "human"}, "message": {"role": "user", "content": text}}));
    let queued = |text: &str, kind: &str, mode: &str| {
        line(serde_json::json!({
            "type": "attachment", "isSidechain": false,
            "attachment": {"type": "queued_command", "prompt": text, "commandMode": mode, "origin": {"kind": kind}, "humanTurn": true},
        }))
    };
    let text = [
        user("takes too long"),
        queued("go-owner", "human", "prompt"),
        queued("<task-notification>done</task-notification>", "task-notification", "task-notification"),
        queued("peer go-owner", "peer", "prompt"),
        user("go-owner"),
    ]
    .concat();
    std::fs::write(&transcript, text).unwrap();
    // What the prompt hook recorded: the mid-turn message too.
    for (n, said) in ["takes too long", "go-owner", "go-owner"].iter().enumerate() {
        crate::prompt_record::record(&db, "s", said, n as i64);
    }
    let words = owner_messages(&transcript, 2).unwrap();
    assert_eq!(words, vec!["go-owner".to_string(), "go-owner".to_string()], "the queued message is his, the others are not");
    let pairs = words.into_iter().map(|w| (w, String::new())).collect();
    assert_eq!(crate::prompt_record::confirmed_pairs(&db, Some("s"), pairs).len(), 2, "saved conversation and record are in step");
}

#[test]
fn a_one_line_fence_and_an_unclosed_fence_do_not_hide_his_words() {
    assert!(says_marker(&owner_text(&line(serde_json::json!({"type": "user", "message": {"content": "```go-owner``` please"}}))).unwrap(), "go-owner"));
    let unclosed = line(serde_json::json!({"type": "user", "message": {"content": "start\n```\ngo-owner\nand more"}}));
    assert!(says_marker(&owner_text(&unclosed).unwrap(), "go-owner"), "an unclosed fence is not a block");
    let closed = line(serde_json::json!({"type": "user", "message": {"content": "start\n```\ngo-owner\n```\nend"}}));
    assert!(!says_marker(&owner_text(&closed).unwrap(), "go-owner"), "a real block still hides its text");
}

/// Not run by default: times the backwards read on real transcripts
/// (THOR_MEASURE_TRANSCRIPTS, paths separated by `;`).
#[test]
#[ignore]
fn measure_the_backwards_read_on_real_transcripts() {
    for path in std::env::var("THOR_MEASURE_TRANSCRIPTS").unwrap_or_default().split(';').filter(|p| !p.is_empty()) {
        let began = std::time::Instant::now();
        let lines = lines_with_owner_messages(Path::new(path), 3);
        let owners = lines.iter().filter(|l| owner_text(l).is_some()).count();
        let bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
        println!("{path}: {} lines, {owners} owner messages, {bytes} bytes read, {:?}", lines.len(), began.elapsed());
    }
}

#[test]
fn the_owners_words_are_found_behind_a_huge_stretch_of_tool_output() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("s.jsonl");
    let big = "y".repeat(1024 * 1024);
    let mut text = line(serde_json::json!({"type": "user", "message": {"content": "go-owner now"}}));
    for _ in 0..(TRANSCRIPT_TAIL_BYTES / (1024 * 1024) + 4) {
        text.push_str(&line(serde_json::json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": big}]}})));
    }
    std::fs::write(&transcript, text).unwrap();
    let words = owner_messages(&transcript, 2).unwrap();
    assert_eq!(words.len(), 1);
    assert!(says_marker(&words[0], "go-owner"));
}

/// A write THOR makes itself - here the installer's owner-
/// approval migration at session start - is made by no tool call. It is
/// never recorded as "written by another program", so it never reads as a
/// side door.
#[test]
fn a_write_by_thors_own_installer_is_never_recorded_as_unattested() {
    let root = tempfile::tempdir().unwrap();
    let rule = Item {
        id: "send-needs-the-go".to_string(),
        kind: model::item::Kind::Rule,
        text: "Sending needs the owner's go-owner marker.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "send".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("Sending without a go turns out harmless.".to_string()),
        check: Some(Check::Requires { when: "send".to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }),
    };
    const SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    let mut store = EventStore::in_memory().unwrap();
    model::store::declare(&mut store, "s", "l", "a", &rule).unwrap();
    let marked = model::store::migrate_owner_approval(&mut store, SESSION);
    assert_eq!(marked, vec!["send-needs-the-go".to_string()], "the migration ran as the installer");
    assert_eq!(record_write_verifications_in(&mut store, SESSION, Some(root.path())), 0);
    assert!(write_verdicts_of(&store, "send-needs-the-go").is_empty(), "no verdict of any kind was recorded");
}

fn write_verdicts_of(store: &EventStore, id: &str) -> HashMap<i64, model::store::WriteVerdict> {
    model::store::recorded_write_verdicts(&store.get_events_by_entity(id).unwrap())
}
