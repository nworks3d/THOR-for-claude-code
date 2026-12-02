use super::*;

#[tokio::test]
async fn history_shows_the_because_line_through_the_real_tool() {
    let srv = server();
    let mut args = base_remember("weaken-history-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
        id: "weaken-history-1".to_string(),
        check_kind: Some("".to_string()),
        because: Some("superseded by CI".to_string()),
        ..Default::default()
    }))
    .await;

    let log = srv.history(Parameters(HistoryArgs { id: "weaken-history-1".to_string(), ..Default::default() })).await;
    assert!(
        log.contains("(because: superseded by CI)"),
        "history must show why the check was cleared, right on the revision's own line: {log}"
    );
}

/// One stretch of a long life: `since_seq` and `last` cut it, an empty stretch says what
/// exists, and an answer over the limit keeps the newest lines and says what it left out.
#[test]
fn history_answers_one_stretch_and_never_more_than_its_limit() {
    let log: Vec<model::store::Revision> = (1..=600).map(|n| revision(n * 10, "item_revised", None)).collect();
    let args = |since_seq, last| HistoryArgs { id: "x".to_string(), all: true, since_seq, last };
    let stretch = history_answer(&log, &args(Some(5_950), None));
    assert_eq!(stretch.lines().count(), 6, "seq 5950 to 6000: {stretch}");
    assert!(stretch.starts_with("seq 5950 "), "{stretch}");
    let newest = history_answer(&log, &args(None, Some(3)));
    assert_eq!(newest.lines().count(), 3);
    assert!(newest.contains("seq 6000 ") && !newest.contains("seq 5970 "), "{newest}");
    assert!(history_answer(&log, &args(Some(9_999), None)).contains("no event of 'x' in that stretch (600 event(s) in all, seq 10 to 6000)"));
    let whole = history_answer(&log, &args(None, None));
    assert!(whole.chars().count() <= HISTORY_MAX_CHARS + 400, "{} characters", whole.chars().count());
    assert!(whole.starts_with('(') && whole.contains("older line(s) left out") && whole.contains("since_seq"), "{}", &whole[..200]);
    assert!(whole.trim_end().ends_with(history_line(&log[599]).trim_end()), "the newest line is kept");
}

#[test]
fn history_summarises_a_run_of_item_served_and_keeps_every_other_event() {
    let log = vec![
        revision(1, "declare", None),
        revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
        revision(3, "item_served", Some("2026-10-03T10:00:00Z")),
        revision(4, "item_served", Some("2026-10-02T10:00:00Z")),
        revision(5, "gate_refused", None),
        revision(6, "item_served", Some("2026-10-05T10:00:00Z")),
        revision(7, "revise", None),
    ];
    let out = render_history(&log, false);
    assert!(out.contains("seq 2-4 item_served x3, 2026-10-01T10:00:00Z to 2026-10-03T10:00:00Z"), "{out}");
    assert!(out.contains("seq 6-6 item_served x1, at 2026-10-05T10:00:00Z"), "{out}");
    for kept in ["seq 1 declare", "seq 5 gate_refused", "seq 7 revise"] {
        assert!(out.contains(kept), "{kept} must stay in full: {out}");
    }
    assert!(!out.contains("seq 3 item_served"), "the run is one line: {out}");
    assert_eq!(out.lines().count(), 5, "{out}");
}

#[test]
fn history_with_all_returns_every_item_served_line() {
    let log = vec![
        revision(1, "declare", None),
        revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
        revision(3, "item_served", Some("2026-10-02T10:00:00Z")),
    ];
    let out = render_history(&log, true);
    assert_eq!(out.lines().count(), 3, "{out}");
    assert!(out.contains("seq 2 item_served") && out.contains("seq 3 item_served"), "{out}");
    assert!(!out.contains("summarised"), "{out}");
}

#[tokio::test]
async fn history_through_the_real_tool_folds_served_events_unless_all_is_asked() {
    let srv = server();
    let args = base_remember("served-history-1");
    let args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
    {
        let mut store = srv.store.lock().unwrap();
        for day in 1..=5 {
            let body = format!(r#"{{"served_at":"2026-10-0{day}T08:00:00Z"}}"#);
            store
                .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "served-history-1", None, &body)
                .unwrap();
        }
    }
    let short = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), ..Default::default() })).await;
    assert!(short.contains("item_served x5, 2026-10-01T08:00:00Z to 2026-10-05T08:00:00Z"), "{short}");
    assert!(short.contains("seq 1 fact_created"), "{short}");
    let full = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), all: true, ..Default::default() })).await;
    assert_eq!(full.matches(" item_served by ").count(), 5, "{full}");
}

// --------------------------------------------------------- absent_all
//
// The SET form of Absent (check_kind "absent_all", paired with
// check_literals instead of check_literal): one rule that forbids
// SEVERAL literals together as ONE item, rather than one near-duplicate
// item per literal - see `Check::AbsentAll`'s own doc comment and this
// task's own report (the owner's typography rule forbidding six
// punctuation characters is the concrete case this exists for). Each
// test below is named after the exact defect it prevents, mirroring the
// single-literal check section above.
