use super::*;

// ------------------------- block, check_path ITSELF a directory (non-recursive)
//
// A THIRD, distinct anchor shape from `dir_item_with_check` just above:
// there, the DIRECTORY comes from the item's own `Dir` Target binding,
// and containment is deliberately RECURSIVE (see that fixture's own
// tests, "several levels deep"). Here, the check's OWN check_path is the
// directory (see `model::item::Check::Absent`'s own doc comment on the
// two shapes), and containment is deliberately NON-recursive - see
// `file_is_direct_child_of`'s own doc comment for why. THE GAP THIS
// CLOSES: a Klipper fan-speed regression duplicated across
// `calibrate.cfg` and `macros.cfg` in the same directory, which a
// single-file `Absent` could only ever anchor one of and a path-less
// `Forbidden` would have over-refused into unrelated `reference/` and
// `machines/51` mirrors elsewhere in the checkout.

/// A live Rule whose check_path IS itself a directory, bound via a
/// `Path` Target to an UNRELATED placeholder value rather than a `Dir`
/// Target on the same directory - deliberately, so `dir_binding` returns
/// `None` for it and `first_dir_violation`'s own (recursive) arm can
/// never also match here and mask what this NEW, non-recursive arm
/// decides on its own. `location_candidates`, the pool `find_dir_
/// content_violation` is actually called with in production (see this
/// module's own top-of-file doc comment), reaches an item through ANY
/// Path or Dir binding regardless of its value - a `Path` placeholder is
/// therefore exactly as reachable there as a `Dir` one would be.
fn check_path_dir_item(id: &str, check_path_dir: &str, literal: &str) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep every direct file in this directory clean"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "placeholder.txt".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Absent { path: check_path_dir.to_string(), literal: literal.to_string() }),
        },
    }
}

#[test]
fn a_write_to_a_file_directly_inside_the_check_path_directory_carrying_the_literal_is_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("config")).unwrap();
    let items = vec![check_path_dir_item("fan-speed", "config", "fan_speed: 255")];
    let content = "fan_speed: 255 ; regressed";

    let reason = find_dir_content_violation(&items, "config/macros.cfg", content, Some(dir.path()))
        .expect("a direct child of the check_path directory carrying the literal must be blocked");
    assert!(reason.contains("fan-speed"), "must name the rule id: {reason}");
    assert!(reason.contains("fan_speed: 255"), "must quote the offending fragment: {reason}");
}

#[test]
fn a_write_to_a_file_outside_the_check_path_directory_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("config")).unwrap();
    std::fs::create_dir(dir.path().join("other")).unwrap();
    let items = vec![check_path_dir_item("fan-speed", "config", "fan_speed: 255")];
    let content = "fan_speed: 255 ; regressed";

    assert_eq!(
        find_dir_content_violation(&items, "other/macros.cfg", content, Some(dir.path())),
        None,
        "a file outside the named directory must never be blocked"
    );
}

#[test]
fn a_write_to_a_file_in_a_subdirectory_of_the_check_path_directory_is_not_blocked() {
    // Why: a recursive reading would reach into a
    // vendored dependency, a build output, or an archived backup nested
    // underneath the named directory - see `file_is_direct_child_of`'s
    // own doc comment. Deliberately the OPPOSITE assertion from
    // `a_dir_anchored_content_rule_blocks_a_file_several_levels_deep`
    // above, because this is a different anchor shape with a
    // deliberately different (non-recursive) reach.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("config")).unwrap();
    std::fs::create_dir(dir.path().join("config").join("archive")).unwrap();
    let items = vec![check_path_dir_item("fan-speed", "config", "fan_speed: 255")];
    let content = "fan_speed: 255 ; regressed";

    assert_eq!(
        find_dir_content_violation(&items, "config/archive/old-macros.cfg", content, Some(dir.path())),
        None,
        "a file nested in a subdirectory must never be reached - non-recursive by design"
    );
}

