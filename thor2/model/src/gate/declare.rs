use super::*;

/// The problem ground 21 refuses with, as a constant.
///
/// The gate is handed an `Item` and nothing else - it cannot see the store, so
/// it can name the RULE but never the scopes that actually exist. A layer that
/// CAN see the store matches on this to append them, which is the difference
/// between a refusal costing one more call and costing three (refuse, look up,
/// write again). Anything that matches on this string must use this constant,
/// so rewording the refusal can never silently unhook the list.
pub const NO_SCOPE_PROBLEM: &str = "this is archive material with no scope, so it joins the unscoped pile: it belongs to no collection, and opening one will never show it";

pub fn declare(item: &Item) -> Result<(), Refusal> {
    secret_ground(None, item)?;
    declare_carried(item)
}

/// `declare` for an item that is ALREADY in the store, whose words are not
/// being written again: archiving a dead rule, restoring one. Every ground
/// except the secret scan - history keeps what it holds, and refusing to
/// archive a note over a token it carried before the scan existed would only
/// leave a dead rule live.
pub fn declare_carried(item: &Item) -> Result<(), Refusal> {
    teeth_answer_contradictions(None, item)?;
    // Both are said in ONE refusal, as a revise does: a note that
    // was too long AND had a check whose literal its text did not name was refused for the
    // first, rewritten, and then refused for the second.
    match (declare_inner(item, false, false, None), a4_ground(None, item, None)) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(only), Ok(())) | (Ok(()), Err(only)) => Err(only),
        (Err(first), Err(second)) => Err(Refusal::new(
            format!("this item has more than one problem: (1) {}; (2) {}", first.problem, second.problem),
            format!("fix both in one call: (1) {}; (2) {}", first.fix, second.fix),
        )),
    }
}

/// Whether `check` is one that can REFUSE a write or a call on its own:
/// forbidden, absent, absent_all or requires. `contains` and `path_exists`
/// only prove that something is still there; they never stop anything.
pub fn is_refusing_check(check: Option<&Check>) -> bool {
    matches!(
        check,
        Some(Check::Forbidden { .. }) | Some(Check::Absent { .. }) | Some(Check::AbsentAll { .. }) | Some(Check::Requires { .. })
    )
}

/// The written reason on an item that nothing can catch its mistake
/// (`no-literal:<why>` or `no-catch-on-command:<why>`), if it carries one.
pub fn teeth_reason_tag(item: &Item) -> Option<&str> {
    item.tags.iter().map(String::as_str).find(|tag| is_teeth_reason_tag(tag))
}

/// Whether `tag` is a written reason that nothing can catch the mistake
/// (`no-literal:<why>` or `no-catch-on-command:<why>`).
pub fn is_teeth_reason_tag(tag: &str) -> bool {
    matches!(crate::store::teeth_answer(tag), Some(crate::store::TeethAnswer::Reasoned(r)) if !r.is_empty())
        || matches!(command_teeth_answer(tag), Some(crate::store::TeethAnswer::Reasoned(r)) if !r.is_empty())
}

