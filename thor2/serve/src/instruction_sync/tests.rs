use super::*;

struct Sandbox {
    _dir: tempfile::TempDir,
    db: PathBuf,
    file: PathBuf,
}

fn sandbox() -> Sandbox {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("memory").join("thor.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let file = dir.path().join("CLAUDE.md");
    Sandbox { _dir: dir, db, file }
}

fn files(sandbox: &Sandbox) -> Vec<PathBuf> {
    vec![sandbox.file.clone()]
}

fn start(sandbox: &Sandbox, session: &str) {
    record_start_with(&sandbox.db, session, &files(sandbox), 100, 0);
}

fn prompt(sandbox: &Sandbox, session: &str) -> Option<String> {
    at_prompt_with(&sandbox.db, session, &files(sandbox), 200, 0)
}

fn snapshots(sandbox: &Sandbox) -> usize {
    std::fs::read_dir(snapshot_dir(&sandbox.db)).map_or(0, |d| d.count())
}

#[test]
fn fingerprint_follows_the_text() {
    assert_eq!(fingerprint("a\nb"), fingerprint("a\nb"));
    assert_ne!(fingerprint("a\nb"), fingerprint("a\nc"));
    assert_eq!(fingerprint("x").len(), 16);
}

#[test]
fn diff_lists_removed_and_added_lines_in_order() {
    let lines = changed_lines("one\ntwo\nthree\nfour", "one\n2\nthree\nfour\nfive");
    assert_eq!(lines, vec!["- two", "+ 2", "+ five"]);
    assert!(changed_lines("same\n", "same\r\n").is_empty(), "line endings alone are no change");
}

#[test]
fn a_difference_too_large_to_compare_is_listed_whole() {
    let old: String = (0..1500).map(|i| format!("old {i}\n")).collect();
    let new: String = (0..1500).map(|i| format!("new {i}\n")).collect();
    assert_eq!(changed_lines(&old, &new).len(), 3000);
}

#[test]
fn the_cap_cuts_on_a_line_and_says_so() {
    let lines: Vec<String> = (0..10).map(|i| format!("+ line {i}")).collect();
    let (kept, cut) = capped(&lines, 30);
    assert!(cut);
    assert_eq!(kept.len(), 3);
    let (all, cut) = capped(&lines, 10_000);
    assert!(!cut);
    assert_eq!(all.len(), 10);
}

#[test]
fn a_long_change_ends_with_the_re_read_note() {
    let s = sandbox();
    std::fs::write(&s.file, "keep\n").unwrap();
    start(&s, "s1");
    let many: String = (0..400).map(|i| format!("added line number {i}\n")).collect();
    std::fs::write(&s.file, format!("keep\n{many}")).unwrap();
    let text = prompt(&s, "s1").unwrap();
    assert!(text.ends_with(CUT_NOTE), "{text}");
    assert!(text.len() < DIFF_MAX_BYTES + 400, "{}", text.len());
}

#[test]
fn a_changed_file_is_handed_over_once() {
    let s = sandbox();
    std::fs::write(&s.file, "rule one\nrule two\n").unwrap();
    start(&s, "s1");
    std::fs::write(&s.file, "rule one\nrule 2\n").unwrap();
    let text = prompt(&s, "s1").expect("the change is handed over");
    assert!(text.starts_with("[THOR] An instruction file changed while this session ran: "), "{text}");
    assert!(text.contains("overrides what you read at the start. Changed lines:"), "{text}");
    assert!(text.contains("\n- rule two\n+ rule 2"), "{text}");
    assert!(!text.contains("rule one"), "an unchanged line is not repeated: {text}");
    assert!(prompt(&s, "s1").is_none(), "the prompt after says nothing");
}

#[test]
fn nothing_changed_says_nothing_and_writes_nothing() {
    let s = sandbox();
    std::fs::write(&s.file, "text\n").unwrap();
    start(&s, "s1");
    let written = std::fs::read(path(&s.db)).unwrap();
    assert!(prompt(&s, "s1").is_none());
    assert_eq!(std::fs::read(path(&s.db)).unwrap(), written);
    assert_eq!(snapshots(&s), 1);
}

#[test]
fn a_file_that_appears_or_vanishes_is_said() {
    let s = sandbox();
    start(&s, "s1");
    std::fs::write(&s.file, "brand new rule\n").unwrap();
    let text = prompt(&s, "s1").unwrap();
    assert!(text.contains("appeared while this session ran"), "{text}");
    assert!(text.contains("+ brand new rule"), "{text}");
    std::fs::remove_file(&s.file).unwrap();
    let text = prompt(&s, "s1").unwrap();
    assert!(text.contains("was removed while this session ran"), "{text}");
    assert!(prompt(&s, "s1").is_none());
}

#[test]
fn a_file_over_the_cap_is_only_said_to_have_changed() {
    let s = sandbox();
    std::fs::write(&s.file, "x".repeat(SNAPSHOT_MAX_BYTES as usize + 1)).unwrap();
    start(&s, "s1");
    assert_eq!(snapshots(&s), 0, "a file over the cap has no snapshot");
    std::fs::write(&s.file, "y".repeat(SNAPSHOT_MAX_BYTES as usize + 10)).unwrap();
    let text = prompt(&s, "s1").unwrap();
    assert!(text.contains("re-read the whole file with the Read tool"), "{text}");
    assert!(!text.contains("xxxx") && !text.contains("yyyy"), "{text}");
}

#[test]
fn a_session_with_no_record_is_only_recorded() {
    let s = sandbox();
    std::fs::write(&s.file, "text\n").unwrap();
    assert!(prompt(&s, "unknown").is_none());
    std::fs::write(&s.file, "other\n").unwrap();
    assert!(prompt(&s, "unknown").is_some(), "the next change is handed over");
}

#[test]
fn sessions_are_independent() {
    let s = sandbox();
    std::fs::write(&s.file, "a\n").unwrap();
    start(&s, "s1");
    std::fs::write(&s.file, "b\n").unwrap();
    start(&s, "s2");
    assert!(prompt(&s, "s1").is_some());
    assert!(prompt(&s, "s2").is_none(), "s2 started after the edit");
}

#[test]
fn a_snapshot_no_session_refers_to_goes_and_a_used_one_stays() {
    let s = sandbox();
    std::fs::write(&s.file, "v1\n").unwrap();
    start(&s, "s1");
    std::fs::write(&s.file, "v2\n").unwrap();
    assert!(prompt(&s, "s1").is_some());
    assert_eq!(snapshots(&s), 1, "only the text s1 now holds is kept");
    assert!(snapshot_file(&s.db, &fingerprint("v2\n")).exists());
}

#[test]
fn a_young_snapshot_is_kept_even_when_unreferenced() {
    let s = sandbox();
    std::fs::write(&s.file, "v1\n").unwrap();
    start(&s, "s1");
    let orphan = snapshot_file(&s.db, "feedfacefeedface");
    std::fs::write(&orphan, "orphan").unwrap();
    prune_snapshots(&s.db, PRUNE_GRACE_SECS);
    assert!(orphan.exists());
    prune_snapshots(&s.db, 0);
    assert!(!orphan.exists());
    assert_eq!(snapshots(&s), 1);
}

#[test]
fn only_the_most_recent_sessions_are_kept() {
    let s = sandbox();
    std::fs::write(&s.file, "text\n").unwrap();
    for n in 0..(crate::pin_sync::SESSIONS_KEPT + 5) {
        record_start_with(&s.db, &format!("s{n}"), &files(&s), n as i64, 0);
    }
    let all: Sessions = serde_json::from_slice(&std::fs::read(path(&s.db)).unwrap()).unwrap();
    assert_eq!(all.len(), crate::pin_sync::SESSIONS_KEPT);
    assert!(!all.contains_key("s0") && all.contains_key("s54"));
}

#[test]
fn the_files_are_the_ones_claude_code_loads() {
    let list = instruction_files(Some(Path::new("/w/proj/sub")), Some(Path::new("/cfg")));
    let names: Vec<String> = list.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(names[0], "/cfg/CLAUDE.md");
    for expected in ["/w/proj/sub/CLAUDE.md", "/w/proj/sub/CLAUDE.local.md", "/w/proj/sub/.claude/CLAUDE.md", "/w/proj/AGENTS.md", "/w/CLAUDE.md"] {
        assert!(names.iter().any(|n| n == expected), "{expected} in {names:?}");
    }
    assert_eq!(instruction_files(None, None).len(), 0);
}
