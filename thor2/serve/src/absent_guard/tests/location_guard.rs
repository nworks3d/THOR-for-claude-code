use super::*;

// -------------------------------------------------------- location guard

/// A live Rule anchoring `anchor_path` (kind `target_kind`, `Path` or
/// `Dir`), carrying a `Check::PathExists` for that SAME path and
/// `severity: Irreversible` - the minimal shape `location_anchor`
/// requires. Mirrors `item_with_check` above: one literal reused for
/// both the binding value and the check path, never two independently
/// chosen strings.
pub(super) fn location_item(id: &str, target_kind: TargetKind, anchor_path: &str) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: never write here"),
            bindings: vec![Binding::Target { kind: target_kind, value: anchor_path.to_string() }],
            severity: Some(Severity::Irreversible),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out to be safe to touch")),
            check: Some(Check::PathExists { path: anchor_path.to_string() }),
        },
    }
}

/// Why: a write into a file INSIDE a directory a
/// rule protects goes through unblocked, or blocks with a message that
/// does not name both the protected directory and the file that was
/// actually refused.
#[test]
fn a_write_inside_a_protected_directory_is_blocked_and_names_both_paths() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let items = vec![location_item("loc1", TargetKind::Dir, "frozen")];

    let reason = find_location_violation(&items, "frozen/sub/cli.rs", Some(dir.path())).expect("must block");

    assert!(reason.starts_with("[THOR]"), "{reason}");
    assert!(reason.contains("loc1"), "must name the rule id: {reason}");
    assert!(reason.contains("never write here"), "must carry the rule's own text: {reason}");
    assert!(reason.contains("frozen"), "must name the protected path: {reason}");
    assert!(reason.contains("frozen/sub/cli.rs"), "must name the refused file: {reason}");
}

/// Why: the guard blocks a write no protected
/// directory actually contains, either by matching too broadly or by
/// mishandling the containment comparison.
#[test]
fn a_write_outside_the_protected_directory_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let items = vec![location_item("loc1", TargetKind::Dir, "frozen")];

    assert_eq!(find_location_violation(&items, "elsewhere/cli.rs", Some(dir.path())), None);
}

/// A directory named "froze" must never count as containing a write
/// under a DIFFERENT, merely similarly-prefixed directory "frozen-copy" -
/// pins the trailing-`/` guard in `path_is_or_contains` that keeps
/// "contains" from silently degrading into "shares a text prefix with".
#[test]
fn a_directory_that_only_shares_a_text_prefix_does_not_count_as_containing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    std::fs::create_dir(dir.path().join("frozen-copy")).unwrap();
    let items = vec![location_item("loc1a", TargetKind::Dir, "frozen")];

    assert_eq!(find_location_violation(&items, "frozen-copy/cli.rs", Some(dir.path())), None);
}

/// The other half of requirement 1: the protected path can BE the file
/// itself (a `Path` anchor), never only a `Dir` one.
#[test]
fn a_write_to_the_exact_protected_file_is_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secrets.env"), b"x").unwrap();
    let items = vec![location_item("loc2", TargetKind::Path, "secrets.env")];

    let reason = find_location_violation(&items, "secrets.env", Some(dir.path())).expect("must block");
    assert!(reason.contains("secrets.env"));
}

/// Why: severity is what turns a description into a
/// prohibition (see `location_anchor`'s own doc comment) - a rule that
/// merely happens to carry a `PathExists` check must never block when its
/// severity is anything short of `Irreversible`.
#[test]
fn a_pathexists_check_without_irreversible_severity_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let mut item = location_item("loc3", TargetKind::Dir, "frozen");
    item.item.severity = Some(Severity::Costly);

    assert_eq!(find_location_violation(&[item], "frozen/cli.rs", Some(dir.path())), None);
}

/// The other half: `Irreversible` severity alone, with no check at all,
/// must never block either - severity says how bad it would be, the
/// check is what proves the rule is still current, and neither stands in
/// for the other.
#[test]
fn irreversible_severity_without_a_check_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let mut item = location_item("loc4", TargetKind::Dir, "frozen");
    item.item.check = None;

    assert_eq!(find_location_violation(&[item], "frozen/cli.rs", Some(dir.path())), None);
}

/// Why: a check whose OWN path names something
/// other than the item's actual anchor would let a currency proof for
/// one path justify a block on a completely different one.
#[test]
fn a_check_pointing_at_a_different_path_than_the_binding_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    std::fs::write(dir.path().join("unrelated.txt"), b"x").unwrap();
    let mut item = location_item("loc5", TargetKind::Dir, "frozen");
    item.item.check = Some(Check::PathExists { path: "unrelated.txt".to_string() });

    assert_eq!(find_location_violation(&[item], "frozen/cli.rs", Some(dir.path())), None);
}

/// Why: a rule anchored to a directory that has
/// since been deleted or renamed still blocks, on the strength of a
/// currency claim that is no longer provable - the same guarantee
/// `a_rule_whose_anchored_path_no_longer_exists_never_blocks` proves for
/// the content guard, proven again here for the location guard's own
/// (separate) matching path.
#[test]
fn a_rule_whose_protected_path_no_longer_exists_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    // "frozen" is deliberately never created.
    let items = vec![location_item("loc6", TargetKind::Dir, "frozen")];

    assert_eq!(find_location_violation(&items, "frozen/cli.rs", Some(dir.path())), None);
}

/// Defense in depth, mirroring `rank::select`'s own guarantee for the
/// content-guard path (`a_report_can_never_reach_a_gate_even_bypassing_the_write_gate`):
/// a kind that can never fire must never block here either, even if it
/// somehow carries a matching check and severity - constructed directly,
/// as if the write gate (which refuses a check on any such kind, ground
/// 12) had never run, because this guard's own candidate fetch does not
/// run through `rank::select`'s own `eligible` filter to get this for
/// free.
#[test]
fn a_kind_that_can_never_fire_never_blocks_even_with_a_matching_check_and_severity() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let mut item = location_item("loc7", TargetKind::Dir, "frozen");
    item.item.kind = Kind::Lookup;
    item.item.key = Some("loc7".to_string());

    assert_eq!(find_location_violation(&[item], "frozen/cli.rs", Some(dir.path())), None);
}

/// With no resolvable root, currency (and containment) can never be
/// proven for anything - the same guarantee
/// `no_resolvable_root_means_currency_can_never_be_proven_so_nothing_blocks`
/// proves for the content guard, proven again here.
#[test]
fn no_resolvable_root_means_the_location_guard_never_blocks_either() {
    let items = vec![location_item("loc8", TargetKind::Dir, "frozen")];
    assert_eq!(find_location_violation(&items, "frozen/cli.rs", None), None);
}

// ------------------------------------------------ block, dir-anchored content

/// A live Rule bound to `dir_path` via a `Dir` target, carrying a
/// `Check::Absent` for that SAME path forbidding `literal` - the minimal
/// shape `dir_binding`/`first_dir_violation` require. Mirrors
/// `item_with_check` above (one literal reused for the binding's own
/// value and the check's own path, never two independently chosen
/// strings) and `location_item` above (a `LiveItem`, since this guard's
/// own `Dir`-anchored half never goes through `rank::select` either).
pub(super) fn dir_item_with_check(id: &str, dir_path: &str, literal: &str) -> LiveItem {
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
            check: Some(Check::Absent { path: dir_path.to_string(), literal: literal.to_string() }),
        },
    }
}
