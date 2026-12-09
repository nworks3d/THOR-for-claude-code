use super::*;

// ------------------------------------------------ text that must REMAIN

/// The `(path, literal)` a `Check::Contains` requires to stay present, or
/// `None` for every other form. This is the mirror image of
/// `absent_literals`: those forms name what may not appear, this one names
/// what may not disappear.
pub(crate) fn required_literal(check: &Check) -> Option<(&str, &str)> {
    match check {
        Check::Contains { path, literal } => Some((path.as_str(), literal.as_str())),
        Check::PathExists { .. }
        | Check::Absent { .. }
        | Check::AbsentAll { .. }
        | Check::Forbidden { .. }
        | Check::Requires { .. } => None,
    }
}

/// The block reason for the first live item among `items` whose
/// `Check::Contains` names the very file being written and whose required
/// literal is about to vanish from it.
///
/// TWO THINGS THIS SERVES, and they are one mechanism, not two: a document
/// that mirrors this memory must not silently lose what it mirrors, and a
/// fact about code must be able to prove itself by naming something that has
/// to still be there. A CLAUDE.md losing an agreement and a source file
/// losing the function a fact describes are the same event.
///
/// IDENTITY IS THE CHECK'S OWN PATH, not the item's binding, and that is
/// deliberate: "this literal must remain in this file" names the file
/// intrinsically. The three arms above match by binding and use the check
/// path only to prove currency; here the check path IS the subject, so
/// matching on anything else would let a rule anchored to one file guard a
/// different one.
///
/// IT MUST HOLD RIGHT NOW OR THERE IS NOTHING TO PRESERVE. If the literal is
/// already missing from the file on disk, this blocks nothing: the mirror is
/// already broken, and refusing the write would only trap whoever is trying
/// to fix it. That case belongs to the staleness ledger, not to a block.
pub fn find_missing_required(
    items: &[LiveItem],
    file_path: &str,
    content: &str,
    root: Option<&Path>,
) -> Option<String> {
    let root = root?;
    let file_abs_path = root.join(file_path);
    let file_abs = normalize_target(&file_abs_path.to_string_lossy());
    for candidate in items {
        if !candidate.item.kind.can_fire() {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, literal)) = required_literal(check) else { continue };
        let check_path_abs = root.join(check_path);
        // check_path may now name a DIRECTORY instead of one exact file (see
        // `model::item::Check::Contains`'s own doc comment on the two
        // shapes) - decided purely by what is on disk right now, exactly as
        // `model::check::run` itself decides it. Identity then splits in two:
        //   - a FILE keeps the original rule exactly, unchanged - check_path
        //     must equal file_path, and `model::check::run` on the check AS
        //     STORED answers whether the literal currently sits there.
        //   - a DIRECTORY narrows scope to a DIRECT child only (never
        //     recursive - see `file_is_direct_child_of`'s own doc comment),
        //     and asks whether THAT FILE'S OWN current content holds the
        //     literal - a synthetic single-file `Contains` (the same trick
        //     `anchor_is_current` already plays with a synthetic
        //     `PathExists`), never the directory's aggregate answer. A
        //     sibling file that never carried the literal must never be
        //     blamed for a DIFFERENT file's text disappearing.
        let currently_holds_here = if check_path_abs.is_dir() {
            file_is_direct_child_of(&check_path_abs, &file_abs_path)
                && model::check::run(
                    &Check::Contains { path: file_path.to_string(), literal: literal.to_string() },
                    root,
                ) == model::check::Outcome::Holds
        } else {
            normalize_target(&check_path_abs.to_string_lossy()) == file_abs
                && model::check::run(check, root) == model::check::Outcome::Holds
        };
        if !currently_holds_here {
            continue;
        }
        if !content.contains(literal) {
            return Some(format!(
                "[THOR] rule {} requires this to stay in {} (\"{}\"); it is missing from what is about to be written: \"{}\". \
                 If the owner asked for this line to go, tell the owner and revise rule {} (clear or change its check, \
                 with a because) or retract it first, then make the edit - never keep the text in a comment to get past \
                 this. If he did not ask for it, keep the text.",
                candidate.id, check_path, candidate.item.text, literal, candidate.id
            ));
        }
    }
    None
}

