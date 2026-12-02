use super::*;

/// GROUND 20. Why: measured on the owner's store
/// 1067 items - sixty percent of everything that had never
/// fired - were anchored to a symbol and nothing else. A symbol only
/// reaches you when that word appears in a prompt, so they were silent by
/// construction, and `decay` never noticed because the anchor still
/// resolved.
#[test]
fn a_symbol_is_never_the_only_way_in() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Symbol,
        value: "append_mutate_checked".to_string(),
    }];
    let err = declare(&item).expect_err("a symbol-only anchor can never fire");
    assert!(err.problem.contains("symbol"), "the refusal must name the anchor: {}", err.problem);
}

/// The symbol is not the problem - being the ONLY reach is. A fact that
/// also names the file it lives in keeps both.
#[test]
fn a_symbol_beside_a_real_anchor_is_fine() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![
        Binding::Target { kind: TargetKind::Symbol, value: "append_mutate_checked".to_string() },
        Binding::Target { kind: TargetKind::Path, value: "src/courier.rs".to_string() },
    ];
    declare(&item).expect("a symbol alongside a path still fires at the path");
}

/// THE TRAP THIS AVOIDS: refusing the shape on revise as well would lock
/// the backlog it exists to drain - the 695 that still carry it could no
/// longer be corrected, re-anchored or even given a falsifier.
#[test]
fn an_item_that_already_had_a_symbol_only_anchor_stays_correctable() {
    let mut existing = base(Kind::Rule);
    existing.bindings =
        vec![Binding::Target { kind: TargetKind::Symbol, value: "contiguous_tip".to_string() }];
    let mut updated = existing.clone();
    updated.text = "contiguous_tip returns the highest contiguous sequence number".to_string();
    revise(&existing, &updated).expect("an old symbol-only fact must stay correctable");

    // ... but a fresh one written today does not get in through revise.
    let mut fresh = base(Kind::Rule);
    fresh.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/courier.rs".to_string() }];
    let mut narrowed = fresh.clone();
    narrowed.bindings =
        vec![Binding::Target { kind: TargetKind::Symbol, value: "contiguous_tip".to_string() }];
    revise(&fresh, &narrowed).expect_err("a real anchor may not be traded for a symbol-only one");
}

// --------------------------------------------------------- ground 1

/// THE EXPERIENCE THIS FIXES. Measured on a throwaway install,
/// A newcomer's first fact took four attempts, because the
/// gate named one missing thing per attempt. No binding, fix that, still
/// no binding, fix that, no falsifier. Every message was clear and the
/// sequence still taught someone that this tool is hostile.
///
/// Independent problems are now listed together. A SINGLE problem must
/// still read exactly as it always did, which the rest of this module's
/// tests already pin.
#[test]
fn several_independent_problems_are_named_in_one_refusal() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![];
    item.falsifier = None;
    item.text = "x".repeat(MAX_TEXT_CHARS + 1);

    let refusal = declare(&item).expect_err("three problems must refuse");
    let whole = format!("{refusal}");
    assert!(whole.contains("3 problems"), "{whole}");
    assert!(whole.contains("no binding"), "{whole}");
    assert!(whole.contains("no falsifier"), "{whole}");
    assert!(whole.contains("over the"), "the length problem must be named too: {whole}");
}

/// One problem is still one message, word for word. The combined form is
/// only for when there really are several - otherwise every existing
/// caller and every reader would have to learn a new shape for nothing.
#[test]
fn a_single_problem_is_reported_exactly_as_before() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![];

    let refusal = declare(&item).expect_err("one problem must refuse");
    assert_eq!(refusal.problem, "a Rule with no binding can never fire");
    assert!(!format!("{refusal}").contains("problems"), "no list wording for a single problem");
}

#[test]
fn a_rule_with_no_binding_is_refused() {
    let item = base(Kind::Rule);
    assert!(declare(&item).is_err());
}

/// Why: the gate refused only a Rule with no
/// binding, while the tool text and the unpin refusal both promise that a
/// Rule OR an Orientation is refused. Five live orientations were stored
/// unbound and had never once been served.
#[test]
fn an_orientation_with_no_binding_is_refused() {
    let mut item = base(Kind::Orientation);
    item.bindings = vec![];
    let refusal = declare(&item).expect_err("an unbound orientation can never fire");
    assert_eq!(refusal.problem, "an Orientation with no binding can never fire");
    assert!(refusal.fix.contains("Always"), "the refusal names the pin as one exit: {}", refusal.fix);
}

/// The concession that keeps the backlog correctable: an orientation that
/// was stored unbound before this ground existed may still be revised for
/// anything else (a typo, a falsifier, a re-stamp by retest). Only a NEW
/// unbound one is refused, so nothing already there is ever demoted.
#[test]
fn an_orientation_that_was_already_unbound_stays_correctable() {
    let mut existing = base(Kind::Orientation);
    existing.bindings = vec![];
    let mut updated = existing.clone();
    updated.text = "do the thing, but now say why".to_string();
    revise(&existing, &updated).expect("an old unbound orientation must stay correctable");

    // A Report becoming an unbound Orientation is a NEW unbound item.
    let report = base(Kind::Report);
    let mut promoted = report.clone();
    promoted.kind = Kind::Orientation;
    revise(&report, &promoted).expect_err("a Report may not become an unbound Orientation");
}
