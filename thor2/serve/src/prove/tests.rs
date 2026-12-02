use super::*;
use model::item::{Kind, Severity};

fn rule(text: &str, bindings: Vec<Binding>, check: Option<Check>) -> Item {
    Item {
        id: "r1".to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it turns out to be safe".to_string()),
        check,
    }
}

fn cmd(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn path(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Path, value: value.to_string() }
}

// --------------------------------------------------------------- Forbidden

#[test]
fn a_command_rule_whose_literal_really_appears_is_proven_by_being_refused() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match prove("r1", &item, None) {
        Proof::Fires(attempt) => assert!(attempt.contains("--force"), "{attempt}"),
        other => panic!("a literal that appears verbatim in the command must be refused: {other:?}"),
    }
}

/// THE LIMIT, kept as a test so nobody re-reads this module and believes
/// it does more than it does. A literal with a typo in it is wired exactly
/// as well as a correct one, so it passes here. It has to: the attempt is
/// built from the literal. Only somebody who knows the real command can
/// see that "--froce" guards nothing, and pretending otherwise would be
/// the cover-you-believe-in defect this module exists to prevent, moved
/// one level up.
#[test]
fn a_typo_in_the_literal_still_passes_and_that_is_the_honest_limit() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--froce".to_string()] }),
    );
    assert!(
        matches!(prove("r1", &item, None), Proof::Fires(_)),
        "reach is all this proves; spelling is not something it can know"
    );
}

/// The shape that looks strongest and can never fire: a forbidden check on
/// a binding the guard has no way to reach through.
#[test]
fn a_forbidden_check_on_a_moment_can_never_fire_and_says_so() {
    let item = rule(
        "never force-push with --force",
        vec![Binding::Moment(intent::Action::Push)],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    assert!(matches!(prove("r1", &item, None), Proof::NotProvable(_)));
}

#[test]
fn a_rule_with_no_check_is_reported_as_nothing_to_try_never_as_working() {
    let item = rule("ask first", vec![Binding::Always], None);
    assert!(matches!(prove("r1", &item, None), Proof::NotProvable(_)));
}

/// A file-reading check that is not one of the four refusing kinds
/// (`Contains`) is not silently blessed. It needs a working copy, and
/// saying so is the honest answer.
#[test]
fn a_contains_check_is_reported_unproven_rather_than_assumed_good() {
    let item = rule(
        "NOTES.md must keep its header",
        vec![Binding::Always],
        Some(Check::Contains { path: "NOTES.md".to_string(), literal: "TODO".to_string() }),
    );
    assert!(matches!(prove("r1", &item, None), Proof::NotProvable(_)));
}

// --------------------------------------------------------- Absent/AbsentAll

#[test]
fn an_absent_check_whose_own_path_binding_matches_is_proven_by_being_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "hello").unwrap();
    let item = rule(
        "keep TODO out of README",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match prove("r1", &item, Some(dir.path())) {
        Proof::Fires(attempt) => {
            assert!(attempt.contains("TODO") && attempt.contains("README.md"), "{attempt}")
        }
        other => panic!("a path binding equal to the check's own path must be refused: {other:?}"),
    }
}

