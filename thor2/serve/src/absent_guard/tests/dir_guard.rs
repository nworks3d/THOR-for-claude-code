use super::*;

/// The set-form counterpart to `dir_item_with_check` above, mirroring how
/// `item_with_absent_all_check` mirrors `item_with_check` for the
/// `Path`-anchored half.
pub(super) fn dir_item_with_absent_all_check(id: &str, dir_path: &str, literals: &[&str]) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep everything under this directory clean"),
            bindings: vec![Binding::Target { kind: TargetKind::Dir, value: dir_path.to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::AbsentAll {
                path: dir_path.to_string(),
                literals: literals.iter().map(|s| s.to_string()).collect(),
            }),
        },
    }
}

/// Why: - the bug report's own reproduction: a
/// content rule bound to a DIRECTORY never fired for a file directly
/// inside it, because the file was only ever offered to `find_violation`
/// as a `Path` target and a `Dir` binding can never match a `Path`-kind
/// input through `rank::target_matches` (kind equality is required
/// there) - see this module's own top-of-file doc comment.
/// `path_is_or_contains` is what proves containment instead.
#[test]
fn a_dir_anchored_content_rule_blocks_a_file_directly_inside_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items = vec![dir_item_with_check("d1", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word right here";

    let reason = find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path()))
        .expect("must block");
    assert!(reason.starts_with("[THOR]"), "{reason}");
    assert!(reason.contains("d1"), "must name the rule id: {reason}");
    assert!(reason.contains("forbidden"), "must quote the offending fragment: {reason}");
}

/// The same, at depth: containment must hold no matter how many path
/// segments separate the file from the directory that protects it.
#[test]
fn a_dir_anchored_content_rule_blocks_a_file_several_levels_deep() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items = vec![dir_item_with_check("d2", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word";

    let reason =
        find_dir_content_violation(&items, "thor2/serve/src/absent_guard.rs", content, Some(dir.path()))
            .expect("must block");
    assert!(reason.contains("d2"), "{reason}");
}

/// Why: (the false-positive half): a directory that
/// only shares a text PREFIX with the protected one must never count as
/// contained - pins the same trailing-`/` guard in `path_is_or_contains`
/// the location guard's own
/// `a_directory_that_only_shares_a_text_prefix_does_not_count_as_containing`
/// test already pins, proven again here for this guard's new consumer of
/// that function.
#[test]
fn a_sibling_directory_that_only_shares_a_text_prefix_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    std::fs::create_dir(dir.path().join("thor2-copy")).unwrap();
    let items = vec![dir_item_with_check("d3", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word";

    assert_eq!(
        find_dir_content_violation(&items, "thor2-copy/probe-scratch.md", content, Some(dir.path())),
        None
    );
}

/// Why: (requirement 3, "unchanged"): adding
/// `Dir`-anchor support must never change how a `Path`-anchored content
/// rule behaves. `find_violation` itself is untouched by this change
/// (see this module's own top-of-file doc comment); this proves the NEW
/// function has no opinion on a `Path`-bound item either - `dir_binding`
/// only ever extracts a `Dir` binding, so a `Path`-bound item is
/// invisible to it, exactly as an `Always`- or `Moment`-bound one would
/// be.
#[test]
fn a_path_anchored_item_is_invisible_to_the_dir_anchored_function() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let path_item = LiveItem {
        id: "p1".to_string(),
        item: Item {
            id: "p1".to_string(),
            kind: Kind::Rule,
            text: "p1: keep this file clean".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("p1 turns out not to matter".to_string()),
            check: Some(Check::Absent { path: "NOTES.md".to_string(), literal: "forbidden".to_string() }),
        },
    };
    let content = "this text contains the forbidden word";

    assert_eq!(find_dir_content_violation(&[path_item], "NOTES.md", content, Some(dir.path())), None);
}

/// Why: (requirement 5, currency): a `Dir`-anchored
/// rule whose protected directory has since been deleted or renamed must
/// never block - the same currency guarantee
/// `a_rule_whose_anchored_path_no_longer_exists_never_blocks` already
/// proves for the `Path`-anchored case - and the silence must still be
/// recorded, mirroring
/// `a_failing_currency_check_on_a_matching_content_rule_is_recorded_and_still_allows`.
#[test]
fn a_dir_anchored_rule_whose_directory_no_longer_exists_never_blocks_and_is_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // "thor2" is deliberately never created.
    let items = vec![dir_item_with_check("d4", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word";

    assert_eq!(
        find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path())),
        None,
        "must still allow"
    );

    let findings = stale_in_dir_content(&items, "thor2/probe-scratch.md", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "d4");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert_eq!(findings[0].file, "thor2/probe-scratch.md");
    assert!(findings[0].check.contains("must not contain"), "{}", findings[0].check);
}

/// Defense in depth, mirroring
/// `a_kind_that_can_never_fire_never_blocks_even_with_a_matching_check_and_severity`:
/// a kind that can never fire must never block here either, even with an
/// otherwise-matching `Dir` binding and `Check::Absent` - constructed
/// directly, as if the write gate had never run, because this function's
/// own candidate pool does not go through `rank::select`'s own
/// `eligible` filter to get this for free.
#[test]
fn a_kind_that_can_never_fire_never_blocks_even_with_a_matching_dir_binding_and_check() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let mut item = dir_item_with_check("d5", "thor2", "forbidden");
    item.item.kind = Kind::Lookup;
    item.item.key = Some("d5".to_string());
    let content = "a line carrying the forbidden word";

    assert_eq!(
        find_dir_content_violation(&[item], "thor2/probe-scratch.md", content, Some(dir.path())),
        None
    );
}

/// With no resolvable root, currency (and containment) can never be
/// proven for anything - the same guarantee
/// `no_resolvable_root_means_currency_can_never_be_proven_so_nothing_blocks`
/// proves for the `Path`-anchored content guard, proven again here for
/// its `Dir`-anchored sibling.
#[test]
fn no_resolvable_root_means_the_dir_anchored_function_never_blocks_either() {
    let items = vec![dir_item_with_check("d6", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word";
    assert_eq!(find_dir_content_violation(&items, "thor2/probe-scratch.md", content, None), None);
}
