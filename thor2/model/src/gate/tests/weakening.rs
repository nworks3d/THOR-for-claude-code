use super::*;

// -------------------------------------------------------- ground 28
//
// Why: `weakenings` and
// `revise_weakening` above, GROUND 28. Each shape below has an
// `_is_refused_with_no_because` test and an `_accepts...with_a_because`
// twin, proving both halves of the same property: refused silent,
// accepted explained. Every test constructs `Item`s directly and calls
// `weakenings`/`revise_weakening` in isolation - neither function
// touches a store, so none of these need one.

/// A checked item with a real severity, a real project and two
/// bindings - the one fixture every test below starts from and mutates
/// exactly one way. Which check FORM it carries is irrelevant to every
/// shape except the two that are about the check itself.
fn checked_item() -> Item {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    item.severity = Some(Severity::Irreversible);
    item.bindings = vec![
        Binding::Always,
        Binding::Target { kind: TargetKind::Path, value: "src/thing.rs".to_string() },
    ];
    item
}

/// A LIGHT item with no check has nothing the NARROW shapes protect
/// (`weakenings`) - but the ground reads
/// `weakenings_widened` for every Rule/Orientation (A6): choosing no
/// severity and no check is no way out. Lowering its severity now owes
/// a because like any other weakening; narrowing its scope stays free.
#[test]
fn a_light_checkless_rule_owes_a_because_for_a_widened_weakening() {
    let mut before = checked_item();
    before.check = None;
    before.severity = Some(Severity::HouseStyle);
    let mut updated = before.clone();
    updated.severity = None;
    updated.project = None;
    assert!(weakenings(&before, &updated).is_empty(), "the narrow shapes still see nothing here");
    let widened = weakenings_widened(&before, &updated);
    assert!(widened.iter().any(|w| w.label == "severity cleared"), "{widened:?}");
    assert!(revise_weakening(&before, &updated, None).is_err(), "the ground reads the widened shapes");
    assert!(revise_weakening(&before, &updated, Some("house style no longer applies here")).is_ok());
    let mut narrowed = before.clone();
    narrowed.project = Some("one-project".to_string());
    assert!(revise_weakening(&before, &narrowed, None).is_ok(), "narrowing a checkless rule's scope stays free");
}
/// E: a rule marked irreversible or costly is not free to
/// weaken just because it carries no check. Measured on a copy of a real
/// store: lowering one to house style, clearing another's severity and
/// moving a third onto an anchor that never fires all went straight
/// through with no word of why.
#[test]
fn weakening_a_heavy_rule_with_no_check_needs_a_because() {
    let mut before = checked_item();
    before.check = None;
    before.severity = Some(Severity::Costly);
    let mut lowered = before.clone();
    lowered.severity = Some(Severity::HouseStyle);
    let mut cleared = before.clone();
    cleared.severity = None;
    let mut moved = before.clone();
    moved.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "never/there.md".to_string() }];
    for updated in [&lowered, &cleared, &moved] {
        assert!(!weakenings(&before, updated).is_empty(), "{updated:?}");
        assert!(revise_weakening(&before, updated, None).is_err());
        assert!(revise_weakening(&before, updated, Some("the rule moved to the new deploy script")).is_ok());
    }
    let mut narrowed = before.clone();
    narrowed.project = Some("one-project".to_string());
    assert!(weakenings(&before, &narrowed).is_empty(), "narrowing the scope of a checkless rule stays free");
}

/// A teeth reason is no longer asked for, nor
/// judged - THOR's trial decides whether a rule can have a tooth. A
/// heavy checkless rule with no reason at all passes the gate, and a
/// thin reason is refused on no ground either (it is just a tag).
#[test]
fn a_heavy_checkless_rule_needs_no_teeth_reason_at_the_gate() {
    let mut item = base(Kind::Rule);
    item.severity = Some(Severity::Irreversible);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "wevtutil cl".to_string() }];
    item.tags = vec![];
    declare(&item).expect("no reason tag is demanded any more");
    item.tags = vec![format!("{}it is a judgement rule with no fixed text", crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX)];
    declare(&item).expect("and a thin one is not refused either");
    let mut updated = item.clone();
    updated.tags = vec![];
    revise(&item, &updated).expect_err("dropping every tag is still a dropped field (ground 9), not a teeth question");
}

#[test]
fn a_quote_needs_a_matching_pair_and_a_short_command_must_stand_alone() {
    assert!(quotes_a_call("same as 'git push' here"));
    assert!(!quotes_a_call("don't do it"));
    assert!(!quotes_a_call("a '' b"));
    assert!(mentions("run gh repo edit", "gh"));
    assert!(!mentions("a ghost story", "gh"));
}

#[test]
fn weakenings_is_empty_for_a_text_only_change_on_a_checked_item() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.text = "a slightly reworded version of the same fact".to_string();
    assert!(weakenings(&before, &updated).is_empty());
    assert!(revise_weakening(&before, &updated, None).is_ok(), "a text-only revise must never need `because`");
}

#[test]
fn revise_weakening_refuses_clearing_a_checked_rules_check_with_no_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = None;
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(err.problem.contains("this clears the check of a rule that can refuse a write"), "{}", err.problem);
    assert!(err.fix.to_lowercase().contains("because"), "the fix must say to give `because`: {}", err.fix);
}