/// THE "WRONG ANCHOR" SHAPE: the file is there, but nothing about this
/// item's own binding reaches a write to it - a rule anchored somewhere
/// else entirely, whose check_path just happens to be a real file. This
/// is `Silent`, never `AnchorMissing`: the check COULD be run (the path
/// resolves), it simply never fires for this item.
#[test]
fn an_absent_check_whose_own_binding_never_reaches_its_own_path_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "hello").unwrap();
    let item = rule(
        "keep TODO out of README",
        vec![path("other.txt")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match prove("r1", &item, Some(dir.path())) {
        Proof::Silent(attempt) => assert!(attempt.contains("README.md"), "{attempt}"),
        other => panic!("a binding that never reaches the check's own path must be silent: {other:?}"),
    }
}

/// THE OTHER SHAPE, and the task's own distinction: a check_path that
/// does not currently exist can never even be TRIED, whatever the
/// binding says - `AnchorMissing`, never `Silent`.
#[test]
fn an_absent_check_whose_own_path_does_not_currently_exist_is_reported_as_anchor_missing_not_silent() {
    let dir = tempfile::tempdir().unwrap();
    // README.md is deliberately never created in this checkout.
    let item = rule(
        "keep TODO out of README",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match prove("r1", &item, Some(dir.path())) {
        Proof::AnchorMissing(p) => assert_eq!(p, "README.md"),
        other => panic!("a path that does not resolve must be AnchorMissing, not Silent or Fires: {other:?}"),
    }
}

#[test]
fn an_absent_check_with_no_root_resolved_is_not_provable() {
    let item = rule(
        "keep TODO out of README",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    assert!(matches!(prove("r1", &item, None), Proof::NotProvable(_)));
}

/// `AbsentAll` is tried through the identical path as `Absent` - one loop,
/// never a second implementation - proven here by exercising the SET
/// form and confirming its first literal is what gets tried.
#[test]
fn an_absent_all_check_is_tried_the_same_way_as_absent_using_its_first_literal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), "hello").unwrap();
    let item = rule(
        "docs/STYLE.md keeps no stray TODO or FIXME",
        vec![path("STYLE.md")],
        Some(Check::AbsentAll { path: "STYLE.md".to_string(), literals: vec!["TODO".to_string(), "FIXME".to_string()] }),
    );
    match prove("r1", &item, Some(dir.path())) {
        Proof::Fires(attempt) => assert!(attempt.contains("TODO"), "the FIRST literal is what gets tried: {attempt}"),
        other => panic!("{other:?}"),
    }
}

/// A `Dir`-bound item reaches its own check_path through
/// `find_dir_content_violation`, never `find_violation` (which
/// structurally cannot see a `Dir` binding at all) - proven here so this
/// module's own reuse of BOTH guard arms is exercised, not just the
/// `Path`-bound one every other Absent/AbsentAll test above already
/// covers.
#[test]
fn an_absent_check_reached_only_through_a_dir_binding_is_still_proven() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs").join("STYLE.md"), "hello").unwrap();
    let item = rule(
        "docs keeps no stray TODO",
        vec![Binding::Target { kind: TargetKind::Dir, value: "docs".to_string() }],
        Some(Check::Absent { path: "docs/STYLE.md".to_string(), literal: "TODO".to_string() }),
    );
    match prove("r1", &item, Some(dir.path())) {
        Proof::Fires(attempt) => assert!(attempt.contains("TODO"), "{attempt}"),
        other => panic!("a Dir binding containing the check's own path must be refused: {other:?}"),
    }
}

// --------------------------------------------------------------- Requires

#[test]
fn a_requires_check_whose_own_command_binding_is_present_is_proven_by_being_refused() {
    let item = rule(
        "a deploy names its target",
        vec![cmd("deploy")],
        Some(Check::Requires { when: "deploy".to_string(), required: vec!["--staging".to_string(), "--production".to_string()], exempt: Vec::new() }),
    );
    match prove("r1", &item, None) {
        Proof::Fires(attempt) => assert_eq!(attempt, "deploy"),
        other => panic!("a requires check with a real command binding must be refused by the empty-content attempt: {other:?}"),
    }
}

/// Defensive, not reachable through the gate (ground 23/1 already force
/// a Requires check onto at least one Command binding at write time) -
/// this module never assumes a caller it cannot see could not hand it
/// this shape directly.
#[test]
fn a_requires_check_with_no_command_binding_at_all_is_not_provable() {
    let item = rule(
        "a deploy names its target",
        vec![Binding::Always],
        Some(Check::Requires { when: "deploy".to_string(), required: vec!["--staging".to_string()], exempt: Vec::new() }),
    );
    assert!(matches!(prove("r1", &item, None), Proof::NotProvable(_)));
}

