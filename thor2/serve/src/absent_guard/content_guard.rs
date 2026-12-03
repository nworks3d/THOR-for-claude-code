use super::*;

/// How many characters of surrounding context to quote on each side of the
/// offending fragment - "a little", not the whole file: enough for a reader
/// to see exactly where the literal sits without reproducing the file.
pub(crate) const CONTEXT_CHARS: usize = 20;

// -------------------------------------------------------------- currency

/// Whether `check_path` (a `Check::Absent`'s own relative path) resolves on
/// disk right now, relative to `root` - CURRENCY, proved at the instant this
/// runs, never assumed. Reuses `model::check::run`'s own root-escape-guarded
/// resolver via a synthetic `PathExists` check on the same path, rather than
/// re-implementing path resolution here (see `model::check`'s own doc
/// comment: it already carries this guard, tested against symlink/junction
/// escapes on Windows). Never reads the file's content for this - existence
/// only. A thin boolean wrapper over `anchor_staleness` below - the ONE place
/// this synthetic check actually runs - since a block decision only ever
/// needs "current or not", never which of the two negative outcomes it was.
pub(crate) fn anchor_is_current(check_path: &str, root: &Path) -> bool {
    anchor_staleness(check_path, root).is_none()
}

/// The same synthetic `Check::PathExists` currency proof `anchor_is_current`
/// above is built on (never a second one), but reporting WHICH negative
/// outcome it was instead of collapsing straight to a bare `false`: `None`
/// means the anchor IS current (`model::check::Outcome::Holds`) - nothing to
/// record; `Some` carries the distinction a block decision has no use for (it
/// does not care WHY currency failed, only that it did) but the staleness
/// sidecar does - see `StaleOutcome`'s own doc comment, in this file's
/// "staleness sidecar" section near the bottom.
pub(crate) fn anchor_staleness(check_path: &str, root: &Path) -> Option<StaleOutcome> {
    let existence = Check::PathExists { path: check_path.to_string() };
    match model::check::run(&existence, root) {
        model::check::Outcome::Holds => None,
        model::check::Outcome::Fails => Some(StaleOutcome::Failed),
        model::check::Outcome::CannotRun => Some(StaleOutcome::CouldNotRun),
    }
}

// ------------------------------------------------------------- the block

/// A little surrounding context around the first occurrence of `literal` in
/// `content` - never a bare, out-of-context literal, and never sliced across
/// a char boundary (the literal may be multi-byte UTF-8, e.g. an em dash).
/// Falls back to `literal` alone in the should-be-unreachable case that it
/// cannot be found at all - never panics either way.
pub(crate) fn quote_with_context(content: &str, literal: &str) -> String {
    let Some(byte_pos) = content.find(literal) else {
        return literal.to_string();
    };
    let match_char_idx = content[..byte_pos].chars().count();
    let literal_char_len = literal.chars().count();
    let chars: Vec<char> = content.chars().collect();
    let start = match_char_idx.saturating_sub(CONTEXT_CHARS);
    let end = (match_char_idx + literal_char_len + CONTEXT_CHARS).min(chars.len());
    chars[start..end].iter().collect()
}

/// The id of the rule a refusal names, read back out of the message.
///
/// Every refusal this module builds opens `[THOR] rule {id} ` - all four builders, enforced by
/// `every_refusal_message_names_a_readable_rule_id` (`absent_guard/tests/attempt_marker.rs`).
/// Reading it back beats threading an id through five arms that all return a String, and it keeps
/// the coupling inside the one module that owns the wording. `None` for anything that is not one of
/// our own messages, which is what an escalated repeat still is not (it keeps the original first
/// line, so it still parses).
pub fn rule_id_of(message: &str) -> Option<&str> {
    message.strip_prefix("[THOR] rule ")?.split_whitespace().next()
}

