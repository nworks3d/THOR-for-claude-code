use super::*;

/// Ground 27: a real secret token anywhere a note keeps text: its text, its falsifier, its
/// key, a tag, the value of an anchor, or its check, so a token in a command anchor or a tag never goes into the log.
///
/// The log is append-only, a retract keeps history and the backup is that log
/// pushed to a remote, so a token that gets in can only be rotated, never
/// removed. See `crate::secrets` for the few high-precision shapes this
/// refuses and for what it deliberately leaves alone. There is NO argument
/// that bypasses it: a prefixed token of twenty characters or more has no
/// legitimate place in a note.
///
/// `existing` is the item before a revise (`None` for a new one). A field the
/// write leaves unchanged is not scanned again: history already holds it, and
/// refusing it would make a note that carries a token impossible to maintain
/// (a re-stamp, a tag edit). A changed field is scanned whole.
///
/// The refusal names the field and the shape, the four characters every token of that shape
/// starts with and its length, never a character of the value.
pub(crate) fn secret_ground(existing: Option<&Item>, item: &Item) -> Result<(), Refusal> {
    let check_text = |i: &Item| i.check.as_ref().and_then(|c| serde_json::to_string(c).ok());
    // Every place a note keeps text: the field's name, its value now, and whether the item
    // before this write already held that same value there.
    let mut fields: Vec<(&str, String, bool)> = Vec::new();
    fields.push(("text", item.text.clone(), existing.is_some_and(|e| e.text == item.text)));
    if let Some(f) = &item.falsifier {
        fields.push(("falsifier", f.clone(), existing.is_some_and(|e| e.falsifier.as_ref() == Some(f))));
    }
    if let Some(k) = &item.key {
        fields.push(("key", k.clone(), existing.is_some_and(|e| e.key.as_ref() == Some(k))));
    }
    for tag in &item.tags {
        fields.push(("tags", tag.clone(), existing.is_some_and(|e| e.tags.contains(tag))));
    }
    for binding in &item.bindings {
        if let Binding::Target { value, .. } = binding {
            fields.push(("anchor", value.clone(), existing.is_some_and(|e| e.bindings.contains(binding))));
        }
    }
    if let Some(check) = check_text(item) {
        fields.push(("check", check, existing.is_some_and(|e| e.check == item.check)));
    }
    let mut hits: Vec<String> = Vec::new();
    for (field, now, unchanged) in &fields {
        if *unchanged {
            continue;
        }
        for found in crate::secrets::find(now) {
            let hint = found.hint(now).map(|h| format!(" ({h})")).unwrap_or_default();
            hits.push(format!("the {field} holds a {}{hint}", found.shape));
        }
    }
    let Some(first) = hits.first() else { return Ok(()) };
    let more = if hits.len() > 1 { format!(" (and {} more)", hits.len() - 1) } else { String::new() };
    Err(Refusal::new(
        format!("this item looks like it carries a real secret: {first}{more}"),
        "store WHERE the secret lives (the file or the variable name, for example 'the STRIPE_KEY variable in .env'), \
         never its value; and if this value was real, rotate it now, because the log keeps every write and the daily \
         backup copies it, so a stored secret can never be removed. This is refused with no override",
    )
    .of_kind(RefusalKind::TextCarriesASecret))
}