/// The trigger and the requirement a `Check::Requires` carries.
pub(crate) fn requires_pair(check: &Check) -> Option<(&str, &[String])> {
    match check {
        Check::Requires { when, required, .. } => Some((when.as_str(), required.as_slice())),
        _ => None,
    }
}

/// Whether the call carries the TRIGGER of the `Requires` check `item` holds, read
/// with the matcher the check itself uses (`shell::trigger_in_segment`), so the
/// advice and the refusal can never disagree. `None` for an item with no
/// `Requires` check: it has no trigger to be absent. `segments` is the whole call
/// (every segment, whether or not a binding reaches it); `reaches` says whether
/// the call reaches one Command binding (by its value).
///
/// A trigger that names one of the item's own Command bindings IS the reach:
/// the call carries it when it reaches that binding. Any other trigger is a
/// literal inside the command and must stand in a segment's unit.
pub(crate) fn requires_trigger_in_call(
    item: &Item,
    segments: &[crate::shell::Segment],
    reaches: impl Fn(&str) -> bool,
) -> Option<bool> {
    let (when, _) = requires_pair(item.check.as_ref()?)?;
    if !model::gate::requires_trigger_names_a_binding(when, &item.bindings) {
        return Some(segments.iter().any(|s| crate::shell::trigger_in_segment(s, when)));
    }
    let named = item.bindings.iter().any(|b| match b {
        Binding::Target { kind: TargetKind::Command, value } => {
            model::gate::requires_trigger_names_a_binding(when, std::slice::from_ref(b)) && reaches(value)
        }
        _ => false,
    });
    Some(named)
}

/// The block reason for the first live item, reached through a `Command`
/// target, whose `Requires` check is TRIGGERED by this call and whose
/// requirement is missing from it.
///
/// `tool` is the bare tool name; `command` is the real command string when
/// the call carries one (a Bash/PowerShell-style "command" field read via
/// `proposed_command`), `None` otherwise. `content` is every value the
/// call's own input carries, flattened (`guard_verdict`'s `tool_input_values`) - used ONLY for
/// the requirement side below, never for the trigger.
///
/// A thin reader over [`find_requires_violation_in`], which the hook itself
/// calls: a call with a command is cut into its segments in the dialect of
/// `tool` (`shell::segments`); a call without one is ONE pseudo-segment, the
/// tool's own name, whose unit is `content` (`shell::tool_segment`) - so an
/// Agent, Workflow, WebFetch or MCP rule reaches exactly the calls it always
/// did. No project scope is applied here (every item applies): the hook's own
/// caller passes each segment's project instead.
pub fn find_requires_violation(items: &[LiveItem], tool: &str, command: Option<&str>, content: &str) -> Option<String> {
    let segments = match command {
        Some(command) => crate::shell::call_segments(tool, command),
        None => vec![crate::shell::tool_segment(tool, content)],
    };
    find_requires_violation_in(items, &segments, None, content)
}