/// Every rule id a refusal message names, in order. A single refusal names one;
/// a combined "answer ALL of them" message (`all_reasons`) names each rule it
/// answers, one per paragraph. Empty for anything that is not one of ours.
pub fn rule_ids_of(message: &str) -> Vec<&str> {
    let mut ids: Vec<&str> = Vec::new();
    for paragraph in message.split("\n\n") {
        if let Some(id) = rule_id_of(paragraph) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

/// The block message, in the exact required order: a marker making clear it comes from THOR, the
/// rule's id, the rule's own text as the reason, then the offending fragment quoted with a little
/// surrounding context.
pub(crate) fn block_message(rule_id: &str, rule_text: &str, content: &str, literal: &str) -> String {
    let quote = quote_with_context(content, literal);
    format!(
        "[THOR] rule {rule_id} forbids this text (\"{rule_text}\"); found in what is about to be written: \"{quote}\""
    )
}

/// The `(path, literals)` a `Check::Absent` or `Check::AbsentAll` forbids,
/// or `None` for every other form this guard never blocks on (`PathExists`,
/// `Contains`, `Forbidden` - see this module's own top-of-file doc comment).
/// `Absent` reads as a one-literal slice, so every caller below has exactly
/// ONE loop to write over "every literal this check forbids", regardless of
/// which of the two forms it is actually looking at - `AbsentAll` is never a
/// second, parallel implementation of the matching logic `Absent` already
/// has, only a longer list fed through the identical loop.
///
/// `Forbidden` (added to `model::item::Check` alongside this guard's own
/// Command-anchor work, by a separate change) names no file at all - it has
/// no `path` to hand this guard's own currency proof (`anchor_is_current`),
/// which every one of this guard's three arms requires unconditionally. It
/// is ignored here on exactly the same terms as `PathExists`/`Contains`
/// already are: a check form this guard was never asked to act on, never a
/// silent guess at what a currency-less check ought to mean for a block
/// decision built entirely around "the check's own path must resolve right
/// now".
pub(crate) fn absent_literals(check: &Check) -> Option<(&str, &[String])> {
    match check {
        Check::Absent { path, literal } => Some((path.as_str(), std::slice::from_ref(literal))),
        Check::AbsentAll { path, literals } => Some((path.as_str(), literals.as_slice())),
        Check::PathExists { .. } | Check::Contains { .. } | Check::Forbidden { .. } | Check::Requires { .. } => None,
    }
}

/// The literals a check forbids in a COMMAND, and the file (if any) whose
/// existence still has to prove the rule current.
///
/// WHY THIS IS NOT JUST `absent_literals`. A command prohibition - never run
/// `gh repo edit --visibility public`, never run `thor import` - is not about
/// a file, and demanding one was a category error that kept the whole class
/// out of enforcement. `Absent`/`AbsentAll` name a file and must still prove
/// it is there; `Forbidden` names none, so its reach is its BINDING, and a
/// `Command` binding says exactly which command it reaches. There is nothing
/// to prove current: the rule is stale only when its owner changes their mind,
/// which is what the falsifier is for, never a check.
///
/// This is the same reasoning `find_forbidden_violation` already applies to an
/// `Always` binding on the file side. One form, two bindings, no new check
/// kind, and no file invented to satisfy a formality - which is precisely the
/// thing this project's own doctrine warns against.
pub(crate) fn command_literals(check: &Check) -> Option<(Option<&str>, &[String])> {
    match check {
        Check::Forbidden { literals } => Some((None, literals.as_slice())),
        _ => absent_literals(check).map(|(path, literals)| (Some(path), literals)),
    }
}

/// `quote_with_context`, around the occurrence at byte `at` rather than the
/// first one - the command guard quotes the occurrence that sits on a token
/// boundary, which need not be the first.
pub(crate) fn quote_with_context_at(content: &str, at: usize, literal: &str) -> String {
    let match_char_idx = content[..at].chars().count();
    let literal_char_len = literal.chars().count();
    let chars: Vec<char> = content.chars().collect();
    let start = match_char_idx.saturating_sub(CONTEXT_CHARS);
    let end = (match_char_idx + literal_char_len + CONTEXT_CHARS).min(chars.len());
    chars[start..end].iter().collect()
}

/// The first literal, in the check's own declared order, that is actually
/// present in `content` - never simply the first literal in the list
/// regardless of whether IT matched. For a single-literal `Absent` check
/// this is that one literal or nothing; for a set-carrying `AbsentAll` check
/// this is whichever literal in the set actually triggered the block, so the
/// reported reason quotes the one that matched, not an arbitrary member of
/// the set.
pub(crate) fn first_present_literal<'a>(literals: &'a [String], content: &str) -> Option<&'a str> {
    literals.iter().find(|literal| content.contains(literal.as_str())).map(String::as_str)
}