/// `symbol_only_allowed` and `carried_bindings` are the two things about an
/// item this cannot see for itself: whether the symbol-only anchor it has was
/// already there, and WHICH bindings were already there (GROUND 25 below
/// needs the list, not a bool). Only `revise` knows either, and only `revise`
/// passes something other than the "nothing was already there" default
/// (`false`/`None`).
pub(crate) fn shape_problems(item: &Item, symbol_only_allowed: bool, carried_bindings: Option<&[Binding]>) -> Vec<Refusal> {
    let mut problems = Vec::new();
    // Ground 1, for both kinds that ever reach a gate. An item that was
    // ALREADY stored unbound (`carried_bindings` is `Some` and empty: only a
    // revise of a Rule or Orientation says so) stays correctable - the five
    // live orientations that predate this ground are never demoted.
    let carried_unbound = carried_bindings.is_some_and(<[Binding]>::is_empty);
    if item.kind.can_fire() && item.bindings.is_empty() && !carried_unbound {
        let kind = match item.kind {
            Kind::Orientation => "an Orientation",
            _ => "a Rule",
        };
        problems.push(Refusal::new(
            format!("{kind} with no binding can never fire"),
            "give it at least one binding: Moment(<action>), a Target, or Always",
        )
        .of_kind(RefusalKind::RuleWithNoBinding));
    }
    // Ground 26: a project binding reaches only a prompt in which the owner
    // types the project's name. It never reaches a tool call, so a weighted
    // item bound to nothing else looks protective and never guards the call it
    // is about (13 live items, 6 never served). Only a
    // binding NEW in this write is judged, so what is already stored is never
    // demoted.
    if is_weighted_project_only(item)
        && item.bindings.iter().any(|b| !carried_bindings.is_some_and(|carried| carried.contains(b)))
    {
        let weight = match item.severity {
            Some(Severity::Irreversible) => "irreversible",
            _ => "costly",
        };
        problems.push(Refusal::new(
            format!(
                "this item is {weight} but its only binding is the project name, which reaches you only when the owner \
                 types that name in a prompt - never at a tool call, a command or a file"
            ),
            "bind it to the file or command it is about, or to the moment it applies at; pin it (Always) only if it \
             must show at every session start, which costs tokens in every session; or set severity house_style if a \
             prompt that names the project is enough, or write it as a Report",
        )
        .of_kind(RefusalKind::WeightedItemBoundOnlyToAProject));
    }
    // Ground 20: an anchor that is ONLY a symbol is an anchor that never fires.
    //
    // A symbol binding reaches an item exactly when that word shows up in a
    // prompt as a whole token (see `serve::prompt`), which almost never
    // happens for a function name or a config key. MEASURED on the owner's own
    // store of 2369 fireable items 1794 had never once fired, and
    // 1067 of those - sixty percent of the whole silence - were anchored to a
    // symbol and nothing else. They were not wrong and not stale; they were
    // unreachable, and `decay` cannot see it because the anchor still resolves.
    //
    // Almost all of them arrived in one early import. Of everything written
    // since, six carry this shape - so this ground closes a door that is
    // already nearly shut, which is exactly when closing it is cheap.
    //
    // A symbol ALONGSIDE a path, a command or a moment is untouched: the symbol
    // adds a way in, it just may not be the only one.
    if item.kind.can_fire()
        && !symbol_only_allowed
        && !item.bindings.is_empty()
        && item.bindings.iter().all(|b| matches!(b, Binding::Target { kind: TargetKind::Symbol, .. }))
    {
        problems.push(Refusal::new(
            "every binding on this item is a symbol, and a symbol only reaches you when that exact word appears in a prompt",
            "anchor it to the file or the command the fact is really about, or bind it to the moment it applies at - keep the symbol beside that if you like, it just cannot be the only way in",
        ));
    }
    if item.kind.can_fire() && item.falsifier.as_deref().map(str::trim).unwrap_or("").is_empty() {
        problems.push(Refusal::new(
            format!("a {:?} has no falsifier - nothing says what observation would prove it wrong", item.kind),
            "add a falsifier: one sentence naming the observation that would make this fact false, or write it as a Report instead if it never goes stale",
        )
        .of_kind(RefusalKind::RuleOrOrientationWithoutFalsifier));
    }
    // THE TEETH QUESTION IS NOT ASKED HERE (the two tracks): a heavy or concrete
    // rule is not refused for lacking a check or a `no-literal:<why>` tag. Every
    // Rule/Orientation write goes through THOR's own trial instead (`serve::teeth`,
    // run by the MCP write tools): a tooth that bites puts it on the rule track,
    // and a rule with no working tooth becomes a note. A reason tag answers
    // nothing, so nothing here asks for one.
    // THE NOTE TRACK: an item THOR's trial put on the note track carries no
    // check - its tooth was tried and did not hold. A writer that keeps the
    // note label and hangs a check anyway skipped the trial that decides it.
    if item.tags.iter().any(|t| t == crate::store::TEETH_NOTE_TAG) && item.check.is_some() {
        problems.push(Refusal::new(
            format!(
                "an item on the note track carries no check - its tooth was tried and did not hold, yet this write \
                 keeps the '{}' label and hangs a check",
                crate::store::TEETH_NOTE_TAG
            ),
            "write it through remember/revise so THOR can try the new one",
        )
        .of_kind(RefusalKind::NoteCarriesACheck));
    }
    // THE FRICTION THIS REWORDING CLOSES, measured across three independent
    // sessions this refusal cost about seventeen rewrites in
    // one day (eleven in one session, two in another, four in a third - two
    // of those four over by exactly one and two characters). Every one was a
    // full round trip: compose, get refused, count the text by hand, reword,
    // resend. The LIMIT is not the defect - see MAX_TEXT_CHARS's own doc
    // comment, and `serve::render`'s module doc comment for why 300 is
    // exactly `MAX_ITEMS` items to a 1200-character block - the defect was a
    // refusal that named neither how far over nor why the number is what it
    // is, and offered no move cheaper than reading the whole text again.
    if item.kind.can_fire() {
        let len = item.text.chars().count();
        if len > MAX_TEXT_CHARS {
            let over = len - MAX_TEXT_CHARS;
            let overflow =
                if over == 1 { "one character over".to_string() } else { format!("{over} characters over") };
            let mut fix = String::new();
            // A cheapest-cut hint only earns its keep close to the limit -
            // past a fifth over, the honest fix is "shorten it", and naming
            // a last sentence that saves 5% of a 600-character text is not a
            // one-edit fix.
            if over <= MAX_TEXT_CHARS / 5 {
                match last_sentence_cut(&item.text) {
                    Some((dropped, kept)) => fix.push_str(&format!(
                        "cheapest cut: the last sentence is {dropped} characters - dropping it lands the \
                         text at {kept} characters. "
                    )),
                    // Never claim a cut that is not there: one sentence has
                    // nothing to drop, and pretending otherwise is exactly
                    // the kind of refusal this rewording exists to stop.
                    None => fix.push_str(
                        "this text is one sentence, so there is no sentence to cut - shorten it directly \
                         instead. ",
                    ),
                }
            }
            fix.push_str(&format!(
                "shorten the text to at most {MAX_TEXT_CHARS} characters; move the reasoning into a Report \
                 instead"
            ));
            problems.push(Refusal::new(
                format!(
                    "the text is {len} characters, {overflow} the {MAX_TEXT_CHARS}-character limit for a \
                     {:?} - a served note shares a block that holds {MAX_ITEMS} of them, so {MAX_TEXT_CHARS} \
                     is its share of that budget",
                    item.kind
                ),
                fix,
            )
            .of_kind(RefusalKind::TextOverCharLimit));
        }
    }
    // GROUND 25: a NEW Moment binding to an action nothing in `serve` ever
    // produces would never fire - see `DEAD_MOMENTS`'s own doc comment for
    // which ones and why
    // of `Answer`/`ClaimDone`, has no caller anywhere in `serve` outside its
    // own tests). Refused only when the binding is genuinely new: an item
    // that already carried it before this call (a revise correcting
    // something else about the item) stays correctable, the same
    // grandfather ground 20 already gives an existing symbol-only anchor -
    // locking an item out of every future correction would be worse than
    // the silence this ground exists to stop growing.
    for binding in &item.bindings {
        let Binding::Moment(action) = binding else { continue };
        if !is_dead_moment(*action) {
            continue;
        }
        if carried_bindings.is_some_and(|carried| carried.contains(binding)) {
            continue;
        }
        problems.push(Refusal::new(
            format!("this item binds to the moment {action:?}, but nothing in serve ever fires it"),
            "bind it to Always, a command or a file instead - a Moment binding only ever reaches you through a producer that actually runs, and this one has none",
        ));
    }
    problems
}

/// Several shape problems as one refusal, numbered, so a writer fixes them in
/// a single pass instead of discovering them one attempt at a time.
pub(crate) fn combined(problems: Vec<Refusal>) -> Refusal {
    let count = problems.len();
    // Both halves carry every entry, and the PROBLEM half carries the original
    // problem sentences verbatim. The combined refusal
    // carries the lowest `RefusalKind` of its parts, so a caller that counts
    // refusals by ground still counts a multi-problem item once. Only
    // `shape_problems`'s own independent grounds reach here, and none of
    // them interpolates a user-supplied value (ground 25's `{action:?}` is
    // a closed enum's own Debug spelling, never arbitrary text).
    let problems_text: Vec<String> =
        problems.iter().enumerate().map(|(i, r)| format!("({}) {}", i + 1, r.problem)).collect();
    let fixes_text: Vec<String> =
        problems.iter().enumerate().map(|(i, r)| format!("({}) {}", i + 1, r.fix)).collect();
    let first_ground = problems.iter().map(|r| r.kind).min().unwrap_or_default();
    Refusal::new(
        format!("this item has {count} problems, all fixable in one pass: {}", problems_text.join("; ")),
        fixes_text.join("; "),
    )
    .of_kind(first_ground)
}
