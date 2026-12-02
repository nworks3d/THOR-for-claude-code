use super::*;

fn refusal_text(store: &EventStore, report: &Item, ctx: &FilingContext) -> Option<String> {
    check_evaluation_report_filing(store, report, Some(ctx)).map(|r| r.problem)
}

fn with_text(id: &str, project: &str, text: &str) -> Item {
    let mut report = eval_report(id, project);
    report.text = text.to_string();
    report
}

#[test]
fn thor_change_line_needs_three_fields() {
    let read = |text: &str| thor_change_lines(text);
    assert_eq!(
        read("THOR-CHANGE: a | b | c"),
        vec![ThorChangeLine::Ok { change: "a".into(), happened: "b".into(), fixes: "c".into() }]
    );
    assert_eq!(
        read("  - **THOR-CHANGE:** x | y | z").len(),
        1,
        "a marker in front of the word is tolerated like it is for MISTAKES"
    );
    for bad in ["THOR-CHANGE: a | b", "THOR-CHANGE: a | b | c | d", "THOR-CHANGE: a |  | c", "THOR-CHANGE:", "THOR-CHANGE: just words"] {
        assert!(matches!(read(bad).as_slice(), [ThorChangeLine::Malformed(_)]), "{bad}");
    }
    let example = read(THOR_CHANGE_EXAMPLE);
    assert!(matches!(example.as_slice(), [ThorChangeLine::Ok { .. }]), "the quoted example is itself valid: {example:?}");
    assert!(read("no marker here\nTHOR-CHANGES: a | b | c").is_empty());
}

#[test]
fn none_is_accepted() {
    assert_eq!(thor_change_lines("THOR-CHANGE: none"), vec![ThorChangeLine::None]);
    assert_eq!(thor_change_lines("- `THOR-CHANGE: None`"), vec![ThorChangeLine::None]);
}

#[test]
fn filing_refused_without_the_line() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "tc-session", "tc");
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap().requiring_thor_change(true);
    let missing = refusal_text(&store, &with_text("eval-tc-1", "tc", "TLDR only"), &ctx).expect("refused");
    assert!(missing.contains("THOR-CHANGE: none") && missing.contains(THOR_CHANGE_FORMAT), "{missing}");
    let malformed = refusal_text(&store, &with_text("eval-tc-1", "tc", "THOR-CHANGE: one | two"), &ctx).expect("refused");
    assert!(malformed.contains("does not have three fields") && malformed.contains(THOR_CHANGE_EXAMPLE), "{malformed}");
    assert!(refusal_text(&store, &with_text("eval-tc-1", "tc", "THOR-CHANGE: none"), &ctx).is_none());
    assert!(refusal_text(&store, &with_text("eval-tc-1", "tc", &format!("x\n{THOR_CHANGE_EXAMPLE}")), &ctx).is_none());
}

#[test]
fn filing_allowed_without_it_when_not_required() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "tc-session", "tc");
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap();
    assert!(!ctx.thor_change_required);
    assert!(refusal_text(&store, &with_text("eval-tc-1", "tc", "TLDR only"), &ctx).is_none());
    let malformed = refusal_text(&store, &with_text("eval-tc-1", "tc", "THOR-CHANGE: one | two"), &ctx);
    assert!(malformed.is_some(), "a malformed line is refused even when none is required");
}
