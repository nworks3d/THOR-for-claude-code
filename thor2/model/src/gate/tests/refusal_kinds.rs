use super::*;
use crate::item::TargetKind;

fn kind_of(item: &Item) -> RefusalKind {
    declare(item).expect_err("the item must be refused").kind
}

fn bound_rule(bindings: Vec<Binding>) -> Item {
    let mut item = base(Kind::Rule);
    item.bindings = bindings;
    item
}

fn target(kind: TargetKind, value: &str) -> Binding {
    Binding::Target { kind, value: value.to_string() }
}

/// A caller counts refusals by their ground. The ground is a code on the refusal, so rewording
/// the sentence a person reads cannot move a refusal into another count.
#[test]
fn every_named_ground_carries_its_own_kind() {
    let mut no_binding = base(Kind::Rule);
    no_binding.bindings.clear();
    assert_eq!(kind_of(&no_binding), RefusalKind::RuleWithNoBinding);

    let mut expires = bound_rule(vec![Binding::Always]);
    expires.expires = Some("2027-01-01".to_string());
    assert_eq!(kind_of(&expires), RefusalKind::ExpiresOnAKindThatNeverExpires);

    let mut archive = base(Kind::Report);
    archive.bindings = vec![Binding::Always];
    assert_eq!(kind_of(&archive), RefusalKind::ArchiveKindWithABinding);

    let mut long = bound_rule(vec![Binding::Always]);
    long.text = "x".repeat(MAX_TEXT_CHARS + 1);
    assert_eq!(kind_of(&long), RefusalKind::TextOverCharLimit);

    let mut lookup = base(Kind::Lookup);
    lookup.key = None;
    assert_eq!(kind_of(&lookup), RefusalKind::LookupWithoutKey);

    let mut no_falsifier = bound_rule(vec![Binding::Always]);
    no_falsifier.falsifier = None;
    assert_eq!(kind_of(&no_falsifier), RefusalKind::RuleOrOrientationWithoutFalsifier);

    let cases = [
        (target(TargetKind::Path, "  "), RefusalKind::TargetEmptyValue),
        (target(TargetKind::Path, "*.rs"), RefusalKind::TargetGlobWildcard),
        (target(TargetKind::Path, ".."), RefusalKind::TargetDotOrDotdot),
        (target(TargetKind::Path, "main"), RefusalKind::TargetBareRoleName),
        (target(TargetKind::Host, "localhost"), RefusalKind::TargetBareHostName),
        (target(TargetKind::Route, "/"), RefusalKind::TargetRootRoute),
    ];
    for (binding, expected) in cases {
        assert_eq!(kind_of(&bound_rule(vec![binding.clone()])), expected, "{binding:?}");
    }

    let mut weighted = bound_rule(vec![target(TargetKind::Project, "test-project")]);
    weighted.severity = Some(Severity::Costly);
    assert_eq!(kind_of(&weighted), RefusalKind::WeightedItemBoundOnlyToAProject);

    let mut note_with_check = bound_rule(vec![target(TargetKind::Command, "git push")]);
    note_with_check.tags = vec![crate::store::TEETH_NOTE_TAG.to_string()];
    note_with_check.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    note_with_check.text = "never use --force".to_string();
    assert_eq!(kind_of(&note_with_check), RefusalKind::NoteCarriesACheck);

    let mut unnamed = bound_rule(vec![target(TargetKind::Command, "git push")]);
    unnamed.check = Some(Check::Forbidden { literals: vec!["zqxj-never-typed".to_string()] });
    assert_eq!(kind_of(&unnamed), RefusalKind::CheckLiteralNotNamedInText);
}

/// Several problems in one item are one refusal, counted under the first ground in `RefusalKind`
/// order; none of them is lost to the count.
#[test]
fn a_refusal_with_several_problems_carries_the_first_ground() {
    let mut item = base(Kind::Rule);
    item.bindings.clear();
    item.falsifier = None;
    let refusal = declare(&item).expect_err("two problems");
    assert!(refusal.problem.contains("2 problems"), "{}", refusal.problem);
    assert_eq!(refusal.kind, RefusalKind::RuleWithNoBinding);
}

/// The kind does not depend on the words: the same refusal with its sentences replaced is still
/// counted under the same label.
#[test]
fn rewording_a_refusal_does_not_change_its_label() {
    let mut item = bound_rule(vec![Binding::Always]);
    item.falsifier = None;
    let refusal = declare(&item).expect_err("no falsifier");
    let reworded = Refusal { problem: "an entirely different sentence".to_string(), fix: "and a different fix".to_string(), ..refusal.clone() };
    assert_eq!(reworded.kind.label(), refusal.kind.label());
    assert_eq!(refusal.kind.label(), "rule_or_orientation_without_falsifier");
}