#[test]
fn a_check_path_naming_an_ordinary_file_is_untouched_by_the_new_directory_arm() {
    // Regression: the classic single-file shape must keep working
    // exactly as it always did once `find_dir_content_violation` also
    // consults `first_check_path_dir_violation` - mirrors `a_path_
    // anchored_item_is_invisible_to_the_dir_anchored_function` above,
    // proven again here against the NEW arm specifically.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let items = vec![check_path_dir_item("r1", "NOTES.md", "forbidden")];
    let content = "this text contains the forbidden word";
    assert_eq!(find_dir_content_violation(&items, "NOTES.md", content, Some(dir.path())), None);
}

#[test]
fn a_check_path_directory_that_does_not_exist_never_blocks() {
    // Currency first, same as every other arm: an anchor that cannot
    // resolve proves nothing, so it must never block - mirrors
    // `a_dir_anchored_rule_whose_directory_no_longer_exists_never_blocks_
    // and_is_recorded_as_stale` above for this arm's own anchor shape.
    let dir = tempfile::tempdir().unwrap();
    // "config" is deliberately never created.
    let items = vec![check_path_dir_item("fan-speed", "config", "fan_speed: 255")];
    let content = "fan_speed: 255 ; regressed";
    assert_eq!(find_dir_content_violation(&items, "config/macros.cfg", content, Some(dir.path())), None);
}

#[test]
fn an_absent_all_check_path_directory_blocks_a_direct_file_carrying_any_literal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    let items = vec![LiveItem {
        id: "typography".to_string(),
        item: Item {
            id: "typography".to_string(),
            kind: Kind::Rule,
            text: "typography: no stray punctuation in this directory".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "placeholder.txt".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("typography turns out not to matter".to_string()),
            check: Some(Check::AbsentAll {
                path: "docs".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string()],
            }),
        },
    }];
    let content = "an em dash \u{2014} sneaks in here";

    let reason = find_dir_content_violation(&items, "docs/STYLE.md", content, Some(dir.path()))
        .expect("must block");
    assert!(reason.contains("typography"), "{reason}");
}

// ------------------- text that must remain, check_path ITSELF a directory
//
// `find_missing_required`'s own mirror of the section just above, for
// `Check::Contains`. THE SUBTLETY THIS GETS RIGHT: the directory's
// aggregate answer ("does ANY direct file hold the literal") is the
// wrong question for a SINGLE write - see `find_missing_required`'s own
// doc comment. A sibling file that never carried the literal must never
// be blamed for a DIFFERENT file's text disappearing.

/// A live Rule whose `Check::Contains` check_path IS itself a directory,
/// bound the same deliberately-unrelated way `check_path_dir_item` above
/// is, for the identical reason.
fn check_path_dir_item_requiring(id: &str, check_path_dir: &str, literal: &str) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep this literal somewhere in the directory"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "placeholder.txt".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Contains { path: check_path_dir.to_string(), literal: literal.to_string() }),
        },
    }
}

#[test]
fn dropping_the_required_literal_from_a_direct_file_that_currently_holds_it_is_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs").join("LICENSE"), "Licensed under GPLv3\n").unwrap();
    let items = vec![check_path_dir_item_requiring("license", "docs", "GPLv3")];

    let reason = find_missing_required(&items, "docs/LICENSE", "Licensed under MIT now", Some(dir.path()))
        .expect("dropping the literal from the file that currently holds it must block");
    assert!(reason.contains("license"), "{reason}");
    assert!(reason.contains("GPLv3"), "must name what went missing: {reason}");
}

#[test]
fn a_sibling_file_that_never_held_the_required_literal_is_never_blocked_for_lacking_it() {
    // Why: the directory's own aggregate
    // answer (does ANY direct file hold the literal) must never leak
    // into the decision for a DIFFERENT, unrelated file that never
    // carried it - see this section's own banner comment.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs").join("LICENSE"), "Licensed under GPLv3\n").unwrap();
    std::fs::write(dir.path().join("docs").join("README.md"), "# just a readme\n").unwrap();
    let items = vec![check_path_dir_item_requiring("license", "docs", "GPLv3")];

    assert_eq!(
        find_missing_required(&items, "docs/README.md", "# still just a readme, no license text here", Some(dir.path())),
        None,
        "README.md never carried the literal, so it must never be blamed for lacking it"
    );
}

