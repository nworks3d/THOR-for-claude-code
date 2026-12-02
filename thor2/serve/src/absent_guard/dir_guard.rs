use super::*;

// ------------------------------------------------- the block (dir-anchored)
//
// The CONTENT guard's other half (see this module's own top-of-file doc
// comment for why `find_violation` above can never reach a `Dir`-bound
// item): a rule whose `Target` binding is a directory, whose currency is
// still provable, and whose forbidden literal appears in the content about
// to be written to a file somewhere inside that directory. Structured as a
// close mirror of "the location" section just above - same candidate-pool
// shape (`&[LiveItem]`, never `rank::select`'s output), same reuse of
// `path_is_or_contains` for containment - but deciding a CONTENT question
// (`Check::Absent` + a literal found in the proposed write), never a
// location one, so it carries none of `location_anchor`'s extra
// severity/check-path ties.

/// The one `Dir`-kind target binding's own value on `item`, if any - never a
/// bare boolean, so the caller has the exact string in hand to resolve for
/// both currency and containment, mirroring `location_anchor`'s own shape.
/// Unlike `location_anchor`, this carries NO severity requirement and NO
/// check-path-equals-binding-value tie: a content prohibition is not a
/// location prohibition (see this module's own "Governing doctrine the
/// CONTENT guard exists to prove" above - only a runnable `Check::Absent`/
/// `Check::AbsentAll` decides whether an item may ever block here, exactly
/// the bar `first_violation` already holds a `Path`-anchored item to), and currency,
/// decided separately in `first_dir_violation` below from the check's OWN
/// `path` field, has never been required to name the same string as the
/// binding that got an item this far - the same looseness `first_violation`
/// already has for its `Path`-anchored items, whose currency anchor is
/// likewise the check's own path, never the binding value.
///
/// The `Kind::can_fire` gate is repeated here for the SAME reason
/// `location_anchor` repeats it rather than trusting `rank::select`'s own
/// `eligible` filter: this function's own candidate pool never goes through
/// `rank::select` either (see this module's own top-of-file doc comment), so
/// nothing else would stop a `Report`/`Chunk`/`Lookup` from reaching this
/// far.
pub(crate) fn dir_binding(item: &Item) -> Option<&str> {
    if !item.kind.can_fire() {
        return None;
    }
    item.bindings.iter().find_map(|b| match b {
        Binding::Target { kind: TargetKind::Dir, value } => Some(value.as_str()),
        _ => None,
    })
}

/// The first live candidate among `items` whose `Dir` binding is current
/// (`anchor_is_current`, the SAME helper `first_violation` and
/// `first_location_violation` already use) and CONTAINS `file_path` (via
/// `path_is_or_contains` - the SAME comparison `first_location_violation`
/// uses, never a second containment implementation), and whose forbidden
/// literal appears in `content` - the PROPOSED content, never the file on
/// disk, mirroring `first_violation`'s own final step exactly.
///
/// `items` is expected to be a `Path`+`Dir`-kind-narrowed candidate pool
/// fetched the same way the location guard's own is (`live::candidates_for`
/// with a `Path` and a `Dir` placeholder target - see this module's own
/// top-of-file doc comment) - in practice the SAME pool the caller already
/// fetches for `first_location_violation`, never a second store read. A
/// `Path`-bound candidate in that pool is harmless here: `dir_binding`
/// returns `None` for it, so it is skipped, exactly like an `Always`- or
/// `Moment`-bound one would be.
pub(crate) fn first_dir_violation<'a>(
    items: &'a [LiveItem],
    file_path: &str,
    content: &str,
    root: Option<&Path>,
) -> Option<(&'a LiveItem, &'a str)> {
    let root = root?;
    let file_abs = root.join(file_path);
    for candidate in items {
        let Some(dir_value) = dir_binding(&candidate.item) else { continue };
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, literals)) = absent_literals(check) else { continue };
        if !anchor_is_current(check_path, root) {
            continue;
        }
        let dir_abs = root.join(dir_value);
        if !path_is_or_contains(&dir_abs, &file_abs) {
            continue;
        }
        if let Some(literal) = first_present_literal(literals, content) {
            return Some((candidate, literal));
        }
    }
    None
}

