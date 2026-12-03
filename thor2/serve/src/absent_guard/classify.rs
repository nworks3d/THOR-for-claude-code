use super::*;

// -------------------------------------------- classification
//
// A THIRD reader of the exact matching the command guard above already runs,
// never a second definition of it. Where `find_command_violation` DECIDES
// ("do not run this"), this reader only ANSWERS a question a caller already
// knows how to ask elsewhere: of the items already selected for a moment
// (`rank::select`'s own output - the ranked pool `check`/`why`/`hook` already
// serve), which of them is a machine-checkable PROHIBITION for the thing
// about to happen, and which is merely ADVICE. The owner does not want this
// memory to refuse an action itself - the program driving a local model
// already knows the machine state and owns that decision. What this gives it
// is the ANSWER to say which served facts are prohibitions, so the program
// can refuse on them and log the reason, and so a new rail can be written as
// a fact instead of as a code change.
//
// THE DEFINITION IS DELIBERATELY NARROW (the owner's own words):
// a served fact is a prohibition for this moment when, and only when, its
// own machine check would catch the very thing being proposed - it carries
// `Check::Forbidden` and at least one of that check's literals actually
// occurs in the proposed command, or (where the surface has one) the
// proposed content. Everything else is ADVICE. In particular a heavy fact
// (`irreversible`/`costly`) with NO check is advice, never a prohibition:
// severity says being wrong is EXPENSIVE, it does not say anything is
// machine-verifiable. This is what keeps a rail honest - getting it wrong
// means a program refuses a job on a hunch, never on a proof. Every OTHER
// check form (`PathExists`/`Contains`/`Absent`/`AbsentAll`/`Requires`) is
// advice here too, however heavy its own severity reads: an anchored check's
// currency is a file-system question, proven against a path, never a
// question the text of a command or a proposed write can answer on its own.
//
// REUSES `command_literals` and the command guard's own reach and unit
// (`shell::anchor_reaches`, `shell::literal_in`) rather than a second copy of
// either. `command_literals` returns `Some((None, literals))` for ONE check
// form only (`Forbidden`; every anchored form comes back `Some((Some(path),
// literals))`, every unrelated form `None`), so testing its path half for
// `None` IS "is this check a Forbidden check", with nothing here re-deciding
// that question a second way. For an item bound to a `Command` anchor the literal
// is looked for exactly where the guard looks: in the unit of a segment the
// anchor reaches, on token boundaries. So a prohibition found here can never
// disagree with a refusal `find_command_violation` finds for the very same
// item and command (`the_classifier_and_the_command_guard_never_disagree`
// in `absent_guard/tests/classify.rs` holds them to it). An item with no Command anchor (an Always-bound check) is read
// against the whole command, on token boundaries too.

/// One served fact's classification for a proposed action - see this
/// section's own doc comment for the full doctrine. `Prohibition` names the
/// literal that matched, so a caller never has to re-search for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Prohibition { literal: String },
    Advice,
}

/// Whether `check` is a prohibition for `command` (and, where the surface
/// carries one, `content`), read against the WHOLE command - the reading for
/// a check whose item has no Command anchor (an Always-bound `Forbidden`
/// check), kept separate so a test can drive one check at a time with no
/// item to build. The command side matches on token boundaries
/// (`shell::literal_at_boundary`), like every literal matched against a call;
/// `content` (a Write/Edit fragment) keeps plain substring matching, like every
/// file-content check. `content` is tried only when `command` itself did not
/// already match: a Bash-style call has no content at all (see
/// `proposed_content`'s own doc comment on the two tool shapes that do).
pub fn classify_check(check: Option<&Check>, command: &str, content: Option<&str>) -> Verdict {
    let Some(check) = check else { return Verdict::Advice };
    // See this section's own doc comment: `Some((None, literals))` is
    // `command_literals`'s own way of saying "this is a Forbidden check" -
    // an anchored form comes back `Some((Some(path), ..))`, an unrelated one
    // `None`. Both fall through to Advice below, never a second match arm
    // re-deciding what `command_literals` already decided.
    let Some((None, literals)) = command_literals(check) else { return Verdict::Advice };
    if let Some(literal) = literals.iter().find(|l| crate::shell::literal_at_boundary(command, l)) {
        return Verdict::Prohibition { literal: literal.to_string() };
    }
    content_prohibition(literals, content)
}

pub(crate) fn content_prohibition(literals: &[String], content: Option<&str>) -> Verdict {
    if let Some(literal) = content.and_then(|content| first_present_literal(literals, content)) {
        return Verdict::Prohibition { literal: literal.to_string() };
    }
    Verdict::Advice
}

/// Whether `item`'s check is a prohibition for `command` (and `content`): for
/// an item bound to a `Command` anchor, the literal must sit in the unit of a
/// segment one of those anchors reaches (`command` is cut in the sh dialect,
/// the reading of every surface that has only a command's text), exactly as
/// the command guard reads it; for any other item, `classify_check`.
pub fn classify_item(item: &Item, command: &str, content: Option<&str>) -> Verdict {
    let anchors = command_bindings(item);
    if anchors.is_empty() {
        return classify_check(item.check.as_ref(), command, content);
    }
    let Some(check) = &item.check else { return Verdict::Advice };
    let Some((None, literals)) = command_literals(check) else { return Verdict::Advice };
    for segment in crate::shell::segments(command, crate::shell::Dialect::Sh) {
        if !anchors.iter().any(|a| crate::shell::anchor_reaches(a, &segment)) {
            continue;
        }
        if let Some(literal) = literals.iter().find(|l| crate::shell::literal_in(&segment, l)) {
            return Verdict::Prohibition { literal: literal.to_string() };
        }
    }
    content_prohibition(literals, content)
}

/// The classifier itself: `classify_item` above, run over every one of
/// `ranked` - the items a moment already selected (`rank::select`'s own
/// output, exactly as `check`/`why`/`hook` already serve it) - paired with
/// each item's own id so a caller never has to zip two lists back together
/// by hand. No rendering, no I/O: a caller turns this into JSON or prose,
/// never this function (see `check_rows` in `serve/src/bin/serve/check_rows.rs`
/// and `mark_prohibitions` and `why_lines` in `serve/src/bin/serve/cmd_serving.rs`,
/// the only places that do).
pub fn classify_moment(ranked: &[RankedItem], command: &str, content: Option<&str>) -> Vec<(String, Verdict)> {
    ranked.iter().map(|r| (r.id.clone(), classify_item(&r.item, command, content))).collect()
}