#[test]
fn revise_weakening_accepts_clearing_a_checked_rules_check_with_a_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = None;
    let found = revise_weakening(&before, &updated, Some("the file it watched was deleted on purpose"))
        .expect("a because must let this through");
    assert_eq!(
        found,
        vec![Weakening {
            label: "check cleared",
            problem: "this clears the check of a rule that can refuse a write".to_string(),
        }]
    );
}

#[test]
fn revise_weakening_refuses_changing_a_checked_rules_check_with_no_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = Some(Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() });
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(err.problem.contains("this changes the check of a rule that can refuse a write"), "{}", err.problem);
}

#[test]
fn revise_weakening_accepts_changing_a_checked_rules_check_with_a_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = Some(Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() });
    let found = revise_weakening(&before, &updated, Some("the file no longer merely needs to exist"))
        .expect("a because must let this through");
    assert_eq!(found[0].label, "check changed");
}

#[test]
fn revise_weakening_refuses_lowering_severity_on_a_checked_rule_with_no_because() {
    let before = checked_item(); // Irreversible
    let mut updated = before.clone();
    updated.severity = Some(Severity::Costly);
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(err.problem.contains("this lowers the severity of a rule that can refuse a write"), "{}", err.problem);
}

#[test]
fn revise_weakening_accepts_lowering_severity_on_a_checked_rule_with_a_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.severity = Some(Severity::Costly);
    let found = revise_weakening(&before, &updated, Some("a revert is cheap now that the check catches it"))
        .expect("a because must let this through");
    assert_eq!(found[0].label, "severity lowered");
}

#[test]
fn revise_weakening_refuses_clearing_severity_on_a_checked_rule_with_no_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.severity = None;
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(err.problem.contains("this lowers the severity of a rule that can refuse a write"), "{}", err.problem);
}

#[test]
fn revise_weakening_accepts_clearing_severity_on_a_checked_rule_with_a_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.severity = None;
    let found = revise_weakening(&before, &updated, Some("severity no longer applies once the check runs"))
        .expect("a because must let this through");
    assert_eq!(found[0].label, "severity cleared");
}

#[test]
fn revise_weakening_refuses_removing_a_binding_from_a_checked_rule_with_no_because() {
    let before = checked_item(); // Always + a Path target
    let mut updated = before.clone();
    updated.bindings = vec![Binding::Always]; // the Path target is gone
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(
        err.problem.contains("this removes a binding from a rule that can refuse a write"),
        "{}",
        err.problem
    );
}

#[test]
fn revise_weakening_accepts_removing_a_binding_from_a_checked_rule_with_a_because() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.bindings = vec![Binding::Always];
    let found = revise_weakening(&before, &updated, Some("src/thing.rs was deleted for good"))
        .expect("a because must let this through");
    assert_eq!(found[0].label, "binding removed");
}

#[test]
fn revise_weakening_refuses_narrowing_scope_on_a_checked_rule_with_no_because() {
    let mut before = checked_item();
    before.project = None; // global
    let mut updated = before.clone();
    updated.project = Some("thor2".to_string());
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(
        err.problem.contains("this narrows a rule that can refuse a write from global to one project"),
        "{}",
        err.problem
    );
}

#[test]
fn revise_weakening_accepts_narrowing_scope_on_a_checked_rule_with_a_because() {
    let mut before = checked_item();
    before.project = None;
    let mut updated = before.clone();
    updated.project = Some("thor2".to_string());
    let found = revise_weakening(&before, &updated, Some("this only ever applied inside thor2 anyway"))
        .expect("a because must let this through");
    assert_eq!(found[0].label, "scope narrowed");
}

/// THE OTHER HALF OF THE DEFINITION: raising severity and ADDING a
/// binding are both explicitly not weakening (see `weakenings`'s own doc
/// comment - "Everything else... is deliberately absent"), so neither
/// may ever need a `because`, however heavily the item is already
/// checked.
#[test]
fn revise_weakening_never_asks_for_strengthening_a_checked_rule() {
    let before = checked_item(); // Irreversible severity, two bindings
    let mut updated = before.clone();
    updated.bindings.push(Binding::Moment(intent::Action::Configure)); // ADDING a binding
    assert!(weakenings(&before, &updated).is_empty());

    let mut lowered_first = before.clone();
    lowered_first.severity = Some(Severity::HouseStyle);
    let mut raised_back = lowered_first.clone();
    raised_back.severity = Some(Severity::Irreversible); // RAISING it back up
    assert!(weakenings(&lowered_first, &raised_back).is_empty(), "raising severity must never count as weakening");
}

#[test]
fn revise_weakening_names_every_shape_at_once_when_several_apply() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = None;
    updated.severity = None;
    let err = revise_weakening(&before, &updated, None).unwrap_err();
    assert!(err.problem.contains("this clears the check"), "{}", err.problem);
    assert!(err.problem.contains("this lowers the severity"), "{}", err.problem);
}

#[test]
fn revise_weakening_treats_a_whitespace_only_because_as_missing() {
    let before = checked_item();
    let mut updated = before.clone();
    updated.check = None;
    assert!(revise_weakening(&before, &updated, Some("   ")).is_err());
}