/// [`find_requires_violation`] over a call already cut into `segments`, each
/// judged under its own project when `scope` is given (`scope[i]` is the
/// project `segments[i]` runs in - see `guard_verdict::segment_projects`; an
/// item scoped to another project is not this segment's business). `None`
/// applies every item to every segment.
///
/// THE REACH IS A `Command` TARGET, and ONLY a `Command` target. Always used
/// to be a second reach here, and it is gone: `gate::declare`/`revise` now
/// refuse a `Requires` check on an Always-bound item outright (ground 23),
/// so a live store should never hold one - and this function does not
/// special-case Always even defensively, because `command_bindings` below
/// only ever returns a `Command`-kind target in the first place. A binding
/// reaches the call when it reaches ANY segment of it (`shell::anchor_reaches`),
/// so `cd server && node --test x` and `ssh host "docker exec c ls"` are
/// reached like the bare command.
///
/// THE TRIGGER IS THE REACH, AND NOTHING ELSE COMPARES IT TO THE CALL.
/// `when` is not checked a SECOND time here, against the exact same
/// text the reach itself already matched - and that second comparison is
/// what quietly killed a second binding on the same item. MEASURED on the
/// owner's own store: `zwerm-noemt-altijd-een-model` is bound to TWO
/// commands, "Agent" and "Workflow", with `when: "Agent"`. So a call through
/// the "Workflow" binding reached this function (the binding matched), then
/// failed the second `when`-against-"Workflow" comparison and passed through
/// unwatched - silently, because the item's own text never changed and
/// nothing about it looked broken. The bindings already say exactly which
/// calls this rule watches, so ANY one of them reaching is the whole trigger;
/// `model::gate`'s ground 24 keeps the STORED `when` honest instead (it must
/// equal one of the bindings, or be a specific literal inside one - the inner
/// trigger below). The message quotes the binding that actually matched,
/// never a `when` that merely names a binding.
///
/// Matching is not `content.contains(when)` before ANY of this, or
/// "reagent(" tripped "agent(", a Grep call searching FOR the trigger text
/// tripped it on its own pattern (`a_grep_for_the_trigger_text_is_never_refused`
/// in `absent_guard/tests/conditional_reach.rs` reproduces this verbatim).
///
/// THE REQUIREMENT IS LOOKED FOR IN THE TRIGGERED COMMAND ONLY. It
/// is not satisfied by any of `required` anywhere in the call's flattened
/// input, and field showed the cost: `git log -- x.test.js && cd
/// server && node --test | tail` passed the rule that wants `node --test` to
/// carry a reporter, a timeout or a `.test.js` file, because the `.test.js`
/// belonged to the `git log`. Now every segment the trigger reaches must carry
/// one of `required` in its own unit (the command's text, its heredoc and its
/// last `cd` - `shell::Segment::unit`); a different command on the same line
/// answers nothing. A call with no command (an Agent or MCP call) is one
/// segment whose unit is the whole input, as before. A rule that needs the
/// OWNER's go is the exception: it reads the owner's own words, below.
///
/// THE INNER TRIGGER, the one case where `when` is read again.
/// A trigger that names none of the item's bindings (`model::gate::
/// requires_trigger_names_a_binding`) is a literal INSIDE the bound command -
/// "-p my-dev" inside an `ssh` call - and the write gate has already held it
/// to being specific enough (`model::gate::inner_trigger_is_specific`). Reach
/// is still the binding, so no second binding can go dead; the literal only
/// narrows which reached calls owe an answer, and it must sit in a REACHED
/// segment's unit (`shell::trigger_in_segment`), on token boundaries: "-p
/// my-dev" never matches "-p my-dev-old". A trigger ending in one `*` is a
/// prefix ("/thor*" finds "/thor-probe-eval").
///
/// AN INERT CALL is never refused here (`shell::is_inert_call`): `install.exe
/// --help` asks the program about itself and runs nothing, and `git push
/// --dry-run` or a PowerShell `-WhatIf` does what it says. The flag has to be
/// on the segment the rule reaches. A call that the tool itself ends at a
/// deadline answers a rule that asks for a bound on a loop (`shell::bounds_a_loop`),
/// and an exported variable of an earlier segment answers a requirement written
/// `NAME=` (`shell::env_before`), as the inline `NAME=value command` always did.
///
/// A TOOL'S PSEUDO-SEGMENT AND A SHELL WORD ARE TOLD APART (`shell::reaches_call`):
/// an anchor `grep` is the program, never the Grep tool, and the anchor `Agent`
/// is the tool, never a shell word `agent`.
pub fn find_requires_violation_in(
    items: &[LiveItem],
    segments: &[crate::shell::Segment],
    scope: Option<&[Option<String>]>,
    content: &str,
) -> Option<String> {
    find_requires_violation_owned(items, segments, scope, content, None)
}

