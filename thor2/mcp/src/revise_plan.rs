use super::*;

/// What the body becomes: replaced wholesale, added to, or patched in one place. Exactly one of
/// the three, or none at all.
///
/// The small edits exist so that fixing one word in a long rule does not mean retyping all of it
/// and only then finding out whether the result still fits the length limit; a correction that is
/// hard to make is skipped in favour of storing a second copy. The result goes through the same
/// gate as any body, so the length limit, the typography rules and every other ground still apply.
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

/// Merges a `clear_<field>` boolean into that field's own raw argument, so a revise reads one
/// value per field: `None` keeps the field, `Some("")` (or whitespace) clears it, `Some(v)`
/// replaces it, whichever of the two ways asked for it. The flag turns into the same `Some("")`
/// the empty string means, before the one `match` per field in `plan_revise` sees either.
///
/// The flag exists because an empty string does not survive an assistant's tool-call layer: the
/// argument is dropped before this server sees it (it arrives as though never mentioned, or the
/// call is rejected), and a literal `'""'` arrives as two quote characters. A plain JSON boolean
/// survives every tool-call layer, so it is the one way to clear a field that an assistant can
/// reach.
///
/// Refused, naming both `field` and `flag_name`, when `flag` is true and `value` is real
/// (non-empty, non-whitespace): asking to both clear a field and set it is a contradiction, never
/// a "last one wins".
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

/// Turns the three flat MCP fields (moments, targets, always) into the `Binding` list an item
/// stores. The one place both `remember` and `revise` build a binding list, so the two tools can
/// never disagree about what a moment or target name means.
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

/// A blank value (empty or only whitespace) is how a call asks to clear a text field.
fn is_clear(v: Option<&str>) -> bool {
    matches!(v, Some(s) if s.trim().is_empty())
}

/// What one optional text field becomes in a revise, and whether THIS call cleared it: the
/// `clear_<field>` flag and the raw argument are merged first, then an omitted field keeps its
/// current value, a blank one clears it and anything else replaces it. The cleared bit is what the
/// write gate needs to tell a deliberate clear from a field the caller forgot to mention.
fn text_field(
    field: &str,
    flag_name: &str,
    given: Option<&str>,
    flag: bool,
    current: Option<&String>,
) -> Result<(Option<String>, bool), String> {
    let arg = merge_clear_flag(field, flag_name, given, flag)?;
    let value = match arg.as_deref() {
        None => current.cloned(),
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(v.to_string()),
    };
    Ok((value, is_clear(arg.as_deref())))
}

/// The bindings after a revise. Each kind is replaced on its own: giving `moments` replaces the
/// moments and keeps the targets, giving `targets` replaces the targets and keeps the moments,
/// and an empty list removes that kind, so giving one kind never empties the other. A revise that
/// does not mention `always` keeps the pin: only an explicit `always: false` (or the unpin tool)
/// takes it off, and both pass the owner's rule.
fn revised_bindings(existing: &Item, args: &ReviseArgs) -> Result<Vec<Binding>, String> {
    if args.moments.is_none() && args.targets.is_none() && args.always.is_none() {
        return Ok(existing.bindings.clone());
    }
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
    if args.always.unwrap_or_else(|| existing.bindings.contains(&Binding::Always)) {
        bindings.push(Binding::Always);
    }
    Ok(bindings)
}

/// The check after a revise. Naming none of check_kind, check_path, check_literal and
/// check_literals keeps the check; check_kind "" (or `clear_check`) clears it and is refused when
/// any of the others is also given (clear AND set at once); only `check_exempt` replaces the
/// exemption of a requires check and keeps its trigger and answers; anything else builds a new
/// check the way remember does and replaces the old one. check_literals is a list with no way to
/// say "given, but empty", so an empty one reads as omitted.
fn revised_check(existing: &Item, args: &ReviseArgs, check_kind: Option<&str>) -> Result<Option<model::item::Check>, String> {
    let names_a_check_part =
        check_kind.is_some() || args.check_path.is_some() || args.check_literal.is_some() || !args.check_literals.is_empty();
    if !names_a_check_part && !args.check_exempt.is_empty() {
        return match &existing.check {
            Some(model::item::Check::Requires { when, required, .. }) => {
                let mut literals = vec![when.clone()];
                literals.extend(required.iter().cloned());
                model::gate::build_check_exempt(Some("requires"), None, None, literals, args.check_exempt.clone())
                    .map_err(|e| format!("invalid check: {e}"))
            }
            _ => Err("invalid check: check_exempt was given, but this item carries no requires check - only a requires check takes an exemption"
                .to_string()),
        };
    }
    if !names_a_check_part {
        return Ok(existing.check.clone());
    }
    if check_kind == Some("") {
        if args.check_path.is_some() || args.check_literal.is_some() || !args.check_literals.is_empty() || !args.check_exempt.is_empty() {
            return Err("invalid check: the check was cleared (check_kind \"\" or clear_check) but \
                 check_path, check_literal or check_literals was also given - clearing a \
                 check takes none of them; drop them to clear the check, or give a real \
                 check_kind to replace it instead"
                .to_string());
        }
        return Ok(None);
    }
    model::gate::build_check_exempt(
        check_kind,
        args.check_path.clone(),
        args.check_literal.clone(),
        args.check_literals.clone(),
        args.check_exempt.clone(),
    )
    .map_err(|e| format!("invalid check: {e}"))
}

