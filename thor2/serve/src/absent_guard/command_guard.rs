use super::*;

// -------------------------------------------- the block (command-anchored)
//
// The CONTENT guard's THIRD anchor shape (see this module's own top-of-file
// doc comment, "THE COMMAND guard", for the full doctrine): a rule whose
// `Target` binding is a `Command`, whose currency is still provable, and
// whose forbidden literal appears in the call itself, never a file's
// proposed content - there is none here. Structured as a close mirror of
// "the block (dir-anchored)" section just above (same `&[LiveItem]`
// candidate-pool shape, never `rank::select`'s output, same reuse of
// `absent_literals`/`anchor_is_current`), but matching by `serve::shell`
// (an anchor reaching a segment, a literal in that segment's unit) instead of
// `path_is_or_contains` - a command has no filesystem containment to test.

/// EVERY command anchor an item carries, not just the first.
///
/// A single-anchor reader was fine while nothing declared two - and silently
/// wrong the moment something did. Measured on the owner's own store: a rule
/// given two spellings of the same command only ever considered the first,
/// so the spelling actually typed went unguarded while the second binding
/// read as protection that was not there.
///
/// The `Kind::can_fire` gate is repeated here (mirroring `dir_binding`): this
/// guard's own candidate pool never goes through `rank::select`, so nothing
/// else would stop a `Report`/`Chunk`/`Lookup` from reaching this far.
pub(crate) fn command_bindings(item: &Item) -> Vec<&str> {
    if !item.kind.can_fire() {
        return Vec::new();
    }
    item.bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind: TargetKind::Command, value } => Some(value.as_str()),
            _ => None,
        })
        .collect()
}

/// "This rule's `Command` anchor names the command about to run", for a
/// reader that has only the command's text: `command` is cut into its
/// segments in the sh dialect (`shell::segments`) and the anchor reaches it
/// when it reaches ANY of them (`shell::anchor_reaches`). Every production
/// reader now cuts the call itself and asks `shell` directly (serving in
/// `rank::select`, the hard guards in `guard_verdict`, a rule's trial in
/// `teeth`), so this stays only for the tests below that pin the comparison.
///
/// Why: reproduced against the real store.
/// The blocking arm used this comparison; the SERVING path used
/// `rank::target_matches`, which decides whole-string-or-path-segment
/// equality. So a rule anchored to "gh repo edit" was served for a bare
/// `gh repo edit` and stayed silent for `gh repo edit <repo> --visibility
/// public` - the real invocation, the one it was written for. See this
/// module's top-of-file doc comment for why the two comparisons exist at all;
/// the fix is that command matching has one definition, not that
/// `target_matches` was wrong about paths.
#[cfg(test)]
pub(crate) fn command_anchor_names(anchor: &str, command: &str) -> bool {
    crate::shell::reaches_any(anchor, &crate::shell::segments(command, crate::shell::Dialect::Sh))
}

/// What the command guard found: the item, the anchor that reached the call,
/// the literal, and where it was found (the text quoted in the refusal and
/// the literal as it sits there).
pub(crate) struct CommandHit<'a> {
    pub(crate) item: &'a LiveItem,
    pub(crate) anchor: &'a str,
    pub(crate) literal: &'a str,
    pub(crate) site: (String, String),
}

/// The first candidate among `items` (in whatever deterministic order the
/// caller's own candidate fetch produced - `live::candidates_for`/
/// `live::live_items` are both id-ordered, never hashmap order, mirroring
/// `first_location_violation`'s own ordering note) one of whose `Command`
/// anchors (`command_bindings`) reaches a segment of the call that is in its
/// scope (see [`find_requires_violation_in`] on `scope`), whose check is a
/// `Forbidden`, or a still-current `Absent`/`AbsentAll` (`command_literals` +
/// `anchor_is_current`), and one of whose literals sits in that segment's
/// unit on token boundaries (`shell::literal_site`).
pub(crate) fn first_command_violation<'a>(
    items: &'a [LiveItem],
    segments: &[crate::shell::Segment],
    scope: Option<&[Option<String>]>,
    root: Option<&Path>,
) -> Option<CommandHit<'a>> {
    let root = root?;
    for candidate in items {
        let anchors = command_bindings(&candidate.item);
        if anchors.is_empty() {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, literals)) = command_literals(check) else { continue };
        let mut current: Option<bool> = None;
        for (i, segment) in segments.iter().enumerate() {
            if !in_scope(&candidate.item, scope, i) {
                continue;
            }
            let Some(anchor) = anchors.iter().find(|a| crate::shell::reaches_call(a, segment)) else { continue };
            // A call that does nothing (help, a dry run) forbids nothing.
            if crate::shell::is_inert_call(anchor, segment) {
                continue;
            }
            // A path, when the check names one, still has to be there. A
            // `Forbidden` check names none and needs none: see `command_literals`.
            if let Some(check_path) = check_path {
                if !*current.get_or_insert_with(|| anchor_is_current(check_path, root)) {
                    break;
                }
            }
            for literal in literals {
                // A WHOLE-TOOL BAN (N14): on a tool call the segment's unit is
                // the input VALUES, never the tool's name, so a literal equal
                // to the anchor is hit by the reach itself.
                if segment.tool && literal.eq_ignore_ascii_case(anchor) {
                    return Some(CommandHit { item: candidate, anchor, literal, site: (segment.raw.clone(), literal.to_string()) });
                }
                if let Some(site) = crate::shell::literal_site(segment, literal) {
                    return Some(CommandHit { item: candidate, anchor, literal, site });
                }
            }
        }
    }
    None
}

/// The full block reason for the first command-anchored violation among
/// `items`, paired with the matched item's own anchor value - `None` when
/// nothing currently violates. A thin reader over
/// [`find_command_violation_in`] for a caller holding only the command's text:
/// it is cut in the sh dialect, and every item applies to every segment.
pub fn find_command_violation(items: &[LiveItem], command: &str, root: Option<&Path>) -> Option<(String, String)> {
    let segments = crate::shell::segments(command, crate::shell::Dialect::Sh);
    find_command_violation_in(items, &segments, None, root)
}

/// [`find_command_violation`] over a call already cut into `segments`, each
/// judged under its own project when `scope` is given. Reuses `block_message`
/// - the SAME message shape `find_violation`/`find_dir_content_violation`
///   already produce - quoted from the reached segment's unit, around the
///   occurrence that sits on a token boundary. Returns the anchor ALONGSIDE the
///   reason (unlike its two siblings, which return only the reason) because the
///   caller cannot know the once-per-session marker key up front the way it can
///   for a file path - see this module's own top-of-file doc comment.
pub fn find_command_violation_in(
    items: &[LiveItem],
    segments: &[crate::shell::Segment],
    scope: Option<&[Option<String>]>,
    root: Option<&Path>,
) -> Option<(String, String)> {
    let hit = first_command_violation(items, segments, scope, root)?;
    let (text, found) = &hit.site;
    let quote = match crate::shell::find_at_boundary(text, found) {
        Some(at) => quote_with_context_at(text, at, found),
        None => hit.literal.to_string(),
    };
    Some((
        format!(
            "[THOR] rule {} forbids this text (\"{}\"); found in what is about to be written: \"{quote}\"",
            hit.item.id, hit.item.item.text
        ),
        hit.anchor.to_string(),
    ))
}