/// The sentence every refusal of a rule that needs the owner's go carries: he
/// can change or lift the rule himself, in any session (`unpin_gate`).
pub const OWNER_CAN_CHANGE_IT: &str = "The owner can also change or lift this rule himself, in any session: when he asks \
     for that in his own message, revise the rule (mcp__thor__revise) and put his whole message, between double \
     quotes, in `because` - THOR checks the quote against what he typed in his last two messages.";

/// Where a live hook reads the owner's own words from: his last messages of
/// this session (`attest::owner_messages`), or why they cannot be read.
pub type OwnerWords<'a> = &'a dyn Fn() -> Result<Vec<String>, String>;

/// [`find_requires_violation_in`], with THE OWNER'S GO: a rule
/// marked `model::store::OWNER_APPROVAL_TAG` is answered only by the owner's
/// own words, read from `owner` - never by `content`, the call's own input. An
/// agent typing the marker in its call answers nothing; the owner saying it in
/// his own message, typed in this session within the last twelve hours, does. Words that cannot be
/// read refuse the call (fail closed), saying why. `owner` is read at most
/// once, and only when such a rule is reached. `None` (THOR's own trial, which
/// builds the call it tries): the call's content stands in for the owner's
/// words, so the trial still tries the check's shape.
pub fn find_requires_violation_owned(
    items: &[LiveItem],
    segments: &[crate::shell::Segment],
    scope: Option<&[Option<String>]>,
    content: &str,
    owner: Option<OwnerWords>,
) -> Option<String> {
    let said: std::cell::OnceCell<Result<Vec<String>, String>> = std::cell::OnceCell::new();
    let mut reasons: Vec<String> = Vec::new();
    for candidate in items {
        if !candidate.item.kind.can_fire() {
            continue;
        }
        let Some(check) = candidate.item.check.as_ref() else { continue };
        let Some((when, required)) = requires_pair(check) else { continue };
        let anchors = command_bindings(&candidate.item);
        let inner = !model::gate::requires_trigger_names_a_binding(when, &candidate.item.bindings);
        let triggered: Vec<(&str, &crate::shell::Segment, usize)> = segments
            .iter()
            .enumerate()
            .filter_map(|(i, segment)| {
                if !in_scope(&candidate.item, scope, i) {
                    return None;
                }
                let anchor = anchors.iter().find(|a| crate::shell::reaches_call(a, segment))?;
                if inner && !crate::shell::trigger_in_segment(segment, when) {
                    return None;
                }
                if crate::shell::is_inert_call(anchor, segment) {
                    return None;
                }
                // A tool call that holds only what the rule's exemption lists
                // owes no answer, and the owner's words are not read for it.
                if let Check::Requires { exempt, .. } = check {
                    if crate::shell::exempt_call(segment, exempt) {
                        return None;
                    }
                }
                Some((*anchor, segment, i))
            })
            .collect();
        let Some(&(first_anchor, _, _)) = triggered.first() else { continue };
        let mut anchor = first_anchor;
        if let (true, Some(owner)) = (model::store::is_owner_approval(&candidate.item), owner) {
            let trips = if inner { format!("{anchor:?} carrying {when:?}") } else { format!("{anchor:?}") };
            match said.get_or_init(owner) {
                Ok(messages) if messages.iter().any(|m| required.iter().any(|r| crate::attest::says_marker(m, r))) => continue,
                Ok(_) => {
                    let answers: Vec<String> = required.iter().map(|r| format!("{r:?}")).collect();
                    reasons.push(format!(
                        "[THOR] rule {} applies here: this call trips {trips} and needs the owner's explicit go - his own \
                         message, typed in this session within the last twelve hours, must say {}. Writing it in the call does not count, and \
                         neither does a subagent's hand-back or quoted text. Nothing was done. Ask the owner; once he has \
                         said it, run the call again. When you ask, show the exact word he has to type on its own line \
                         inside a fenced code block, so he can copy it with one click. {OWNER_CAN_CHANGE_IT} {}",
                        candidate.id,
                        answers.join(" or "),
                        candidate.item.text
                    ));
                    continue;
                }
                Err(why) => {
                    reasons.push(format!(
                        "[THOR] rule {} applies here: this call trips {trips} and needs the owner's explicit go, but THOR \
                         cannot read this session's transcript ({why}), so it cannot see one and refuses rather than guess. \
                         Nothing was done. Ask the owner to run it himself. {OWNER_CAN_CHANGE_IT} {}",
                        candidate.id, candidate.item.text
                    ));
                    continue;
                }
            }
        }
        let comments = shell_comments(content);
        let unanswered = triggered.iter().find(|(anchor, segment, at)| {
            if crate::shell::bounds_a_loop(anchor, segment) {
                return false;
            }
            let env = std::cell::OnceCell::new();
            // The call with the hyphens between letters taken out ("sub-agents"
            // says "subagents"); read only for a plain answer with no hyphen.
            let unhyphenated = std::cell::OnceCell::new();
            !required.iter().any(|r| {
                // Answers match without regard to case: READ-ONLY says read-only.
                let lower = r.to_lowercase();
                // A `key=value` answer on a tool call names one input field: it
                // must stand on token boundaries (`model=sonnet` is not
                // `model=sonnet2` or `xmodel=sonnet`).
                let field = segment.tool && crate::shell::field_token(r).is_some();
                let named = if field {
                    crate::shell::literal_at_boundary(&segment.fields.to_lowercase(), &lower)
                } else {
                    contains_ignoring_case(&segment.unit, &lower)
                    || contains_ignoring_case(&segment.unit_words, &lower)
                    || contains_ignoring_case(&comments, &lower)
                    || (r == crate::shell::ABSOLUTE_PATH_ANSWER
                        && (crate::shell::names_absolute_path(&segment.unit) || crate::shell::names_absolute_path(&segment.unit_words)))
                    || (!r.contains('-')
                        && unhyphenated
                            .get_or_init(|| {
                                crate::shell::without_word_hyphens(&format!("{}\n{}\n{comments}", segment.unit, segment.unit_words))
                            })
                            .to_lowercase()
                            .contains(lower.as_str()))
                    || r.strip_suffix('=').is_some_and(|name| {
                        env.get_or_init(|| crate::shell::env_before(segments, *at)).contains_key(name)
                    })
                };
                // A profile variable answers only when it points somewhere else
                // than the real profile.
                named
                    && !r.strip_suffix('=').is_some_and(|name| {
                        let env = env.get_or_init(|| crate::shell::env_before(segments, *at));
                        sets_the_real_profile(name, segment, env)
                    })
            })
        });
        let Some(&(unanswered_anchor, _, _)) = unanswered else { continue };
        anchor = unanswered_anchor;
        let answers: Vec<String> = required.iter().map(|r| format!("{r:?}")).collect();
        let trips = if inner { format!("{anchor:?} carrying {when:?}") } else { format!("{anchor:?}") };
        reasons.push(format!(
            "[THOR] rule {} applies here: this call trips {trips} and says none of {}. {} \
             Nothing was done. Add one and run the call again.",
            candidate.id,
            answers.join(" or "),
            candidate.item.text
        ));
    }
    all_reasons(reasons)
}

/// Whether `haystack` holds `lower_needle` (already lowercase), ignoring case.
pub(crate) fn contains_ignoring_case(haystack: &str, lower_needle: &str) -> bool {
    haystack.to_lowercase().contains(lower_needle)
}
