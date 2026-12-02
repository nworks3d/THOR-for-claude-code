use super::*;

/// What the body becomes: replaced wholesale, added to, or patched in one
/// place. Exactly one of the three, or none at all.
///
/// WHY THE SMALL EDITS EXIST. Replacing the whole body was the only way to
/// correct anything, so fixing one word in a 290-character rule meant
/// retyping all 290 and only then finding out whether the result still fit
/// the limit. That is friction on precisely the act this memory most needs
/// to be easy, and it is why corrections got skipped in favour of storing a
/// second copy - the exact defect `correct-instead-of-duplicating` exists to
/// prevent.
///
/// Nothing here bypasses anything: the result is handed to the same gate,
/// so the length limit, the typography rules and every other ground still
/// apply to what comes out.
pub(crate) fn edited_text(current: &str, args: &ReviseArgs) -> Result<String, String> {
    let given: Vec<&str> = [("text", args.text.is_some()), ("append", args.append.is_some()), ("replace_from", args.replace_from.is_some())]
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| name)
        .collect();
    if given.len() > 1 {
        return Err(format!(
            "this call gave {} together, but a revise changes the body in exactly one way: text (the \
             whole new body), append (words added to the end) or replace_from with replace_to (one \
             phrase swapped). Nothing was changed. To do both, make two revise calls one after the \
             other, or put the whole result in text - read the current body with get first.",
            given.join(" and ")
        ));
    }
    if args.replace_to.is_some() && args.replace_from.is_none() {
        return Err(
            "replace_to was given without replace_from, so there is nothing to swap. Nothing was changed. \
             Pass replace_from with the phrase to find, or use text for a whole new body or append to add to the end."
                .to_string(),
        );
    }
    if let Some(t) = &args.text {
        return Ok(t.clone());
    }
    if let Some(extra) = &args.append {
        let extra = extra.trim();
        if extra.is_empty() {
            return Err("append with nothing to add - omit it, or pass the words".to_string());
        }
        return Ok(format!("{} {extra}", current.trim_end()));
    }
    if let Some(from) = &args.replace_from {
        let Some(to) = &args.replace_to else {
            return Err("replace_from needs replace_to - pass an empty string to delete".to_string());
        };
        if from.is_empty() {
            return Err("replace_from cannot be empty - it would match at every position".to_string());
        }
        // A substring that is not there would make this a silent no-op that
        // still reports success, which is the worst kind of edit: the caller
        // believes the correction landed.
        if !current.contains(from.as_str()) {
            return Err(format!(
                "{from:?} is not in this item's text, so there is nothing to replace - read it \
                 with get first"
            ));
        }
        return Ok(current.replacen(from.as_str(), to, 1));
    }
    Ok(current.to_string())
}

/// Merges a `clear_<field>` boolean into that field's own raw argument, so
/// `revise` below reads exactly what it always read - `None` keeps the
/// field, `Some("")` (or whitespace) clears it, `Some(v)` replaces it -
/// whichever of the two ways asked for it. The flag is never a second
/// clearing mechanism: it is turned into the SAME `Some("")` the empty
/// string has always meant, right here, before the one `match` per field in
/// `revise` (and the `is_clear` check beside it) ever sees either.
///
/// Why: bitten twice: the
/// empty-string clear `ReviseArgs`' own doc comments have always documented
/// does not survive an assistant's tool-call layer - the argument is dropped
/// before this server ever sees it (it arrives as though never mentioned, or
/// the call itself is rejected), and a literal `'""'` arrives as two quote
/// characters, not an empty value. So the one documented way to clear a
/// field was never actually reachable from an assistant, and both sessions
/// gave up, retracted the rule they meant to correct, and stored a fresh one
/// with no check - silently losing its history instead of fixing it. A plain
/// JSON boolean survives every tool-call layer this crate has measured a
/// string getting dropped by, which is the whole reason the six `clear_*`
/// fields exist.
///
/// Refused, naming both `field` and `flag_name`, when `flag` is true and
/// `value` is real (non-empty, non-whitespace): asking to both clear a field
/// and set it to something is a contradiction, never a "last one wins".
pub(crate) fn merge_clear_flag(field: &str, flag_name: &str, value: Option<&str>, flag: bool) -> Result<Option<String>, String> {
    if !flag {
        return Ok(value.map(str::to_string));
    }
    if let Some(v) = value {
        if !v.trim().is_empty() {
            return Err(format!(
                "invalid '{field}': {flag_name} was true but '{field}' was also given as {v:?} - \
                 give one or the other, never both"
            ));
        }
    }
    Ok(Some(String::new()))
}

