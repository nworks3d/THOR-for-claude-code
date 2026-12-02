use super::*;

#[test]
fn a_hook_refusal_is_told_from_a_failed_call_and_names_every_rule() {
    let one = "PreToolUse:Bash hook error: [THOR] rule alpha forbids this text (\"x\"); found in what is about to be written: \"y\"";
    assert_eq!(refusal_of(one), (vec!["alpha".to_string()], true));
    let two = "PreToolUse:Agent hook error: [THOR] this call trips 2 rules at once - answer ALL of them in one go, then run it again.\n\n[THOR] rule alpha forbids this\n\n[THOR] rule beta forbids that";
    assert_eq!(refusal_of(two), (vec!["alpha".to_string(), "beta".to_string()], true));
    assert_eq!(refusal_of("Exit code 1\nboom"), (Vec::new(), false));
    let other = "PreToolUse:Bash hook error: precommit gate says no";
    assert_eq!(refusal_of(other), (Vec::new(), true));
}

fn corpus_with_calls(n: usize) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let mut text = String::new();
    for i in 0..n {
        text.push_str(&format!("{{\"k\":\"c\",\"id\":\"c{i}\",\"t\":1800000000,\"tool\":\"Bash\"}}\n"));
    }
    std::fs::write(calls_path(&db), text).unwrap();
    (dir, db)
}

#[test]
fn a_scan_past_its_deadline_stops_and_says_where() {
    let (_dir, db) = corpus_with_calls(5000);
    let now = 1_800_000_100;
    let (rows, _, _, stopped) = select_calls_until(&db, now, 100_000, &|_| true, Some(Instant::now()));
    let stop = stopped.expect("the deadline had passed");
    assert!(rows.len() < 5000 && stop.calls_seen < 5000, "{} rows, {stop:?}", rows.len());
    assert!(stop.calls_in_all() >= stop.calls_seen);
    let (rows, total, _, stopped) = select_calls_until(&db, now, 100_000, &|_| true, None);
    assert_eq!((rows.len(), total, stopped), (5000, 5000, None), "no deadline reads it all");
}

#[test]
fn a_text_is_cut_and_the_call_is_marked() {
    let mut cut = false;
    let long = "x".repeat(STRING_CLIP + 10);
    let out = scrubbed(&serde_json::json!({"command": long, "n": 3}), STRING_CLIP, &mut cut);
    assert!(cut);
    assert_eq!(out["command"].as_str().unwrap().chars().count(), STRING_CLIP);
    let mut cut = false;
    scrubbed(&serde_json::json!({"command": "ls"}), STRING_CLIP, &mut cut);
    assert!(!cut);
}