pub(crate) fn plan_revise(existing: &Item, args: &ReviseArgs) -> Result<RevisePlan, String> {
    let bindings = revised_bindings(existing, args)?;
    // Each text field also records whether THIS call cleared it, so the field-preservation ground
    // of `model::gate::revise` (which compares two finished items and cannot tell a forgotten
    // field from a cleared one) can be told the difference through `ClearedFields`.
    let severity_arg = merge_clear_flag("severity", "clear_severity", args.severity.as_deref(), args.clear_severity)?;
    let severity = match severity_arg.as_deref() {
        None => existing.severity,
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(Severity::from_str(v).map_err(|e| format!("invalid 'severity': {e}"))?),
    };
    let severity_cleared = is_clear(severity_arg.as_deref());
    let (project, project_cleared) =
        text_field("project", "clear_project", args.project.as_deref(), args.clear_project, existing.project.as_ref())?;
    let (expires, expires_cleared) =
        text_field("expires", "clear_expires", args.expires.as_deref(), args.clear_expires, existing.expires.as_ref())?;
    let (key, key_cleared) = text_field("key", "clear_key", args.key.as_deref(), args.clear_key, existing.key.as_ref())?;
    let (falsifier, falsifier_cleared) =
        text_field("falsifier", "clear_falsifier", args.falsifier.as_deref(), args.clear_falsifier, existing.falsifier.as_ref())?;
    // `tags` is a list: `None` is "omitted" and `Some(vec![])` is "given, deliberately empty",
    // which survives the tool-call layer. `ClearedFields` has no `tags` member, so the baseline of
    // the one field it does not cover is blanked below.
    let tags_cleared = matches!(args.tags.as_deref(), Some(t) if t.is_empty());
    let check_kind = if args.clear_check {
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
    let check = revised_check(existing, args, check_kind.as_deref())?;
    let check_cleared = check_kind.as_deref() == Some("");
    // Prefixed like every other refusal on this surface, so a caller that keys on "REFUSED" does
    // not need a second shape for a reason that came from the edit modes.
    let text = edited_text(&existing.text, args).map_err(|e| format!("REFUSED: {e}"))?;
    let mut updated = Item {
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
    // Handing the gate the cleared baseline instead of the raw `existing` turns a field the call
    // named into a legitimate drop, without weakening the protection of every field it did not
    // name (see `model::gate::ClearedFields`).
    let cleared = model::gate::ClearedFields {
        severity: severity_cleared,
        project: project_cleared,
        expires: expires_cleared,
        key: key_cleared,
        falsifier: falsifier_cleared,
        check: check_cleared,
    };
    let mut gate_existing = cleared.baseline(existing);
    // THOR's own "Hang it" line names a call with no tags in it, and the gate refuses that call
    // when the rule carries a `no-literal:` reason beside the check it is hanging. A call that
    // hangs a check that refuses and leaves the tags alone drops the reason itself, since the
    // check says the opposite, and says so.
    let mut dropped_reasons: Vec<String> = Vec::new();
    let hangs_a_guard = updated.check != existing.check
        && updated.kind.can_fire()
        && (model::gate::is_refusing_check(updated.check.as_ref()) || matches!(updated.check, Some(model::item::Check::Contains { .. })));
    if args.tags.is_none() && hangs_a_guard {
        dropped_reasons = existing.tags.iter().filter(|t| model::gate::is_teeth_reason_tag(t)).cloned().collect();
        updated.tags.retain(|t| !dropped_reasons.contains(t));
        gate_existing.tags.retain(|t| !dropped_reasons.contains(t));
    }
    if tags_cleared {
        gate_existing.tags = Vec::new();
    }
    // The call names no field at all: the ones that only qualify a change are left out.
    let names_a_field = ReviseArgs {
        id: String::new(),
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        ..args.clone()
    };
    let bare = names_a_field == ReviseArgs::default();
    Ok(RevisePlan { updated, gate_existing, tags_cleared, dropped_reasons, bare })
}