#[test]
fn a_write_that_keeps_the_required_literal_in_a_directory_scoped_file_passes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs").join("LICENSE"), "Licensed under GPLv3\n").unwrap();
    let items = vec![check_path_dir_item_requiring("license", "docs", "GPLv3")];

    assert!(find_missing_required(
        &items,
        "docs/LICENSE",
        "Licensed under GPLv3, reformatted but still here",
        Some(dir.path())
    )
    .is_none());
}

#[test]
fn a_file_in_a_subdirectory_is_not_consulted_for_the_required_literal_either() {
    // Non-recursive, mirroring `a_write_to_a_file_in_a_subdirectory_of_
    // the_check_path_directory_is_not_blocked` above for this arm.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::create_dir(dir.path().join("docs").join("archive")).unwrap();
    std::fs::write(dir.path().join("docs").join("archive").join("OLD-LICENSE"), "Licensed under GPLv3\n")
        .unwrap();
    let items = vec![check_path_dir_item_requiring("license", "docs", "GPLv3")];

    assert_eq!(
        find_missing_required(&items, "docs/archive/OLD-LICENSE", "no license text here anymore", Some(dir.path())),
        None,
        "a nested file must never be consulted - non-recursive by design"
    );
}

// ------------------------------------------- block, AbsentAll (set form), dir-anchored
//
// The `Dir`-anchored mirror of the "block, AbsentAll (set form)" section
// above, over `dir_item_with_absent_all_check` - same three positions
// (first/middle/last) plus the all-absent negative, proven again here
// for `find_dir_content_violation` since it never shares an
// implementation with `find_violation` beyond the common
// `absent_literals`/`first_present_literal` helpers.

/// Why: a `Dir`-anchored set-carrying rule never
/// blocks at all, or blocks but reports the wrong literal when the FIRST
/// one in the list is the one actually present.
#[test]
fn a_dir_anchored_set_carrying_rule_blocks_on_the_first_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items =
        vec![dir_item_with_absent_all_check("d10", "thor2", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-one right here";

    let reason = find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path()))
        .expect("must block");
    assert!(reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// The middle position, `Dir`-anchored: catches an implementation that
/// only ever checks the first or the last literal.
#[test]
fn a_dir_anchored_set_carrying_rule_blocks_on_a_middle_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items =
        vec![dir_item_with_absent_all_check("d11", "thor2", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-two right here";

    let reason = find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path()))
        .expect("must block");
    assert!(reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// Why: a naive `Dir`-anchored implementation that
/// only ever checks the FIRST literal would miss a violation sitting in
/// the last position.
#[test]
fn a_dir_anchored_set_carrying_rule_blocks_on_the_last_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items =
        vec![dir_item_with_absent_all_check("d12", "thor2", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-three right here";

    let reason = find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path()))
        .expect("must block");
    assert!(reason.contains("forbidden-three"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
}

/// Why: a `Dir`-anchored set-carrying rule blocks
/// even though NONE of its literals is actually present.
#[test]
fn a_dir_anchored_set_carrying_rule_whose_literals_are_all_absent_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items = vec![dir_item_with_absent_all_check("d13", "thor2", &["forbidden-one", "forbidden-two"])];
    let content = "this text carries none of the forbidden words";

    assert_eq!(find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path())), None);
}

/// The set-form counterpart to
/// `a_dir_anchored_rule_whose_directory_no_longer_exists_never_blocks_
/// and_is_recorded_as_stale`: a `Dir`-anchored set-carrying rule whose
/// check cannot prove its own currency must never block, and the silence
/// must still be recorded.
#[test]
fn a_dir_anchored_set_carrying_rule_whose_check_cannot_run_does_not_block_and_is_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // "thor2" is deliberately never created.
    let items = vec![dir_item_with_absent_all_check("d14", "thor2", &["forbidden-one", "forbidden-two"])];
    let content = "this text carries forbidden-one";

    assert_eq!(
        find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path())),
        None,
        "must still allow"
    );

    let findings = stale_in_dir_content(&items, "thor2/probe-scratch.md", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "d14");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert!(findings[0].check.contains("must contain none of"), "{}", findings[0].check);
}
