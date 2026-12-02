use super::*;

fn item(text: &str) -> Item {
    Item {
        id: "x".to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "vitest".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

#[test]
fn an_aside_flag_is_no_text_candidate_and_removing_it_costs_nothing() {
    let with = item("Run vitest in CI (like --watch, which the dev server uses).");
    let flag = teeth_candidates(&with).into_iter().find(|c| c.value == "--watch").unwrap();
    assert_eq!(flag.source, CandidateSource::Aside);
    assert!(!flag.source.is_text());
    let without = item("Run vitest in CI.");
    assert!(weakenings_widened(&with, &without).iter().all(|w| w.label != "text candidate removed"));

    let real = item("Never run vitest --watch.");
    let flag = teeth_candidates(&real).into_iter().find(|c| c.value == "--watch").unwrap();
    assert_eq!(flag.source, CandidateSource::Flag);
    let gone = item("Run vitest.");
    assert!(weakenings_widened(&real, &gone).iter().any(|w| w.label == "text candidate removed"));
}

#[test]
fn a_flag_named_both_in_an_aside_and_in_a_prohibition_stays_a_real_candidate() {
    let both = item("Never run vitest --watch (like --watch in the dev server).");
    let flags: Vec<_> = teeth_candidates(&both).into_iter().filter(|c| c.value == "--watch").collect();
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].source, CandidateSource::Flag);
}