/// One binding in the words a revise reply uses.
pub(crate) fn binding_words(binding: &Binding) -> String {
    match binding {
        Binding::Always => "always".to_string(),
        Binding::Moment(moment) => format!("moment {}", moment.as_str()),
        Binding::Target { kind, value } => format!("target {kind:?} {value}"),
    }
}

/// What a revise did to the binding list, for its reply: a call that gave `moments`, `targets`
/// or `always` replaces the whole list (`moments: []` removes every moment and, with no
/// `targets` given, every target too), and the reply says more than only "revised". `None` when
/// no binding field was given and nothing changed.
pub(crate) fn bindings_change_note(before: &[Binding], after: &[Binding], given: bool) -> Option<String> {
    let removed: Vec<String> = before.iter().filter(|b| !after.contains(b)).map(binding_words).collect();
    let added: Vec<String> = after.iter().filter(|b| !before.contains(b)).map(binding_words).collect();
    if !given && removed.is_empty() && added.is_empty() {
        return None;
    }
    let list = |words: Vec<String>| if words.is_empty() { "none".to_string() } else { words.join(", ") };
    let kept: Vec<String> = after.iter().filter(|b| before.contains(b)).map(binding_words).collect();
    let mut note = format!(" - bindings: kept [{}], removed [{}]", list(kept), list(removed));
    if !added.is_empty() {
        note.push_str(&format!(", added [{}]", list(added)));
    }
    note.push_str(" (a revise replaces only the kind it gives: moments for moments, targets for targets; the other kind is kept)");
    Some(note)
}

pub(crate) fn build_bindings(moments: &[String], targets: &[TargetArg], always: bool) -> Result<Vec<Binding>, String> {
    let mut bindings = Vec::new();
    for name in moments {
        bindings.push(model::gate::parse_moment(name).map_err(|e| e.to_string())?);
    }
    for t in targets {
        let kind = TargetKind::from_str(&t.kind).map_err(|e| e.to_string())?;
        bindings.push(Binding::Target { kind, value: t.value.clone() });
    }
    if always {
        bindings.push(Binding::Always);
    }
    Ok(bindings)
}

/// A revise, planned from the head it replaces: the item as it would be
/// written, and the baseline the field-preservation ground compares it with
/// (every deliberately cleared field blanked, and `tags` too on a deliberate
/// clear). The one place both `revise` and a replica's on-the-spot check
/// build a revised item, so the two can never judge different items.
pub(crate) struct RevisePlan {
    pub(crate) updated: Item,
    pub(crate) gate_existing: Item,
    pub(crate) tags_cleared: bool,
    /// Reason tags (`no-literal:...`) this revise dropped by itself because it
    /// hangs a check that refuses, for the reply to name.
    pub(crate) dropped_reasons: Vec<String>,
    /// The call names no field at all, only the id: `revise` then runs THOR's
    /// trial on the rule as it stands when no trial record counts for it yet.
    pub(crate) bare: bool,
}