// ------------------------------------------------------------- teeth_box

#[test]
fn a_light_item_with_no_check_is_not_applicable() {
    let mut item = rule("just a note", vec![Binding::Always], None);
    item.severity = None;
    assert_eq!(teeth_box("r1", &item, None, &Reality::default()), TeethBox::NotApplicable);
}

#[test]
fn a_light_item_with_a_contains_check_is_not_applicable() {
    let mut item = rule(
        "NOTES.md keeps its header",
        vec![Binding::Always],
        Some(Check::Contains { path: "NOTES.md".to_string(), literal: "TODO".to_string() }),
    );
    item.severity = Some(Severity::HouseStyle);
    assert_eq!(teeth_box("r1", &item, None, &Reality::default()), TeethBox::NotApplicable);
}

#[test]
fn a_heavy_item_with_no_check_lands_in_the_informing_box_with_nothing_tried() {
    let item = rule("ask before pushing to main", vec![Binding::Always], None);
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::Informing { tried: None, note } => assert!(note.contains("nothing to try"), "{note}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_light_item_with_a_reachable_forbidden_check_is_still_tried_and_comes_back_wired() {
    // A refusing-kind check applies regardless of severity - the second,
    // independent half of the applicability rule. With nothing on record
    // it is wired, never proven (see "against reality").
    let mut item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    item.severity = Some(Severity::HouseStyle);
    assert!(matches!(teeth_box("r1", &item, None, &Reality::default()), TeethBox::Wired { .. }));
}

#[test]
fn a_forbidden_check_reaching_neither_always_nor_command_still_keeps_the_old_refusal() {
    let item = rule(
        "never force-push with --force",
        vec![Binding::Moment(intent::Action::Push)],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::KeepRefusing(msg) => assert!(msg.starts_with("REFUSED:"), "{msg}"),
        other => panic!("the one preserved refusal must still fire: {other:?}"),
    }
}

#[test]
fn a_toothless_check_lands_in_the_informing_box_with_what_was_tried_and_a_correction() {
    // Forbidden can never genuinely be Silent here once reach exists -
    // the attempt is BUILT from the literal (see `a_typo_in_the_literal_
    // still_passes_and_that_is_the_honest_limit` above), so it always
    // fires. `Absent`'s own reach question (does this item's OWN binding
    // actually get it SELECTED for a write to its own check_path) is the
    // one this module can genuinely answer "no" to - a "wrong anchor" in
    // the task's own words - which is exactly what this test exercises.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "hello").unwrap();
    let item = rule(
        "keep TODO out of README",
        vec![path("other.txt")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match teeth_box("r1", &item, Some(dir.path()), &Reality::default()) {
        TeethBox::Informing { tried: Some(tried), note } => {
            assert!(tried.contains("TODO") && tried.contains("README.md"), "{tried}");
            assert!(note.contains("tried:"), "{note}");
            assert!(note.contains("README.md"), "the correction must name the anchor to fix: {note}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_anchor_missing_check_lands_in_the_informing_box_and_says_so_distinctly() {
    let dir = tempfile::tempdir().unwrap();
    let item = rule(
        "keep TODO out of README",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match teeth_box("r1", &item, Some(dir.path()), &Reality::default()) {
        TeethBox::Informing { tried: None, note } => {
            assert!(note.contains("does not currently exist"), "{note}");
        }
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------- two-sided teeth_box

#[test]
fn collapsed_literal_finds_a_literal_sitting_inside_its_own_anchor() {
    assert_eq!(
        collapsed_literal("git push --force", &["--force".to_string()]),
        Some("--force")
    );
    assert_eq!(collapsed_literal("git push", &["--force".to_string()]), None);
    // An empty literal is never treated as "collapsed" - trivially
    // matches everything, which would call every anchor collapsed for
    // nothing. It is caught downstream instead, as a genuine
    // `RefusesLegitimateUse` (see the pathological tests below).
    assert_eq!(collapsed_literal("git push", &[String::new()]), None);
}

#[test]
fn the_clean_form_of_a_reachable_command_rule_is_silent_because_it_carries_no_literal() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match prove_clean("r1", &item, None) {
        Proof::Silent(attempt) => assert_eq!(attempt, "git push"),
        other => panic!("a literal-free anchor must never be refused: {other:?}"),
    }
}

/// THE PRIMARY CLAIM, end to end: a command rule is proven only once
/// BOTH sides are shown, and the receipt (`teeth_box`'s own `forbidden_
/// tried`/`clean_tried` pair) carries both, never just the one side that
/// is never the whole story.
#[test]
fn a_wired_guard_carries_both_the_forbidden_and_the_clean_attempt() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::Wired { forbidden_tried, clean_tried, .. } => {
            assert!(forbidden_tried.contains("--force"), "{forbidden_tried}");
            assert_eq!(clean_tried, "git push", "the clean form is the anchor alone, nothing appended: {clean_tried}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_absent_wired_guard_carries_both_the_forbidden_and_the_clean_attempt() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "hello").unwrap();
    let item = rule(
        "keep TODO out of README",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() }),
    );
    match teeth_box("r1", &item, Some(dir.path()), &Reality::default()) {
        TeethBox::Wired { forbidden_tried, clean_tried, .. } => {
            assert!(forbidden_tried.contains("TODO"), "{forbidden_tried}");
            assert!(clean_tried.contains("README.md") && !clean_tried.contains("TODO"), "{clean_tried}");
        }
        other => panic!("{other:?}"),
    }
}

/// `Requires` is proven both ways too, with the polarity this file's own
/// top-of-file doc comment names: the forgotten form (no answer) refuses,
/// the satisfied form (one acceptable answer present) does not.
#[test]
fn a_requires_check_is_wired_both_ways_forgotten_refuses_satisfied_passes() {
    let item = rule(
        "a deploy names its target",
        vec![cmd("deploy")],
        Some(Check::Requires { when: "deploy".to_string(), required: vec!["--staging".to_string(), "--production".to_string()], exempt: Vec::new() }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::Wired { forbidden_tried, clean_tried, .. } => {
            assert_eq!(forbidden_tried, "deploy");
            assert!(clean_tried.contains("deploy") && clean_tried.contains("--staging"), "{clean_tried}");
        }
        other => panic!("{other:?}"),
    }
}

/// An INNER trigger is tried as the binding carrying the
/// trigger: without an answer it refuses, with one it passes, and the bare
/// binding - any other call on it - passes too.
#[test]
fn an_inner_trigger_is_tried_inside_its_binding_and_leaves_the_bare_binding_alone() {
    let item = rule(
        "a dev compose over ssh names its compose file",
        vec![cmd("ssh")],
        Some(Check::Requires { when: "-p acme-dev".to_string(), required: vec!["-f docker-compose.dev.yml".to_string()], exempt: Vec::new() }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::Wired { forbidden_tried, clean_tried, .. } => {
            assert_eq!(forbidden_tried, "ssh -p acme-dev");
            assert!(clean_tried.contains("docker-compose.dev.yml"), "{clean_tried}");
        }
        other => panic!("{other:?}"),
    }
}

/// THE COLLAPSED CASE, as a worked example: an anchor that
/// already carries its own forbidden fragment leaves no literal-free
/// form to test as legitimate use, so this is neither proven nor
/// silently informing - its own distinct box.
#[test]
fn an_anchor_that_already_contains_its_own_literal_is_the_collapsed_case_not_proven() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push --force")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::AnchorCollapsed { anchor, literal, note } => {
            assert_eq!(anchor, "git push --force");
            assert_eq!(literal, "--force");
            assert!(note.contains("no literal-free form"), "{note}");
        }
        other => panic!("a literal sitting inside its own anchor must collapse, never prove: {other:?}"),
    }
}

#[test]
fn an_absent_check_whose_path_already_names_its_own_literal_is_the_collapsed_case() {
    let item = rule(
        "keep TODO out of TODO.md",
        vec![path("TODO.md")],
        Some(Check::Absent { path: "TODO.md".to_string(), literal: "TODO".to_string() }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::AnchorCollapsed { anchor, literal, .. } => {
            assert_eq!(anchor, "TODO.md");
            assert_eq!(literal, "TODO");
        }
        other => panic!("{other:?}"),
    }
}

/// THE THIRD OUTCOME. A deliberately pathological construction: the
/// write gate itself already refuses an empty literal (`gate::
/// check_check`), so a live item can never actually carry one - but this
/// module never trusts a caller it cannot see (see `Proof::NotProvable`'s
/// own doc comment on every other defensive check in this file), and an
/// empty literal is "contained" in absolutely everything, including the
/// bare anchor with nothing appended. This is the one shape that can
/// prove this outcome at all: every OTHER literal this module can build
/// either collapses into its own anchor (caught first, above) or leaves
/// a genuinely literal-free clean form the real guard cannot refuse (see
/// this file's own top-of-file doc comment) - confirmed by reading
/// `absent_guard`'s own matching functions, which are pure substring
/// checks with no other source of a false refusal.
#[test]
fn an_empty_literal_refuses_its_own_clean_form_too_and_is_never_proven() {
    let item = rule(
        "pathological: an empty literal blocks everything",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec![String::new()] }),
    );
    match teeth_box("r1", &item, None, &Reality::default()) {
        TeethBox::RefusesLegitimateUse { forbidden_tried, clean_tried, note } => {
            assert!(forbidden_tried.contains("git push"), "{forbidden_tried}");
            assert_eq!(clean_tried, "git push");
            assert!(note.contains("ordinary, legitimate use"), "{note}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_absent_check_with_an_empty_literal_refuses_its_own_clean_form_too() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "hello").unwrap();
    let item = rule(
        "pathological: an empty literal blocks everything",
        vec![path("README.md")],
        Some(Check::Absent { path: "README.md".to_string(), literal: String::new() }),
    );
    match teeth_box("r1", &item, Some(dir.path()), &Reality::default()) {
        TeethBox::RefusesLegitimateUse { forbidden_tried, clean_tried, .. } => {
            assert!(forbidden_tried.contains("README.md"), "{forbidden_tried}");
            assert!(clean_tried.contains("README.md"), "{clean_tried}");
        }
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------- against reality

fn on_record(refusals: &[(i64, &str)], check_since: i64) -> Reality {
    Reality { refusals: refusals.iter().map(|(s, t)| (*s, t.to_string())).collect(), check_since }
}

/// THE ATTACK THIS CLOSES, measured on a copy of a real store: a literal
/// no command will ever carry came back a proven guard, because the
/// attempt was built from it. Now it is wired at most.
#[test]
fn an_invented_literal_with_nothing_on_record_is_never_proven() {
    let item = rule(
        "never repartition the data disk without a fresh backup",
        vec![cmd("diskpart")],
        Some(Check::Forbidden { literals: vec!["zqxj-never-typed".to_string()] }),
    );
    match teeth_box("r1", &item, None, &on_record(&[], 5)) {
        TeethBox::Wired { note, .. } => assert!(note.contains("never that the literal is the mistake"), "{note}"),
        other => panic!("an invented literal must never come back proven: {other:?}"),
    }
}

#[test]
fn a_real_refusal_the_current_check_still_makes_proves_the_guard() {
    let item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    match teeth_box("r1", &item, None, &on_record(&[(42, "git push --force origin main")], i64::MAX)) {
        TeethBox::ProvenGuard { evidence, forbidden_tried, clean_tried } => {
            assert!(evidence.contains("git push --force origin main") && evidence.contains("42"), "{evidence}");
            assert!(forbidden_tried.is_some() && clean_tried.is_some(), "the synthesised test held too");
        }
        other => panic!("{other:?}"),
    }
}

/// A working check swapped for an invented one keeps none of the old
/// check's record: the old refusal is tried again against the NEW check,
/// which does not refuse it. Measured on a copy of a real store: the Stop
/// hook pushed exactly this swap, to earn a "proven" label.
#[test]
fn a_refusal_earned_by_an_older_literal_never_vouches_for_a_new_one() {
    let item = rule(
        "never run the old importer",
        vec![cmd("thor")],
        Some(Check::Forbidden { literals: vec!["zqxj-invented-import".to_string()] }),
    );
    let old_refusal = on_record(&[(7, "thor import --from old")], i64::MAX);
    assert!(!matches!(teeth_box("r1", &item, None, &old_refusal), TeethBox::ProvenGuard { .. }));
}

/// N12: a call the rule was served on proves nothing, whatever the check
/// would do with it - a hand-fed payload makes served events as easily as
/// a real session. Only an attested refusal is evidence (`reality`).
#[test]
fn a_served_call_the_check_would_refuse_is_never_proof() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    item.tags = vec![];
    model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
    let session = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    for trigger in ["git push origin main", "git push --force origin main", "git push origin topic"] {
        crate::deliver::record_delivery_with_trigger(&mut store, session, session, "hook", "2026-09-26T00:00:00Z", &["r1".to_string()], Some(trigger));
    }
    let r = reality(&store, "r1", item.check.as_ref());
    assert!(r.refusals.is_empty());
    assert!(!matches!(teeth_box("r1", &item, None, &r), TeethBox::ProvenGuard { .. }));
}

/// A file check cannot be tried again against content the log never
/// kept, so a real refusal counts only when it came after the current
/// check was set.
#[test]
fn a_file_check_is_proven_only_by_a_refusal_after_its_check_was_set() {
    let item = rule(
        "the index keeps its header",
        vec![path("files/README.md")],
        Some(Check::Contains { path: "files/README.md".to_string(), literal: "agent zone".to_string() }),
    );
    let after = on_record(&[(30, "files/README.md")], 20);
    assert!(matches!(teeth_box("r1", &item, None, &after), TeethBox::ProvenGuard { .. }));
    let before = on_record(&[(10, "files/README.md")], 20);
    assert!(matches!(teeth_box("r1", &item, None, &before), TeethBox::Informing { .. }));
}

/// A collapsed anchor that refused a real call is a tooth that bit - it is
/// not pushed into being swapped for an invented literal any more.
#[test]
fn a_collapsed_anchor_that_refused_a_real_call_is_proven() {
    let item = rule(
        "never run the old importer",
        vec![cmd("thor import")],
        Some(Check::Forbidden { literals: vec!["thor import".to_string()] }),
    );
    match teeth_box("r1", &item, None, &on_record(&[(5, "thor import --from old")], i64::MAX)) {
        TeethBox::ProvenGuard { evidence, .. } => assert!(evidence.contains("contains its own literal"), "{evidence}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(teeth_box("r1", &item, None, &Reality::default()), TeethBox::AnchorCollapsed { .. }));
}

#[test]
fn a_requires_refusal_on_record_proves_the_requires_check() {
    let item = rule(
        "a deploy names its target",
        vec![cmd("deploy")],
        Some(Check::Requires { when: "deploy".to_string(), required: vec!["--staging".to_string()], exempt: Vec::new() }),
    );
    assert!(matches!(teeth_box("r1", &item, None, &on_record(&[(9, "deploy now")], i64::MAX)), TeethBox::ProvenGuard { .. }));
}

/// `reality` itself, against a real log: the seq from which the check
/// being judged has stood (`i64::MAX` for a check the log does not hold),
/// and only ATTESTED refusals (`serve::attest::is_attested_refusal`): a
/// hook refusal with no recorded verification is not one, the same
/// refusal verified from its session's transcript is.
#[test]
fn reality_reads_the_log_and_dates_the_current_check() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut item = rule(
        "never force-push with --force",
        vec![cmd("git push")],
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    );
    // No reason tag beside the check: the write gate refuses a check that
    // refuses and "nothing can catch this" introduced together.
    item.tags = vec![];
    let created = model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
    crate::deliver::record_delivery_with_trigger(&mut store, "s", "l", "hook", "2026-09-26T00:00:00Z", &["r1".to_string()], Some("git push origin main"));
    crate::deliver::record_gate_outcome(&mut store, &crate::deliver::GateOutcome { session_id: "s", lineage_id: "l", actor: "hook", at: "2026-09-26T00:00:02Z", refused: true, entity_id: "r1", target: "git push --force", tool_use_id: None });
    let r = reality(&store, "r1", item.check.as_ref());
    assert_eq!(r.check_since, created.seq);
    assert!(r.refusals.is_empty(), "an unverified refusal from a non-Claude Code session is no evidence");

    let session = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    let seq = crate::attest::fixture::field_refusal(
        &mut store,
        root.path(),
        session,
        "r1",
        "toolu_R1",
        "Bash",
        serde_json::json!({"command": "git push --force origin main"}),
        "git push --force origin main",
    );
    let r = reality(&store, "r1", item.check.as_ref());
    assert_eq!(r.refusals, vec![(seq, "git push --force origin main".to_string())]);
    assert!(matches!(teeth_box("r1", &item, None, &r), TeethBox::ProvenGuard { .. }));
    let other = Check::Forbidden { literals: vec!["--mirror".to_string()] };
    assert_eq!(reality(&store, "r1", Some(&other)).check_since, i64::MAX, "a check the log does not hold has no date");
}

/// `bitten` reads only attested refusals: a hand-fed one (no transcript
/// line behind it) never makes a rule proven.
#[test]
fn bitten_ignores_non_field_refusals() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut item = rule("never force-push with --force", vec![cmd("git push")], Some(Check::Forbidden { literals: vec!["--force".to_string()] }));
    item.tags = vec![];
    model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
    let session = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    crate::deliver::record_delivery_with_trigger(&mut store, session, session, "hook", "2026-09-26T00:00:00Z", &["r1".to_string()], Some("git push"));
    crate::deliver::record_gate_outcome(&mut store, &crate::deliver::GateOutcome { session_id: session, lineage_id: session, actor: "hook", at: "2026-09-26T00:00:01Z", refused: true, entity_id: "r1", target: "git push --force", tool_use_id: Some("toolu_HAND") });
    // The session has a transcript, but not this call.
    crate::attest::fixture::main_transcript(root.path(), session)
        .let_through("toolu_OTHER", "Bash", &serde_json::json!({"command": "ls"}), "ctx", "ok")
        .write();
    crate::attest::record_refusal_verifications_in(&mut store, session, Some(root.path()));
    let r = reality(&store, "r1", item.check.as_ref());
    assert!(r.refusals.is_empty());
    assert_eq!(bitten("r1", &item, &r), None);
}

/// Git-history evidence for an absent check: found for a literal that
/// really lived in the file, not found for one that never did.
#[test]
fn git_history_evidence_is_found_and_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let hooks = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["config", "core.hooksPath", &hooks.path().to_string_lossy()]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "fixture"]);
    std::fs::write(dir.path().join("README.md"), "hello\nTODO: remove\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-q", "-m", "with the marker"]);
    std::fs::write(dir.path().join("README.md"), "hello\n").unwrap();
    git(&["commit", "-q", "-am", "without it"]);
    assert!(lived_in_history(dir.path(), "README.md", "TODO").is_some());
    assert_eq!(lived_in_history(dir.path(), "README.md", "zqxj-never-typed"), None);
    assert_eq!(lived_in_history(dir.path(), "README.md", ""), None);
}