/// The first live, ranked candidate (worst-first, exactly as `rank::select`
/// already orders them) whose check is a still-current `Check::Absent`/
/// `Check::AbsentAll` (via `absent_literals`) and at least one of whose
/// literals appears in `content` - the PROPOSED content, never the file on
/// disk. `root` is where a check's own relative path is resolved for the
/// currency proof; `None` (no cwd could be resolved at all) means currency
/// can never be proven for anything, so nothing here can ever match.
pub(crate) fn first_violation<'a>(
    ranked: &'a [RankedItem],
    file_path: &str,
    content: &str,
    root: Option<&Path>,
) -> Option<(&'a RankedItem, &'a str)> {
    let root = root?;
    for candidate in ranked {
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, literals)) = absent_literals(check) else { continue };
        if !anchor_is_current(check_path, root) {
            continue;
        }
        // Why: An item reaches this pool either
        // because a TARGET matched the file being written, or because a
        // MOMENT matched - and `ServeInput::add_file` derives moments from the
        // path, so a filename containing the word "prod" is enough. For a
        // target-matched item the binding already scopes the prohibition to
        // this file. For a moment-matched one, nothing did: the check's path
        // was treated as a currency proof only, so a rule whose check names
        // one file would refuse a write to any OTHER file whose name happened
        // to trigger the same moment. `prod_data` fired
        // 47 times in one session on filenames alone.
        //
        // So a moment-only match must additionally land inside the file the
        // check itself names. An `Absent` check names a file; refusing a write
        // to a different file is not the rule doing its job.
        // "Reached through a target" is not "carries a target". A first pass
        // asked the second question and got the first one wrong: an item bound
        // [Moment(ProdData), Target{Dir,"config"}] reaches this pool ONLY
        // through the moment, because a Dir or Command binding cannot match
        // the Path target `add_file` builds - yet it carries a target, so the
        // scope test was skipped and the defect survived for exactly the
        // shapes most likely to have it.
        //
        // `RankedItem` does not record WHY it matched, so the honest question
        // is asked directly: does a PATH binding on this item actually name
        // the file being written? That is the only binding kind a file touch
        // can match, and `rank::select` used the same comparison to let this
        // item in.
        //
        // ROOT- AND SCOPE-AWARE, via `scoped_target_matches` - never the bare
        // `model::normalize::target_matches` Why:
        // CLOSES, measured in a real session: with the bare
        // suffix comparison, a project-scoped item anchored at a
        // repo-relative "README.md" reached this file's own foreign clone
        // under a scratch directory, because that path also ends in
        // "/readme.md" and nothing here asked whether the touched file was
        // even inside the project the anchor is relative to. See
        // `scoped_target_matches`'s own doc comment for the three rules.
        let reached_by_path = candidate.item.bindings.iter().any(|b| {
            matches!(
                b,
                model::item::Binding::Target { kind: model::item::TargetKind::Path, value }
                    if scoped_target_matches(
                        candidate.item.project.as_deref(),
                        model::item::TargetKind::Path,
                        value,
                        model::item::TargetKind::Path,
                        file_path,
                        Some(root),
                    )
            )
        });
        if !reached_by_path && !path_is_or_contains(&root.join(check_path), &root.join(file_path)) {
            continue;
        }
        if let Some(literal) = first_present_literal(literals, content) {
            return Some((candidate, literal));
        }
    }
    None
}

/// The full block reason for the first item `first_violation` finds among
/// `ranked` - `None` when nothing currently violates (no candidate carries
/// an Absent check, none is current, or the literal is simply not present in
/// `content`). `ranked` is expected to already be the caller's own
/// `rank::select` output for the file being touched - this function never
/// re-derives which items apply, only what to do once it already knows.
pub fn find_violation(ranked: &[RankedItem], file_path: &str, content: &str, root: Option<&Path>) -> Option<String> {
    let (item, literal) = first_violation(ranked, file_path, content, root)?;
    Some(block_message(&item.id, &item.item.text, content, literal))
}
