use super::*;
use model::item::{Binding, Item, Kind};

fn pinned(id: &str, text: &str, project: Option<&str>) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: text.to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        },
    }
}

fn db() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    (dir, db)
}

#[test]
fn a_revised_note_is_handed_over_once() {
    let (_dir, db) = db();
    let before = current(&[pinned("a", "old text", None), pinned("b", "same", None)], Some("p"), false);
    record_start(&db, "s1", &before);
    let after = current(&[pinned("a", "new text", None), pinned("b", "same", None)], Some("p"), false);
    let handed = at_prompt(&db, "s1", &after, &[]).expect("the changed note is handed over");
    assert!(handed.text.contains("- [a] new text"), "{}", handed.text);
    assert!(!handed.text.contains("[b]"), "an unchanged note is not repeated: {}", handed.text);
    assert_eq!(handed.shown, vec!["a".to_string()]);
    assert!(at_prompt(&db, "s1", &after, &[]).is_none(), "the prompt after says nothing");
}

#[test]
fn nothing_changed_says_nothing_and_writes_nothing() {
    let (_dir, db) = db();
    let pins = current(&[pinned("a", "text", None)], None, false);
    record_start(&db, "s1", &pins);
    let written = std::fs::read(path(&db)).unwrap();
    assert!(at_prompt(&db, "s1", &pins, &[]).is_none());
    assert_eq!(std::fs::read(path(&db)).unwrap(), written, "an unchanged prompt does not rewrite the record");
}

#[test]
fn a_new_pin_is_handed_over() {
    let (_dir, db) = db();
    record_start(&db, "s1", &current(&[pinned("a", "text", None)], None, false));
    let now = current(&[pinned("a", "text", None), pinned("n", "brand new", None)], None, false);
    let handed = at_prompt(&db, "s1", &now, &[]).unwrap();
    assert!(handed.text.contains("- [n] brand new"));
    assert!(!handed.text.contains("- [a]"));
}

#[test]
fn an_unpinned_or_retracted_note_is_named_as_no_longer_applying() {
    let (_dir, db) = db();
    record_start(&db, "s1", &current(&[pinned("a", "x", None), pinned("b", "y", None)], None, false));
    let now = current(&[pinned("b", "y", None)], None, false);
    let handed = at_prompt(&db, "s1", &now, &[]).unwrap();
    assert!(handed.text.contains("no longer applies: a"), "{}", handed.text);
    assert!(handed.shown.is_empty());
    assert!(at_prompt(&db, "s1", &now, &[]).is_none(), "said once");
}

#[test]
fn another_projects_pin_is_never_handed_over() {
    let (_dir, db) = db();
    record_start(&db, "s1", &current(&[], Some("mine"), false));
    let now = current(&[pinned("x", "theirs", Some("other")), pinned("y", "mine", Some("mine"))], Some("mine"), false);
    let handed = at_prompt(&db, "s1", &now, &[]).unwrap();
    assert!(handed.text.contains("- [y] mine"));
    assert!(!handed.text.contains("theirs"));
}

#[test]
fn a_note_handed_by_another_door_this_prompt_is_not_repeated() {
    let (_dir, db) = db();
    record_start(&db, "s1", &[]);
    let now = current(&[pinned("o", "overflow", None)], None, false);
    assert!(at_prompt(&db, "s1", &now, &["o".to_string()]).is_none());
    assert!(at_prompt(&db, "s1", &now, &[]).is_none(), "and it counts as handed from then on");
}

#[test]
fn a_session_with_no_record_is_only_recorded() {
    let (_dir, db) = db();
    let now = current(&[pinned("a", "text", None)], None, false);
    assert!(at_prompt(&db, "unknown", &now, &[]).is_none());
    assert!(at_prompt(&db, "unknown", &now, &[]).is_none());
    let revised = current(&[pinned("a", "changed", None)], None, false);
    assert!(at_prompt(&db, "unknown", &revised, &[]).is_some(), "later changes are handed over");
}

#[test]
fn what_does_not_fit_is_named_by_id() {
    let (_dir, db) = db();
    record_start(&db, "s1", &[]);
    let big = "x".repeat(3000);
    let items: Vec<LiveItem> = (0..6).map(|n| pinned(&format!("big{n}"), &big, None)).collect();
    let handed = at_prompt(&db, "s1", &current(&items, None, false), &[]).unwrap();
    assert!(handed.text.len() <= model::item::HOOK_OUTPUT_LIMIT_BYTES, "{}", handed.text.len());
    assert!(handed.shown.len() < 6);
    assert!(handed.text.contains("did not fit") && handed.text.contains("get tool"), "{}", handed.text);
    assert!(at_prompt(&db, "s1", &current(&items, None, false), &[]).is_none(), "the rest is not named again");
}

#[test]
fn the_sidecar_stays_bounded_and_keeps_the_newest_session() {
    let (_dir, db) = db();
    let pins = current(&[pinned("a", "text", None)], None, false);
    record_start_at(&db, "z-oldest", &pins, 1);
    record_start_at(&db, "a-newest", &pins, 1_000_000);
    for n in 0..(SESSIONS_KEPT as i64 + 10) {
        record_start_at(&db, &format!("m{n:03}"), &pins, 10 + n);
    }
    let all: Sessions = serde_json::from_slice(&std::fs::read(path(&db)).unwrap()).unwrap();
    assert_eq!(all.len(), SESSIONS_KEPT);
    assert!(!all.contains_key("z-oldest"), "the oldest session went");
    assert!(all.contains_key("a-newest"), "the first by name is kept");
}