/// The full block reason for the first `Dir`-anchored content violation
/// `first_dir_violation` finds among `items` - `None` when nothing currently
/// violates (no candidate carries a `Dir` binding, none is current, none
/// contains `file_path`, or the literal is simply not present in `content`).
/// Reuses `block_message` - the SAME message shape `find_violation` already
/// produces, since a reader has no reason to see a differently-shaped reason
/// depending on which anchor shape happened to catch it.
///
/// The `Path`-anchored counterpart, `find_violation` above, is left
/// completely untouched by this function's existence: a caller wanting full
/// CONTENT-guard coverage calls both and takes whichever fires (mirrors
/// `serve::guard_verdict::file_write`, which already combines
/// `find_location_violation` and `find_violation` the identical way, via
/// `Option::or_else`) - never merged into one function, so the
/// pre-existing `Path` behaviour stays provably exactly what it was.
pub fn find_dir_content_violation(items: &[LiveItem], file_path: &str, content: &str, root: Option<&Path>) -> Option<String> {
    if let Some((item, literal)) = first_dir_violation(items, file_path, content, root) {
        return Some(block_message(&item.id, &item.item.text, content, literal));
    }
    let (item, literal) = first_check_path_dir_violation(items, file_path, content, root)?;
    Some(block_message(&item.id, &item.item.text, content, literal))
}

// ---------------------------------- the block (check_path itself a directory)
//
// A THIRD way an item can be scoped to a directory, never to be confused
// with `first_dir_violation` just above: there, the DIRECTORY comes from the
// item's own `Dir` Target binding, and `Absent`/`AbsentAll`'s own check_path
// is a single file used only to prove currency (see that section's own doc
// comment) - the match is deliberately RECURSIVE, because a `Dir` binding is
// meant to reach an entire subtree ("never write intermediate files under
// /tmp"). Here, the DIRECTORY is the check's own check_path (see
// `model::item::Check::Absent`'s own doc comment on the two shapes one path
// can carry), and the match is deliberately NON-recursive - see
// `file_is_direct_child_of`'s own doc comment for why a recursive read would
// be exactly the false block this shape exists to avoid.
//
// `items` is the SAME `location_candidates` pool `first_dir_violation`
// already consumes (kind-only Path+Dir narrowed - see `find_dir_content_
// violation`'s callers in `serve/src/bin/serve.rs`), never a second store
// read: an item reaches here through WHATEVER Path or Dir binding it
// carries, and `absent_literals`'s own check_path decides scope entirely on
// its own, the identical looseness `first_dir_violation` already has (its
// own doc comment: currency "has never been required to name the same
// string as the binding that got an item this far").

/// The first live candidate among `items` whose check is a still-current
/// `Check::Absent`/`Check::AbsentAll` (`absent_literals` + `anchor_is_current`
/// - the SAME two steps every other arm in this file already uses) whose OWN
///   check_path currently resolves to a DIRECTORY that DIRECTLY contains
///   `file_path`, and whose forbidden literal appears in `content` - the
///   PROPOSED content, never the file on disk.
///
/// `check_path_abs.is_dir()` is the ONLY signal this function ever uses to
/// decide it applies at all: when check_path names an ordinary FILE (or
/// nothing yet written), this returns `None` for every candidate and leaves
/// the classic single-file behaviour entirely to `first_violation`/
/// `first_dir_violation` above - never a second, competing answer for the
/// same shape.
pub(crate) fn first_check_path_dir_violation<'a>(
    items: &'a [LiveItem],
    file_path: &str,
    content: &str,
    root: Option<&Path>,
) -> Option<(&'a LiveItem, &'a str)> {
    let root = root?;
    let file_abs = root.join(file_path);
    for candidate in items {
        if !candidate.item.kind.can_fire() {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, literals)) = absent_literals(check) else { continue };
        if !anchor_is_current(check_path, root) {
            continue;
        }
        let check_path_abs = root.join(check_path);
        if !check_path_abs.is_dir() {
            continue;
        }
        if !file_is_direct_child_of(&check_path_abs, &file_abs) {
            continue;
        }
        if let Some(literal) = first_present_literal(literals, content) {
            return Some((candidate, literal));
        }
    }
    None
}
