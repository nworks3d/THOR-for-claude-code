use super::*;

// ----------------------------------------------------------- the location

/// Whether `item` is a LOCATION PROHIBITION, and if so, the one path or
/// directory it protects - never a bare boolean, so the caller has the
/// exact string in hand to resolve for both currency and containment,
/// rather than re-deriving it from the item's bindings a second time.
///
/// ALL THREE of the following must hold together (see this module's own doc
/// comment for the reasoning behind each; repeated here, briefly, because
/// none of the three is safe to skip on its own):
///   - a live `Rule`/`Orientation` (`Kind::can_fire`) - checked explicitly
///     here even though the write gate already refuses a `check` on any
///     other kind (`gate::declare`, ground 12): the SAME second lock on the
///     same door `rank::select`'s own `eligible` filter keeps for the
///     content guard above, needed here because this guard's own candidate
///     fetch does not run through `rank::select` (see this module's own doc
///     comment for why) and so never gets that filter for free.
///   - `severity: Irreversible` - a plain `!=` against `Option<Severity>`,
///     so a lighter severity (`Costly`, `HouseStyle`) or a missing one is
///     refused exactly alike, never treated as a lesser form of yes. This is
///     what turns a rule into a PROHIBITION rather than a description:
///     without it, every ordinary rule that happens to carry a `PathExists`
///     check (which proves only "the thing I am describing is still there",
///     nothing about whether writing to it is forbidden) would block all
///     editing of the file or directory it merely describes - which is
///     absurd, and would make `PathExists` radioactive for every rule that
///     is not meant to be a hard stop.
///   - a `Check::PathExists` whose OWN path is the exact same string as one
///     of the item's `Target(Path|Dir)` binding values - "for that same
///     path", compared by plain string equality, never
///     `model::normalize::normalize_target` (unlike the anchor-vs-file
///     comparison in `path_is_or_contains` below, both halves of THIS
///     comparison are authored by the same person at the same time - see
///     this module's own test fixtures, which reuse one literal for both -
///     so an exact match is the realistic, least-surprising bar). This is
///     what proves the rule is CURRENT: `PathExists` observed to hold, right
///     now, against the very path the binding anchors to - never a currency
///     proof for one path standing in for a block on a different one.
pub(crate) fn location_anchor(item: &Item) -> Option<&str> {
    if !item.kind.can_fire() {
        return None;
    }
    if item.severity != Some(Severity::Irreversible) {
        return None;
    }
    let Some(Check::PathExists { path: check_path }) = &item.check else { return None };
    let anchored = item.bindings.iter().any(|b| {
        matches!(b, Binding::Target { kind: TargetKind::Path | TargetKind::Dir, value } if value == check_path)
    });
    anchored.then_some(check_path.as_str())
}

/// Whether `file_abs` is a file DIRECTLY inside the directory `anchor_abs`
/// currently names on disk - never a deeper descendant. Compared as
/// `model::normalize::normalize_target` strings, the SAME comparison
/// `path_is_or_contains` above uses, for the identical reason: a Windows
/// separator or case difference between the two can never produce a false
/// miss.
///
/// Why: `path_is_or_contains` above is deliberately
/// RECURSIVE - an existing `Dir`-bound rule is meant to reach every file
/// anywhere under it (see `first_dir_violation`'s own doc comment) - which is
/// exactly wrong for a check_path that itself names a directory (see
/// `model::item::Check::Absent`'s own doc comment on the two shapes one path
/// can carry): a recursive read there would silently reach into a vendored
/// or archived subfolder nested inside it and refuse an honest, unrelated
/// edit - precisely the false block the "P1-5/config" case this feature was
/// built from was trying to avoid by not using a path-less `Forbidden` check
/// in the first place (see `model::check::run`'s own `read_bounded_targets`
/// for that full reasoning). Comparing PARENT directories, never a
/// string-prefix test, is what keeps "config" from wrongly matching a file
/// inside "config-old" the same way `path_is_or_contains`'s own trailing "/"
/// already guards its own prefix check.
pub(crate) fn file_is_direct_child_of(anchor_abs: &Path, file_abs: &Path) -> bool {
    let Some(parent) = file_abs.parent() else { return false };
    normalize_target(&parent.to_string_lossy()) == normalize_target(&anchor_abs.to_string_lossy())
}

/// The first live location prohibition among `items` whose anchor is
/// CURRENT (reuses `anchor_is_current` above, never a second currency
/// check) and whose protected path is or contains `file_path`. `items` is
/// expected to already be the caller's own candidate fetch - see this
/// function's caller in `serve/src/guard_verdict/live_pool.rs`: `live::candidates_for`
/// with BOTH a `Path` and a `Dir` placeholder target, never `rank::select`
/// (see this module's own doc comment for why `rank::select`'s matching is
/// the wrong tool here). Worst-first ordering is moot among matches (every
/// one already carries the same `Irreversible` severity by definition), so
/// this simply takes the first match in whatever deterministic order the
/// caller's own read produced (`live::live_items`/`live::candidates_for` are
/// both id-ordered - never hashmap order). `root` is where BOTH the check's
/// own currency and the containment comparison are resolved from; `None`
/// means neither can ever be proven, so nothing here can ever match -
/// mirrors `first_violation`'s own `root: Option<&Path>`.
pub(crate) fn first_location_violation<'a>(
    items: &'a [LiveItem],
    file_path: &str,
    root: Option<&Path>,
) -> Option<(&'a LiveItem, &'a str)> {
    let root = root?;
    let file_abs = root.join(file_path);
    for candidate in items {
        let Some(anchor) = location_anchor(&candidate.item) else { continue };
        if !anchor_is_current(anchor, root) {
            continue;
        }
        let anchor_abs = root.join(anchor);
        if path_is_or_contains(&anchor_abs, &file_abs) {
            return Some((candidate, anchor));
        }
    }
    None
}

/// The location block message: the same shape as `block_message` above (the
/// THOR marker first, then the rule id, then the rule's own text as the
/// reason) but ending in a plain sentence naming the protected path and the
/// refused file, in place of a quoted fragment - a location prohibition has
/// no offending text to quote, only two paths.
pub(crate) fn location_block_message(rule_id: &str, rule_text: &str, protected_path: &str, refused_file: &str) -> String {
    format!(
        "[THOR] rule {rule_id} forbids writing here (\"{rule_text}\"); {protected_path} is a protected location and {refused_file} may not be written."
    )
}

/// The full block reason for the first location prohibition
/// `first_location_violation` finds among `items` - `None` when nothing
/// currently prohibits `file_path` (no candidate anchors here at all, none
/// is current, or none is/contains this file). See `location_anchor`'s own
/// doc comment for the three-condition rule an item must satisfy before it
/// is even considered.
pub fn find_location_violation(items: &[LiveItem], file_path: &str, root: Option<&Path>) -> Option<String> {
    let (item, anchor) = first_location_violation(items, file_path, root)?;
    Some(location_block_message(&item.id, &item.item.text, anchor, file_path))
}
