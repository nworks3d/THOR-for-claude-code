use super::*;

#[test]
fn the_short_eval_form_keeps_every_headline_and_a_few_named_lines_per_kind() {
    let mut lines = vec!["gate: 40 refusals".to_string()];
    lines.extend((0..10).map(|n| format!("  refused by: rule-{n} (3x)")));
    lines.extend((0..2).map(|n| format!("  written by: hook-{n}")));
    lines.push("pinned: 5 item(s)".to_string());
    lines.push("crowding: 2 of 9\n  outranked: a at x\n  outranked: b at y".to_string());
    let short = compact_eval_lines(&lines, 3);
    let text = short.join("\n");
    assert!(text.contains("gate: 40 refusals") && text.contains("pinned: 5 item(s)") && text.contains("crowding: 2 of 9"), "{text}");
    assert_eq!(short.iter().filter(|l| l.contains("refused by: rule-")).count(), 3, "{text}");
    assert!(text.contains("and 7 more 'refused by' line(s)") && text.contains("--full"), "{text}");
    assert_eq!(short.iter().filter(|l| l.contains("written by:")).count(), 2, "a kind within the limit stays whole: {text}");
    assert_eq!(short.iter().filter(|l| l.contains("outranked:")).count(), 2, "{text}");
    assert!(!text.contains("rule-9"), "{text}");
}

#[test]
fn falsifier_line_counts_missing_ones() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("has-one")).unwrap();
        s.append_event(
            "s", "l", "a", thor_core::event_store::EventKind::FactCreated, "old-1", None,
            r#"{"id":"old-1","kind":"rule","text":"pre-migration","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null}"#,
        )
        .unwrap();
    }
    let store = EventStore::open_existing(&db).unwrap();
    let _ = store; // keep the connection alive for the duration of the call below
    let line = falsifier_line(&db);
    assert!(line.contains("1 of 2"), "{line}");
}

#[test]
fn report_has_one_line_per_component_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let lines = report(&db, None, None, None, None, None, false, None);
    // 17: `wal_line` stays silent on a fresh store (see its own doc
    // comment - it never contributes a line unless the WAL has actually
    // outgrown both the 64 MB floor and the store itself), but
    // `dead_moment_bindings_line` always says something, "none" included,
    // and so does `working_copy_lines`, the volume line ("nothing
    // recorded yet") and the cadence line.
    assert_eq!(lines.len(), 18);
    assert!(lines[0].starts_with("memory store:"));
    assert!(lines[1].starts_with("dead moments:"));
    assert!(lines[2].starts_with("command anchors never fired:"));
    assert!(lines[3].starts_with("code index:"));
    assert!(lines[4].starts_with("replica:"));
    assert!(lines[5].starts_with("falsifiers:"));
    assert!(lines[6].starts_with("provable rules:"));
    // Straight after the coverage number, on purpose: one says how many
    // rules COULD refuse, the next says how often one DID. Read apart
    // they mislead in opposite directions.
    assert!(lines[7].starts_with("gate:"));
    // Next to the gate on purpose: one says how often it fired, the next
    // two say where it has no teeth and what nothing ever re-reads.
    assert!(lines[8].starts_with("teeth:"));
    assert!(lines[9].starts_with("pinned:"));
    assert!(lines[10].starts_with("decay:"));
    assert!(lines[11].starts_with("crowding:"));
    assert!(lines[12].starts_with("unjudged:"));
    assert!(lines[13].starts_with("semantic search:"));
    assert!(lines[14].starts_with("project keys:"));
    assert!(lines[15].starts_with("working copies:"));
    assert!(lines[16].starts_with("volume: nothing recorded yet"));
    assert!(lines[17].starts_with("evaluation cadence:"));
}

/// Doctor shows the volume - what was shown in full, what was left
/// out, the most shown facts and the Stop holds per session - for the last
/// 24 hours and 7 days, from the record the hooks keep.
#[test]
fn doctor_shows_the_volume_of_the_last_day_and_week() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    serve::volume::record_showing(&db, "s1", &["fact-a", "fact-b"], 3);
    serve::volume::record_stop(&db, "s1", true);
    serve::volume::record_stop(&db, "s1", false);
    let lines = volume_lines(&db);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("volume, last 24 hours: 2 fact(s) shown in full"), "{}", lines[0]);
    assert!(lines[0].contains("3 repeat(s) left out") && lines[0].contains("most shown: fact-a (1x), fact-b (1x)"), "{}", lines[0]);
    assert!(lines[0].contains("1 Stop hold(s) in 1 session(s), 1.0 per session on average"), "{}", lines[0]);
    assert!(lines[1].starts_with("volume, last 7 days: 2 fact(s) shown in full"), "{}", lines[1]);
    assert!(report(&db, None, None, None, None, None, false, None).iter().any(|l| l.starts_with("volume, last 24 hours")));
}
