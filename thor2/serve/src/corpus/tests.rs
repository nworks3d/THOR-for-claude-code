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

/// The clock is read only every `LINES_PER_CLOCK_CHECK` lines, so the file holds many times that.
#[test]
fn a_scan_past_its_deadline_stops_and_says_where() {
    let many = LINES_PER_CLOCK_CHECK as usize * 20;
    let (_dir, db) = corpus_with_calls(many);
    let now = 1_800_000_100;
    let (rows, _, _, stopped) = select_calls_until(&db, now, 100_000, &|_| true, Some(Instant::now()));
    let stop = stopped.expect("the deadline had passed");
    assert!(rows.len() < many && stop.calls_seen < many as u64, "{} rows, {stop:?}", rows.len());
    assert!(stop.calls_in_all() >= stop.calls_seen);
    let (rows, total, _, stopped) = select_calls_until(&db, now, 100_000, &|_| true, None);
    assert_eq!((rows.len(), total, stopped), (many, many as u64, None), "no deadline reads it all");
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

#[test]
fn a_line_that_is_not_text_does_not_end_the_reading() {
    let (_dir, db) = corpus_with_calls(2);
    let mut bytes = std::fs::read(calls_path(&db)).unwrap();
    bytes.extend_from_slice(b"{\"k\":\"c\",\"id\":\"bad\",\"t\":1800000000,\"tool\":\"\xff\xfe\"}\n");
    bytes.extend_from_slice(b"{\"k\":\"c\",\"id\":\"after\",\"t\":1800000000,\"tool\":\"Bash\"}\n");
    std::fs::write(calls_path(&db), bytes).unwrap();
    assert_eq!(count_calls(&db, 1_800_000_100), 4, "the lines after the bad one are still counted");
    prune_file(&calls_path(&db), CALLS_CAP_BYTES, 1_800_000_100);
    assert_eq!(count_calls(&db, 1_800_000_100), 4, "a prune keeps the lines after the bad one");
}

#[test]
fn appends_and_prunes_from_several_threads_lose_no_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines.jsonl");
    let now = 1_800_000_000;
    let cap = 1_000_000;
    let threads: Vec<_> = (0..4)
        .map(|n| {
            let path = path.clone();
            std::thread::spawn(move || {
                for i in 0..25 {
                    append(&path, &[format!("{{\"k\":\"c\",\"id\":\"t{n}-{i}\",\"t\":{now}}}")], cap, now);
                    if i % 5 == 0 {
                        prune_file(&path, cap, now);
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap().lines().count();
    assert_eq!(kept, 100);
}
