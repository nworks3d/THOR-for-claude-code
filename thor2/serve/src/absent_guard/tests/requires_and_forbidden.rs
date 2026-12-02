use super::*;

/// A live Rule anchored to `file` via a `Path` target and carrying a
/// `Check::Contains` requiring `literal` to stay in that same file - the
/// shape a mirrored document or a self-verifying code fact takes.
fn item_requiring(id: &str, file: &str, literal: &str) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: this file mirrors the memory, keep it"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: file.to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Contains { path: file.to_string(), literal: literal.to_string() }),
        },
    }
}

/// Why: a document that mirrors this memory losing
/// what it mirrors, in silence. Every other arm here watches for
/// something appearing; nothing watched for something going away.
#[test]
fn a_write_that_drops_the_required_literal_is_blocked_and_names_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("MIRROR.md"), "the agreed rule: never force-push main\n").unwrap();
    let items = vec![item_requiring("mirror", "MIRROR.md", "never force-push main")];
    let reason = find_missing_required(&items, "MIRROR.md", "a rewritten file with the rule gone", Some(dir.path()))
        .expect("dropping the mirrored line must block");
    assert!(reason.contains("mirror"), "{reason}");
    assert!(reason.contains("never force-push main"), "must name what went missing: {reason}");
}

/// Why: blocking an ordinary edit that keeps the
/// mirrored text, which would make the guard unusable on the very files
/// it is supposed to protect.
#[test]
fn a_write_that_keeps_the_required_literal_passes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("MIRROR.md"), "the agreed rule: never force-push main\n").unwrap();
    let items = vec![item_requiring("mirror", "MIRROR.md", "never force-push main")];
    assert!(find_missing_required(
        &items,
        "MIRROR.md",
        "rewritten, but the agreed rule: never force-push main is still here",
        Some(dir.path())
    )
    .is_none());
}

/// Why: trapping the person trying to repair a
/// mirror that is ALREADY broken. If the literal is not in the file now,
/// there is nothing to preserve, and refusing the write would block the
/// fix rather than the damage.
#[test]
fn a_required_literal_already_absent_from_the_file_blocks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("MIRROR.md"), "someone already removed it\n").unwrap();
    let items = vec![item_requiring("mirror", "MIRROR.md", "never force-push main")];
    assert!(find_missing_required(&items, "MIRROR.md", "still without it", Some(dir.path())).is_none());
}

/// Why: a rule guarding a file it does not name.
/// Identity here is the check's own path, so a rule about one file must
/// never fire on a write to another.
#[test]
fn a_rule_naming_a_different_file_is_not_consulted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("MIRROR.md"), "the agreed rule: never force-push main\n").unwrap();
    let items = vec![item_requiring("mirror", "MIRROR.md", "never force-push main")];
    assert!(find_missing_required(&items, "OTHER.md", "nothing of the sort here", Some(dir.path())).is_none());
}

/// A live Rule bound `Always`, carrying a self-contained
/// `Check::Forbidden` over `literals` - no path anywhere in it, which is
/// the whole point of the form. Deliberately carries NO target binding,
/// so a test built from this cannot accidentally pass because some
/// anchor happened to match.
fn always_item_with_forbidden_check(id: &str, literals: &[&str]) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: never write these, anywhere"),
            bindings: vec![Binding::Always],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Forbidden {
                literals: literals.iter().map(|l| l.to_string()).collect(),
            }),
        },
    }
}

/// Why: a rule that forbids something self-contained
/// has no anchor to prove, and an earlier shape made it point at one
/// directory as a formality - which quietly narrowed a universal rule
/// down to that single directory and left every other project silently
/// uncovered.
#[test]
fn an_always_bound_forbidden_rule_blocks_a_write_it_has_no_anchor_for() {
    let items = vec![always_item_with_forbidden_check("no-em-dash", &["\u{2014}"])];
    let reason = find_forbidden_violation(&items, "a line with an \u{2014} in it")
        .expect("an Always-bound Forbidden rule must block whatever file is being written");
    assert!(reason.contains("no-em-dash"), "{reason}");
    assert!(reason.contains('\u{2014}'), "the reason must quote the character itself: {reason}");
}

/// Why: reporting an arbitrary member of the set
/// rather than the one that actually matched, which sends the reader
/// looking for a character that is not there.
#[test]
fn a_forbidden_rule_quotes_the_literal_that_actually_matched() {
    let items = vec![always_item_with_forbidden_check("typography", &["\u{2014}", "\u{2026}", "\u{2019}"])];
    let reason = find_forbidden_violation(&items, "three dots like \u{2026} here")
        .expect("the middle literal must still block");
    assert!(reason.contains('\u{2026}'), "{reason}");
    assert!(!reason.contains('\u{2014}'), "must not quote a literal that did not match: {reason}");
}

/// Why: requiring a currency proof for a rule that
/// names nothing outside itself. There is no path to resolve, so no root
/// is needed, and demanding one would make the form unusable exactly
/// where it is meant to work.
#[test]
fn a_forbidden_rule_needs_no_root_and_no_currency_proof() {
    let items = vec![always_item_with_forbidden_check("no-em-dash", &["\u{2014}"])];
    assert!(find_forbidden_violation(&items, "clean text with a plain - hyphen").is_none());
    assert!(find_forbidden_violation(&items, "dirty \u{2014} text").is_some());
}

/// Why: a check form this arm does not own being
/// silently swept into it, which would block on an anchored rule without
/// ever proving its anchor still exists.
#[test]
fn a_path_anchored_check_is_invisible_to_the_self_contained_arm() {
    let anchored = dir_item_with_check("anchored", "docs", "\u{2014}");
    assert!(find_forbidden_violation(&[anchored], "text with \u{2014} in it").is_none());
}

/// Why: and it is the one a review called worse than
/// what it replaced. A `Forbidden` check carries no path, so its reach IS
/// its binding: Always means every write to every file, and anything
/// narrower is a rule written about a place this arm cannot honour.
///
/// That requirement lives not only in the CALLER, which passes
/// `live::always_candidates`. That function falls back to `live_items` -
/// the whole store - on three separate paths, so with a cold binding
/// projection a target-bound `Forbidden` check would refuse EVERY write,
/// while `doctor` classified it as blocking nothing. The requirement is
/// now local, so no pool can hand this arm something it must not act on.
#[test]
fn a_forbidden_check_without_an_always_binding_can_never_block_whatever_pool_it_arrives_in() {
    let mut pinned = always_item_with_forbidden_check("pinned", &["\u{2014}"]);
    pinned.item.bindings = vec![Binding::Always];
    assert!(
        find_forbidden_violation(&[pinned], "text with \u{2014} in it").is_some(),
        "an Always-bound Forbidden check is exactly what this arm exists for"
    );

    for bindings in [
        vec![Binding::Moment(intent::Action::Commit)],
        vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }],
        vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }],
    ] {
        let mut narrower = always_item_with_forbidden_check("narrower", &["\u{2014}"]);
        narrower.item.bindings = bindings.clone();
        assert!(
            find_forbidden_violation(&[narrower], "text with \u{2014} in it").is_none(),
            "a Forbidden check on {bindings:?} must never block, even handed straight to this arm"
        );
    }
}