/// Two shapes a write may not INTRODUCE, both measured in a
/// fresh evaluation that could not file its report. `existing` is the item
/// before a revise (`None` for a new item); a shape it already carried is
/// left alone, so correcting an older item never costs a round trip over a
/// question it answered before this existed.
///
/// A CHECK AND "NOTHING CAN CATCH THIS" AT ONCE. A rule carrying a check that
/// refuses (forbidden, absent, absent_all, requires) and a reason tag saying
/// no text can catch its mistake contradicts itself: one of the two is wrong.
/// Measured: a session hung a requires check on a rule and kept, beside it,
/// a reason saying the bare call is legitimate; the filing gate took the
/// reason and never looked at the check. The writer has to pick one.
///
/// AN OPEN POINT TAGGED ONTO THE RULE ITSELF. An open point is a separate
/// Report (`crate::store::OPEN_POINT_TAG`); a tag `open:<id>:...` on the rule
/// looks like one and counts for nothing. Measured: a session did exactly
/// that on four rules and was refused again for all four, with no word on
/// why. Refused here, saying what does count: THOR writes and
/// closes open points itself, so the way on is to settle the rule.
pub(crate) fn teeth_answer_contradictions(existing: Option<&Item>, updated: &Item) -> Result<(), Refusal> {
    let is_new = |tag: &str| existing.is_none_or(|e| !e.tags.iter().any(|t| t == tag));
    if updated.kind != Kind::Report {
        if let Some(tag) = updated.tags.iter().find(|t| {
            (t.starts_with("open:") || t.starts_with("open-point:") || t.as_str() == crate::store::OPEN_POINT_TAG)
                && is_new(t)
        }) {
            return Err(Refusal::new(
                format!("the tag '{tag}' looks like an open point, but an open point is never a tag on the rule itself"),
                "leave the rule's tags alone. Open points are written and closed by THOR itself, when its own trial \
                 finds a rule held by something only the owner can lift - nobody files one. Settle the rule instead: \
                 run THOR's trial on it (revise with only the rule's id) and make the one fix it names; the \
                 evaluation's start note says how for each rule on its lists",
            ));
        }
    }
    // A contains check counts as one that catches its mistake here too (step
    // 26, field test 2): b-2a644 kept a proven contains check beside a reason
    // saying nothing can catch its mistake, while a-2eeb was refused for the
    // same pair with a requires check.
    let guards = |check: Option<&Check>| is_refusing_check(check) || matches!(check, Some(Check::Contains { .. }));
    // THE OWNER'S GO is a property of a requires check: the tag
    // on anything else would say something no guard does.
    if updated.tags.iter().any(|t| t == crate::store::OWNER_APPROVAL_TAG)
        && !(updated.kind.can_fire() && matches!(updated.check, Some(Check::Requires { .. })))
    {
        return Err(Refusal::new(
            format!(
                "the tag '{}' marks a requires check whose answer only the owner gives, and this item carries no requires check",
                crate::store::OWNER_APPROVAL_TAG
            ),
            "give the rule a requires check (check_kind requires, the trigger as check_path or its command binding, the marker the owner says as check_literal), or drop the tag. To take the whole rule down on the owner's own words, one call is enough: retract it with his whole message between double quotes in the reason; clearing its check first is not needed",
        ));
    }
    if updated.kind.can_fire() && guards(updated.check.as_ref()) {
        if let Some(reason) = teeth_reason_tag(updated) {
            // A pair the item already carried is left alone only by a write
            // that leaves its TEXT as it was (a pin, a binding, THOR's own
            // verdict): a reword is held to the pair like any other write
            // (the gate must not run only when a revise touched the
            // check or the tags).
            let carried = existing.is_some_and(|e| {
                guards(e.check.as_ref()) && teeth_reason_tag(e).is_some() && e.text == updated.text
            });
            if !carried {
                return Err(Refusal::new(
                    format!(
                        "this item carries a check that refuses AND the tag '{reason}' saying nothing can catch its \
                         mistake - one of the two is wrong"
                    ),
                    "keep the check and drop the reason tag (a wired check that has not met a real call yet is \
                     carried by an open point), or clear the check with clear_check and a because that says why it \
                     cannot work, and keep the reason",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn declare_inner(
    item: &Item,
    symbol_only_allowed: bool,
    unscoped_allowed: bool,
    carried_bindings: Option<&[Binding]>,
) -> Result<(), Refusal> {
    let problems = shape_problems(item, symbol_only_allowed, carried_bindings);
    match problems.len() {
        0 => {}
        1 => return Err(problems.into_iter().next().expect("length checked")),
        _ => return Err(combined(problems)),
    }
    if item.kind != Kind::Report && item.expires.is_some() {
        // Only a Report has a short operational life. The other three last until
        // someone revises them, so an expiry on them is a slow silent deletion.
        let why = match item.kind {
            Kind::Rule => "rules never expire",
            _ => "it lasts until it is revised",
        };
        return Err(Refusal::new(
            format!(
                "a {:?} carries an expires date, but {why}",
                item.kind
            ),
            "drop expires and revise it when it changes; only a Report may expire",
        )
        .of_kind(RefusalKind::ExpiresOnAKindThatNeverExpires));
    }
    if matches!(item.kind, Kind::Report | Kind::Chunk) && !item.bindings.is_empty() {
        return Err(Refusal::new(
            format!("a {:?} carries a binding, but archive material may never reach a gate", item.kind),
            "drop the binding (Moment, Target and Always are all refused here) - archive material is found by searching, never served at a moment of action",
        )
        .of_kind(RefusalKind::ArchiveKindWithABinding));
    }
    // The char limit exists so text stays readable "at the moment of
    // action" (see MAX_TEXT_CHARS's own doc comment) - which is exactly
    // Kind::can_fire's definition of "reaches a gate", so this reuses it
    // rather than re-listing Rule/Orientation itself.
    // GROUND 11: a line number is a snapshot of the file's shape at write
    // time, and the file keeps moving. Measured on 3 real cases, all 3 were
    // wrong within a week (a fact named line 93; the truth was line 95; a
    // correction to line 94 was also wrong) - nothing warned before this.
    // Gated on `can_fire` for the same reason ground 4 and ground 10 are:
    // required exactly for the two kinds that ever reach a gate, never
    // re-listed as Rule/Orientation itself.
    if item.kind.can_fire() {
        if let Some(reference) = find_line_number_reference(&item.text) {
            return Err(Refusal::new(
                format!("the text names a specific line number ('{reference}'), which rots as soon as the file's line count changes"),
                "name the location by symbol (function, struct or command name) or with a short quoted unique string from that line instead of a line number",
            ));
        }
    }
    // GROUND 19: a fact with no project is served in EVERY project, so it may
    // not name a file that exists in only one. Measured, and the reason this
    // ground exists: the owner's store held 421 global rules and orientations,
    // among them ones naming `lib.rs`, `thor/src/cli.rs`, `main.rs` and
    // `serve/src/lookup.rs`. Every one was written while working inside THOR's
    // own checkout, and every one was then handed to a session in an unrelated
    // project as general truth. Nothing warned, because a global item is
    // exactly the item no project filter can ever scope out.
    //
    // The way out is a project, never a rephrase: naming the repository the
    // file belongs to is what makes the fact true again. Gated on `can_fire`
    // like grounds 4, 10, 11 and 12 - archive material is found by searching,
    // never served unprompted, so it is not this ground's problem.
    if item.kind.can_fire() && item.project.is_none() {
        if let Some(named) = find_source_file_reference(&item.text) {
            return Err(Refusal::new(
                format!(
                    "this item has no project, so it is served in every project, but its text names the source file '{named}', which exists in only one"
                ),
                "give it the project that file belongs to; if the fact really is true everywhere, say what it means without naming one repository's source",
            ));
        }
        // The ANCHOR, not only the text. the same day
        // this ground shipped: a global rule about `revise` carried no
        // filename in its words but was anchored at `model/src/store/mod.rs`, and
        // sailed straight through. An anchor is worse than a mention, because
        // it is the thing that decides WHERE the item fires - a global item
        // anchored at `src/main.rs` fires in every project that happens to
        // have one. Measured the same day: 27 live global items were anchored
        // this way, against 2 the text half caught.
        for binding in &item.bindings {
            let Binding::Target { kind: TargetKind::Path, value } = binding else { continue };
            if let Some(named) = source_file_in_token(value) {
                return Err(Refusal::new(
                    format!(
                        "this item has no project, so it is served in every project, but it is anchored at the source file '{named}', which exists in only one"
                    ),
                    "give it the project that file belongs to; an anchor decides where an item fires, so a global one fires in every repository that happens to have a file by that name",
                ));
            }
        }
    }
    // GROUND 21: archive material with no scope falls on a pile nobody opens.
    //
    // which is why this ground
    // exists: 603 of 2134 reports carried no scope at all. They are not lost -
    // a search still finds them - but they belong to no collection, so opening
    // a scope will never show them and a person browsing what they know will
    // never meet them. The scope field is optional at the tool surface and
    // nothing fills it in, so "forgot to say where this goes" was the default
    // outcome of every write rather than the exception.
    //
    // The complement of ground 19, and deliberately the opposite gate: that one
    // governs what may FIRE everywhere, this one governs what must be FILED.
    // A Rule or Orientation may still be global - a standing rule that holds in
    // every project is the whole point of the guard lane - so this is gated on
    // `!can_fire()` exactly where ground 19 is gated on `can_fire()`.
    //
    // `unscoped_allowed` grandfathers what is already stored, for the same
    // reason ground 19 lets a global item be revised into a scoped one: 603
    // items that could not be corrected without first being deleted would be
    // worse than the defect.
    //
    // A Lookup is exempt when it carries a key, because a register announces
    // its scope through the FIRST WORD of that key - that is how the catalogue
    // and the scope listing both read it. Demanding a project as well would
    // create a second place to say the same thing, and two places to say one
    // thing is one place to disagree.
    let filed_by_key = item.kind == Kind::Lookup
        && item.key.as_deref().map(str::trim).is_some_and(|k| !k.is_empty());
    // A second exemption, narrower still: `crate::store::OWNER_SETUP_ANSWERS_ID`
    // may be declared with no project at all, and no other id gets this.
    //
    // Why: in a sandbox on the real
    // binaries: a freshly installed store carries the seeded first-session
    // note (`crate::store::SETUP_NOTE_ID`) and nothing else. `serve::
    // setup_debt` holds every Stop until this exact id exists as a live
    // item, and ground 27's own `retract` below refuses letting the note go
    // until it does - both waiting on the one write this ground, unexempted,
    // refused outright, because a brand-new store has declared no project
    // yet and therefore holds zero scopes. The write the two guards above
    // jointly demand was the one write a fresh install could not accept
    // without first asking the owner to invent a collection name - friction
    // at the exact moment setup has to be frictionless, and indistinguishable
    // from this gate contradicting itself.
    //
    // This id is not archive material drifting toward the unscoped pile
    // ground 21 exists to empty: it is the answer to a question THIS TOOL
    // asked, and it is asked on the one store state - freshly installed,
    // before the owner has named a single project - where no scope could
    // possibly exist yet to file it under. Exempting it by id, the same way
    // a Lookup is exempt by key, costs nothing this ground was built to
    // prevent: every OTHER Report still needs a scope, and this one item
    // stays exactly as findable by id and by search as any other.
    let is_the_setup_answer = item.id == crate::store::OWNER_SETUP_ANSWERS_ID || item.id == crate::store::ORDER_ANSWER_ID;
    // A third, as narrow: the outcome Report of a THOR bug candidate is about
    // THOR itself (`crate::store::is_thor_bug_outcome`).
    let is_a_thor_bug_outcome = crate::store::is_thor_bug_outcome(item);
    if !item.kind.can_fire()
        && !unscoped_allowed
        && !filed_by_key
        && !is_the_setup_answer
        && !is_a_thor_bug_outcome
        && item.project.as_deref().map(str::trim).unwrap_or("").is_empty()
    {
        return Err(Refusal::new(
            NO_SCOPE_PROBLEM,
            "give it a scope - pick the one it belongs to from the scopes that already exist. If none fits, ask the owner whether this needs a new scope and what to call it; never invent one on his behalf",
        ));
    }
    // GROUND 10: a Rule/Orientation never expires by design (ground 2), which
    // is exactly where staleness has nowhere else to hide - a detector that
    // decides at READ time whether such a fact has gone stale depends on a
    // model choosing to look, and that was measured at 0 of 20 independently.
    // A falsifier is filled in at WRITE time instead, so it travels with the
    // fact regardless of whether anything ever reads it back. Reuses
    // `Kind::can_fire` for the same reason the char limit above does: this is
    // required exactly for the two kinds that ever reach a gate, never
    // re-listed as Rule/Orientation itself. A Report/Lookup/Chunk may still
    // carry one (see `revise`'s field-preservation check below) but is never
    // required to: a Report already has its own expiry, and a Lookup/Chunk is
    // an archive fact answered by an explicit request, not a standing claim.
    // GROUND 12: a check is a claim that an item can be proven CURRENT right
    // now, and only a Rule or Orientation is ever served at a gate where
    // "is this still current" matters - the same reason ground 3 refuses a
    // binding on archive material. Reuses `Kind::can_fire` rather than
    // re-listing Rule/Orientation (or their complement) a second time, for
    // the same reason ground 4/10/11 above do.
    if item.check.is_some() && !item.kind.can_fire() {
        return Err(Refusal::new(
            format!("a {:?} carries a check, but only a kind that can fire may carry one", item.kind),
            "drop the check, or make this a Rule/Orientation if it needs to be provably current at a gate",
        ));
    }
    if let Some(check) = &item.check {
        check_check(check)?;
    }
    // GROUND 23: a `requires` check bound Always has no command or tool for
    // its own trigger to compare against.
    //
    // Without this ground, Always would be a second reach for this check kind,
    // narrowed by matching the trigger against the call's OWN WORDS - and that
    // narrowing is exactly what lets a Grep call searching for the
    // trigger text trip the very rule watching for it, and a comment merely
    // mentioning the trigger trip it too (see `serve::absent_guard::
    // find_requires_violation_in`'s own doc comment for both, reproduced as
    // tests). The fix removed that content match entirely: reach and trigger
    // are now decided the SAME way a Command anchor already is, against the
    // real command or the tool's own name - and Always names neither. Bound
    // Always, this check would either never fire (nothing left to narrow
    // with) or fire on every single call, and neither is a rule anyone meant
    // to write, so the shape is refused outright rather than silently built.
    if matches!(item.check, Some(Check::Requires { .. }))
        && item.bindings.iter().any(|b| matches!(b, Binding::Always))
    {
        return Err(Refusal::new(
            "a requires check is bound Always, but Always names no command or tool for its trigger to compare against",
            "bind it to the command or tool it is about instead - a Target of kind Command naming the exact command or subcommand, or (for a tool with no sub-command of its own) the tool's own bare name",
        ));
    }
    // GROUND 24: a `requires` check's own trigger must equal one of the
    // item's OWN Command bindings, or be a specific literal inside one (the
    // last paragraph below) - anything else names a phantom.
    //
    // Ground 23 just above already forces every `Requires` check onto a
    // Command binding, and the serve-time guard (`serve::absent_guard::
    // find_requires_violation_in`) now decides REACH entirely from those
    // bindings - `when` is never compared against a real call at all any
    // more (see that function's own doc comment). MEASURED on the owner's
    // own store before that fix: `zwerm-noemt-altijd-een-model` is bound to
    // TWO commands ("Agent" and "Workflow") but triggered by "Agent" alone;
    // back when the guard still compared `when` against the call a SECOND
    // time, only the "Agent" spelling could ever pass that comparison, so
    // the "Workflow" binding was reachable in name only - a call through it
    // was never actually watched. Splitting the rule into two, one trigger
    // each, is not the way out either: the near-duplicate gate refuses a
    // second rule whose text says the same thing.
    //
    // The guard no longer has that second comparison to get wrong, but the
    // STORED trigger can still say something the item is not bound to at
    // all, which is its own kind of lie: `when` is read by a person deciding
    // whether this rule applies, and a trigger naming a binding the item
    // does not carry points them at a call this rule will never actually
    // see. So this ground keeps the trigger honest instead: it must equal
    // one of the item's own Command bindings, compared the same NORMALISED
    // way `serve::absent_guard::command_anchor_names` already tokenises its
    // own (looser, prefix) comparison - split on whitespace, lowercased -
    // but this is EXACT equality of the whole word sequence, never a prefix:
    // the question here is "does the trigger literally name one of the
    // bindings", never "would it match a real invocation of one" (that
    // looser question stays the guard's own, at serve time).
    //
    // Reimplemented here rather than shared: `model` cannot depend on
    // `serve` (the dependency the other three crates all take runs the
    // opposite way - see `serve/Cargo.toml`), so `same_trigger_words` below
    // is its own small comparison, not a call into `command_anchor_names`.
    //
    // THE INNER TRIGGER. Equal to a binding was the only shape
    // allowed, and it made one real catch impossible: "a dev compose run
    // over ssh must name the dev compose file". The call that runs is `ssh`;
    // the only thing marking it as the dev stack is a literal deep inside it
    // ("-p <dev project>"), and no binding can say that. So a trigger that
    // names none of the bindings is now read as a literal INSIDE the bound
    // command: the rule stays bound to `ssh`, and demands its answers only
    // from a call that carries the literal (`serve::absent_guard::
    // find_requires_violation_in`). Such a trigger must be specific enough to
    // mean something inside a command - see `inner_trigger_is_specific` -
    // and the item still needs a Command binding for it to live in.
    // GROUND 24b: an exemption of a `requires` check is the owner's choice to
    // let some calls through, so it says so in the text: each token reads
    // `field=value`, at least one has a value (otherwise no call can ever be
    // exempt), and every value is named in the rule's own text.
    if let Some(Check::Requires { exempt, .. }) = &item.check {
        let mut with_value = false;
        for token in exempt {
            let Some((field, value)) = crate::shell::exempt_token(token) else {
                return Err(Refusal::new(
                    format!("a requires check's exemption entry '{token}' is not 'field=value'"),
                    "write each exemption as the tool's input field, an equals sign and the allowed value (for example 'to=me@example.test'), or 'field=' alone for a field that must be absent or empty",
                ));
            };
            if value.is_empty() {
                continue;
            }
            with_value = true;
            if !literal_is_named(&item.text, value) {
                return Err(Refusal::new(
                    format!(
                        "this requires check lets a call through when '{field}' holds '{}', but the rule's own text does not name that value",
                        shown_literal(value)
                    ),
                    format!("say in the text which '{field}' value passes without the answer (name '{}'), or drop the exemption", shown_literal(value)),
                ));
            }
        }
        if !exempt.is_empty() && !with_value {
            return Err(Refusal::new(
                "a requires check's exemption names only empty values, so no call could ever be exempt",
                "give at least one 'field=value' with a value, or drop the exemption",
            ));
        }
    }
    if let Some(Check::Requires { when, .. }) = &item.check {
        let has_command_binding =
            item.bindings.iter().any(|b| matches!(b, Binding::Target { kind: TargetKind::Command, .. }));
        if !has_command_binding {
            return Err(Refusal::new(
                "a requires check has no Command binding, so no call can ever reach it",
                "bind it to the command or tool it is about - a Target of kind Command naming the exact command or subcommand, or the tool's own bare name",
            ));
        }
        // THE STAR: an inner trigger ending in ONE `*` is a
        // prefix at the guard (`serve::shell::trigger_in`) - "/thor*" finds
        // "/thor-probe-eval", which the token boundaries otherwise keep
        // apart from "/thor". Only there, only once: a star anywhere else is
        // no prefix the guard can read, and a stem that is itself one of the
        // bindings would pick out every call on that binding.
        let stars = when.matches('*').count();
        if stars > 0 {
            let trimmed = when.trim();
            if stars > 1 || !trimmed.ends_with('*') {
                return Err(Refusal::new(
                    format!("a requires trigger '{when}' carries a * somewhere other than once, at its very end"),
                    "a requires trigger may carry one * and only as its last character: /thor* means any name that starts with /thor",
                ));
            }
            let stem = trimmed.trim_end_matches('*').trim();
            if requires_trigger_names_a_binding(stem, &item.bindings) {
                return Err(Refusal::new(
                    format!(
                        "a requires trigger '{when}' is one of this item's own bindings with a * after it, so it \
                         picks out every call on that binding"
                    ),
                    "drop the * to watch every call on that binding, or name a literal inside the command followed by * (e.g. '/thor*')",
                ));
            }
        }
        if !requires_trigger_names_a_binding(when, &item.bindings) && !inner_trigger_is_specific(when) {
            return Err(Refusal::new(
                format!(
                    "a requires check's trigger '{when}' names none of this item's own Command bindings, and as a \
                     literal inside the bound command it is not specific enough - one plain word, or under four \
                     characters, picks out far more calls than the one meant"
                ),
                "the trigger must name one of the commands or tools this rule is bound to, or be a literal that only the calls meant carry inside that command: two or more words, or a flag, name or path with a digit or punctuation in it (e.g. '-p my-dev', 'compose.dev.yml')",
            ));
        }
    }
    if item.kind == Kind::Lookup && item.key.is_none() {
        return Err(Refusal::new(
            "a Lookup has no key",
            "give it a key - a Lookup is only ever served in answer to an explicit request for that key",
        )
        .of_kind(RefusalKind::LookupWithoutKey));
    }
    for binding in &item.bindings {
        // A binding the item already carried is not judged again: a revise that
        // leaves the bindings alone (a text-only change) must never refuse over
        // the shape of an anchor that was accepted when it was written, for
        // example a file at the top of the project folder.
        if carried_bindings.is_some_and(|carried| carried.contains(binding)) {
            continue;
        }
        if let Binding::Target { kind, value } = binding {
            check_target_binding(*kind, value)?;
            if *kind == TargetKind::Command {
                crate::shell::check_helper_condition(value, item.check.is_some()).map_err(|problem| {
                    Refusal::new(problem, "bind the tool by its bare name, or write the condition as `<tool> <field>=<helper>` on an item without a check")
                })?;
            }
        }
    }
    Ok(())
}