pub(crate) fn plan_revise(existing: &Item, args: &ReviseArgs) -> Result<RevisePlan, String> {
    // EACH KIND OF BINDING IS REPLACED ON ITS OWN. A revise that gives `moments` replaces the
    // moments and keeps the targets; one that gives `targets` replaces the targets and keeps the
    // moments; an empty list removes that kind. The tool says "a field left unmentioned keeps its current
    // value", so giving one kind must never empty the other: a revise with `moments: []` on a
    // note with one target would leave it with no binding at all.
    let bindings = if args.moments.is_some() || args.targets.is_some() || args.always.is_some() {
        let given = build_bindings(args.moments.as_deref().unwrap_or(&[]), args.targets.as_deref().unwrap_or(&[]), false)
            .map_err(|e| format!("invalid binding: {e}"))?;
        let of_kind = |list: &[Binding], moments: bool| -> Vec<Binding> {
            list.iter().filter(|b| matches!(b, Binding::Moment(_)) == moments && **b != Binding::Always).cloned().collect()
        };
        let mut bindings = match args.moments {
            Some(_) => of_kind(&given, true),
            None => of_kind(&existing.bindings, true),
        };
        bindings.extend(match args.targets {
            Some(_) => of_kind(&given, false),
            None => of_kind(&existing.bindings, false),
        });
        // A revise that does not mention `always` KEEPS the pin: only an explicit
        // `always: false` (or the unpin tool) takes it off, and both pass the owner's rule.
        if args.always.unwrap_or_else(|| existing.bindings.contains(&Binding::Always)) {
            bindings.push(Binding::Always);
        }
        bindings
    } else {
        existing.bindings.clone()
    };
    // Each field below also records whether THIS call is what
    // cleared it - a deliberate clear (the flag, or an explicit
    // empty string), never merely omitted - so `cleared` (built
    // further down) can carry that intent to
    // the write gate. `model::gate::revise`'s field-preservation
    // check (ground 9) compares two finished `Item`s and cannot
    // tell "the caller forgot to mention this" from "the caller
    // asked to clear it": both end up as `existing.field.is_some
    // && updated.field.is_none`. The bool captured right here,
    // at the one place that still knows which it was, is what lets
    // `ClearedFields::baseline` (see `model::gate`) tell the gate
    // the difference without weakening it for anyone who never
    // asked for a clear at all - see that function's own doc
    // comment for the full reasoning, and this task's own report.
    // WHAT COUNTS AS A CLEAR, and why an empty string is not the only
    // spelling. The documented convention has always been "pass an
    // empty string to clear", and for a caller that can actually send
    // one - the JSON-RPC harness - it still works exactly as before.
    // For an ASSISTANT it never worked: measured six times on
    // An empty string does not survive the MCP call
    // layer, and bitten twice more since by
    // sessions that never found a way around it and gave up,
    // retracting the rule they meant to correct instead - see
    // `merge_clear_flag`'s own doc comment for the fix, the six
    // `clear_*` booleans on `ReviseArgs` that reach this server from
    // an assistant. Each field below merges its own flag with its own
    // raw argument FIRST, so everything from here down reads one
    // value exactly as it always read `args.<field>` - this match,
    // and the `is_clear` check beside it, never change. A
    // whitespace-only value still clears too, same as before: none of
    // these five fields has any use for a value made of spaces.
    let is_clear = |v: Option<&str>| matches!(v, Some(s) if s.trim().is_empty());
    let severity_arg =
        merge_clear_flag("severity", "clear_severity", args.severity.as_deref(), args.clear_severity)?;
    let severity = match severity_arg.as_deref() {
        None => existing.severity,
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(Severity::from_str(v).map_err(|e| format!("invalid 'severity': {e}"))?),
    };
    let severity_cleared = is_clear(severity_arg.as_deref());
    let project_arg =
        merge_clear_flag("project", "clear_project", args.project.as_deref(), args.clear_project)?;
    let project = match project_arg.as_deref() {
        None => existing.project.clone(),
        Some(p) if p.trim().is_empty() => None,
        Some(p) => Some(p.to_string()),
    };
    let project_cleared = is_clear(project_arg.as_deref());
    let expires_arg =
        merge_clear_flag("expires", "clear_expires", args.expires.as_deref(), args.clear_expires)?;
    let expires = match expires_arg.as_deref() {
        None => existing.expires.clone(),
        Some(e) if e.trim().is_empty() => None,
        Some(e) => Some(e.to_string()),
    };
    let expires_cleared = is_clear(expires_arg.as_deref());
    let key_arg = merge_clear_flag("key", "clear_key", args.key.as_deref(), args.clear_key)?;
    let key = match key_arg.as_deref() {
        None => existing.key.clone(),
        Some(k) if k.trim().is_empty() => None,
        Some(k) => Some(k.to_string()),
    };
    let key_cleared = is_clear(key_arg.as_deref());
    let falsifier_arg =
        merge_clear_flag("falsifier", "clear_falsifier", args.falsifier.as_deref(), args.clear_falsifier)?;
    let falsifier = match falsifier_arg.as_deref() {
        None => existing.falsifier.clone(),
        Some(f) if f.trim().is_empty() => None,
        Some(f) => Some(f.to_string()),
    };
    let falsifier_cleared = is_clear(falsifier_arg.as_deref());
    // Same "omit keeps, empty clears" convention as the five string
    // fields above, but `tags` is a LIST: `Option<Vec<String>>`
    // already tells "omitted" (`None`) apart from "given, but
    // deliberately empty" (`Some(vec![])`) without any string-trim
    // heuristic, because an empty JSON array survives the MCP call
    // layer exactly like a non-empty one - the transport quirk
    // `is_clear` works around for a bare empty string never applied
    // to a list. `model::gate::ClearedFields` (the six-field signal
    // `severity`/`project`/`expires`/`key`/`falsifier`/`check` use to
    // tell ground 9 a deliberate clear apart from a silent drop)
    // deliberately has no `tags` member - see that type's own doc
    // comment - so this stays a purely local MCP-layer signal: the
    // caller's intent is already fully captured in `args.tags`
    // itself, and `gate_existing` below is blanked by hand the same
    // way `ClearedFields::baseline` blanks its own six fields, for
    // the one field that type does not cover.
    let tags_cleared = matches!(args.tags.as_deref(), Some(t) if t.is_empty());
    // Same convention as every flat MCP check field: omitting
    // check_kind/check_path/check_literal/check_literals ALL FOUR
    // keeps the existing check untouched (mirrors `bindings` above -
    // nothing mentioned means nothing changes). check_literals is a
    // `Vec`, not an `Option`, so it has no way to say "given, but
    // deliberately empty" the way check_kind's "" does - an empty
    // check_literals is therefore treated exactly like an omitted
    // one here, consistent with how `gate::build_check` itself reads
    // an empty list for check_kind absent_all (see that function's
    // own doc comment). check_kind "" clears it, refused if
    // check_path/check_literal/check_literals are also given (a
    // self-contradictory request: clear AND set at once).
    // `clear_check` (see its own doc comment on `ReviseArgs` for the
    // defect it fixes) is folded into `check_kind` right here, before
    // any of that runs, so a caller that sends the flag is refused by
    // the exact same check_path/check_literal/check_literals branch
    // below, for the exact same reason. Anything else runs through
    // the same gate::build_check remember uses, replacing the check
    // wholesale.
    let check_kind_arg = if args.clear_check {
        if let Some(k) = args.check_kind.as_deref() {
            if !k.trim().is_empty() {
                return Err(format!(
                    "invalid 'check_kind': clear_check was true but check_kind was also \
                     given as {k:?} - give one or the other, never both"
                ));
            }
        }
        Some(String::new())
    } else {
        args.check_kind.clone()
    };
    let only_exempt = check_kind_arg.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
        && !args.check_exempt.is_empty();
    let check = if only_exempt {
        // Only the exemption was given: the trigger and the answers stay,
        // the exemption is replaced.
        match &existing.check {
            Some(model::item::Check::Requires { when, required, .. }) => {
                let mut literals = vec![when.clone()];
                literals.extend(required.iter().cloned());
                model::gate::build_check_exempt(Some("requires"), None, None, literals, args.check_exempt.clone())
                    .map_err(|e| format!("invalid check: {e}"))?
            }
            _ => {
                return Err(
                    "invalid check: check_exempt was given, but this item carries no requires check - only a requires check takes an exemption"
                        .to_string(),
                );
            }
        }
    } else if check_kind_arg.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
    {
        existing.check.clone()
    } else if check_kind_arg.as_deref() == Some("") {
        if args.check_path.is_some()
            || args.check_literal.is_some()
            || !args.check_literals.is_empty()
            || !args.check_exempt.is_empty()
        {
            return Err(
                "invalid check: the check was cleared (check_kind \"\" or clear_check) but \
                 check_path, check_literal or check_literals was also given - clearing a \
                 check takes none of them; drop them to clear the check, or give a real \
                 check_kind to replace it instead"
                    .to_string(),
            );
        }
        None
    } else {
        model::gate::build_check_exempt(
            check_kind_arg.as_deref(),
            args.check_path.clone(),
            args.check_literal.clone(),
            args.check_literals.clone(),
            args.check_exempt.clone(),
        )
        .map_err(|e| format!("invalid check: {e}"))?
    };
    let check_cleared = check_kind_arg.as_deref() == Some("");
    // Prefixed like every other refusal on this surface: a caller
    // that keys on "REFUSED" must not have to learn a second shape
    // just because the reason came from the edit modes.
    let text = edited_text(&existing.text, args).map_err(|e| format!("REFUSED: {e}"))?;
    let updated = Item {
        id: existing.id.clone(),
        kind: existing.kind,
        text,
        bindings,
        severity,
        project,
        tags: args.tags.clone().unwrap_or_else(|| existing.tags.clone()),
        expires,
        key,
        falsifier,
        check,
    };
    // `existing` itself is used by `model::store::revise` for
    // exactly one thing: the ground-9 comparison against `updated`
    // (the persisted body always comes from `updated` - see
    // `store::revise`'s own body). Handing it the CLEARED baseline
    // instead of the raw `existing` is what turns a field named
    // here into a legitimate drop, without touching `revise`
    // itself or its own unconditional protection for every field
    // NOT named - see `model::gate::ClearedFields` for why this is
    // sound and `model/src/gate/tests/moments_and_cleared.rs`'s `cleared_fields` tests.
    let cleared = model::gate::ClearedFields {
        severity: severity_cleared,
        project: project_cleared,
        expires: expires_cleared,
        key: key_cleared,
        falsifier: falsifier_cleared,
        check: check_cleared,
    };
    let mut gate_existing = cleared.baseline(existing);
    // FIELD TEST 5 (D3): THOR's own "Hang it" line names a call with no tags
    // in it, and the gate refused that call whenever the rule carried a
    // `no-literal:` reason beside the check it was hanging (four of five first
    // tries). A call that hangs a check that refuses and leaves the tags alone
    // drops the reason itself - the check says the opposite - and says so.
    let mut updated = updated;
    let mut dropped_reasons: Vec<String> = Vec::new();
    let hangs_a_guard = updated.check != existing.check
        && updated.kind.can_fire()
        && (model::gate::is_refusing_check(updated.check.as_ref()) || matches!(updated.check, Some(model::item::Check::Contains { .. })));
    if args.tags.is_none() && hangs_a_guard {
        dropped_reasons = existing.tags.iter().filter(|t| model::gate::is_teeth_reason_tag(t)).cloned().collect();
        updated.tags.retain(|t| !dropped_reasons.contains(t));
        gate_existing.tags.retain(|t| !dropped_reasons.contains(t));
    }
    // `ClearedFields::baseline` above only knows the six fields it
    // was built for. `tags` never joined that type (see
    // `tags_cleared`'s own comment), so its baseline is blanked
    // right here instead, by the same reasoning: ground 9 in
    // `model::gate::revise` sees only `gate_existing`/`updated`, and
    // `store::revise` uses `gate_existing` for nothing but that one
    // comparison - the persisted body always comes from `updated`
    // (see `model::store::revise`'s own body) - so blanking `tags`
    // on a value that is never written keeps the check honest
    // without needing the model crate to know this call asked for a
    // deliberate clear.
    if tags_cleared {
        gate_existing.tags = Vec::new();
    }
    let bare = args.text.is_none()
        && args.append.is_none()
        && args.replace_from.is_none()
        && args.replace_to.is_none()
        && args.severity.is_none()
        && args.project.is_none()
        && args.tags.is_none()
        && args.expires.is_none()
        && args.key.is_none()
        && args.falsifier.is_none()
        && args.check_kind.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
        && args.check_exempt.is_empty()
        && args.moments.is_none()
        && args.targets.is_none()
        && args.always.is_none()
        && !(args.clear_severity || args.clear_project || args.clear_expires || args.clear_key)
        && !(args.clear_falsifier || args.clear_check);
    Ok(RevisePlan { updated, gate_existing, tags_cleared, dropped_reasons, bare })
}
