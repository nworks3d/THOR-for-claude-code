use super::*;

/// Validate a revise (everything `declare` requires, plus no field the
/// existing item had may be dropped) and, only if it passes, append it as a
/// `fact_revised` event. `existing` should be the item just read with
/// `show`, so the field-preservation check has something real to compare
/// against.
pub fn revise<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    existing: &Item,
    updated: &Item,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), &updated.id)?;
    guard_order_note(store, actor, &updated.id)?;
    // BOTH sides are normalised before the dropped-field check. An item
    // already stored with project "global" is a global item; rewriting it as
    // `None` says the same thing, so it must not read as dropping the field.
    // Comparing a normalised update against an unnormalised original would
    // refuse exactly the repair that fixes the store.
    let existing = normalized(existing);
    let updated = normalized(updated);
    gate::with_project_root(project_root_for(store, updated.project.as_deref()), || gate::revise(&existing, &updated)).map_err(WriteError::Refused)?;
    gate::a4_ground(Some(&existing), &updated, None).map_err(WriteError::Refused)?;
    teeth_tag_ground(Some(&existing), &updated, None).map_err(WriteError::Refused)?;
    // The same capacity refusal `declare` makes. Without this the gate was
    // one door wide: declare refused an item that could never be shown, and
    // revise walked the identical binding in through the back. Judged as
    // `capacity_for_revise` judges it: an item that keeps every
    // binding it stands on is answered by its own servings first.
    if let Capacity::DeadOnArrival(refusal) | Capacity::Full(refusal) =
        capacity_for_revise(store, &existing, &updated, &crate::served::now_iso8601()).map_err(WriteError::Store)?
    {
        return Err(WriteError::Refused(refusal));
    }
    // THE SAME EVALUATION-FILING GATE `declare` RUNS - see this file's own
    // "evaluation obligation" section - for the one OTHER way a write could
    // file a report: revising an EXISTING item onto the `EVALUATION_REPORT_
    // TAG` it did not carry before. Gated on the tag being NEWLY added
    // (`existing` lacked it, `updated` carries it) so an already-filed
    // report stays freely correctable afterwards (a typo fix must never be
    // held hostage to conditions that were only ever about the FILING
    // moment) - exactly the same "moment, not the item's whole life"
    // distinction `declare` itself draws.
    // This entry point carries no filing context (`FilingContext`), so a
    // revise that files through it is always refused: only the
    // THOR tool's own revise can file.
    if gate::newly_filed_as_evaluation(&existing, &updated) {
        if let Some(refusal) = check_evaluation_report_filing(store, &updated, None) {
            return Err(WriteError::Refused(refusal));
        }
    }
    let body = canonical_body(&without_stale_teeth_tags(&existing, &updated, None)).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked(session_id, lineage_id, actor, EventKind::FactRevised, &updated.id, None, &body)
        .map_err(WriteError::Store)
}

/// The `revise` entry point for a caller that can explain a WEAKENING
/// revision - see `gate::revise_weakening`'s own doc comment for the five
/// shapes it refuses without one. Everything `revise` above does, plus that
/// one extra gate and, when it fires, `because` travelling into the stored
/// event body (`body_with_because`) so `history` can show it later.
///
/// `existing` keeps its exact meaning from `revise` above - the ground-9
/// comparison baseline, which a caller may legitimately hand a
/// `ClearedFields`-blanked value for. `before` must be different: the item
/// exactly as `show` returns it, NEVER blanked, because ground 9's baseline
/// is precisely what a `check_kind ""` or `severity ""` clear hides the
/// truth behind - see `gate::weakenings`'s own doc comment for why this
/// function cannot reuse `existing` for both jobs. In every call site with
/// nothing to clear, `existing` and `before` are the same value.
///
/// `revise` above is untouched by this addition and stays the entry point
/// for every caller with nothing to explain - `pin`, `unpin`, every one-off
/// repair binary, every test written before this existed. This is strictly
/// additive.
// Each argument is a different input of one operation, passed as they are by about 22 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn revise_because<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    existing: &Item,
    updated: &Item,
    before: &Item,
    because: Option<&str>,
) -> Result<Event, WriteError> {
    revise_because_scoped(store, session_id, lineage_id, actor, existing, updated, before, because, None)
}

/// `revise_because`, with the filing context `declare_in_scoped`
/// describes - for a revise that files an evaluation report.
// Each argument is a different input of one operation, passed as they are by its 3 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn revise_because_scoped<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    existing: &Item,
    updated: &Item,
    before: &Item,
    because: Option<&str>,
    ctx: Option<&FilingContext>,
) -> Result<Event, WriteError> {
    revise_tried_scoped(store, session_id, lineage_id, actor, existing, updated, before, because, ctx, None, None, None)
}

/// `revise_because_scoped`, for a revise that carries THOR's trial record.
///
/// `trial` is the record of THOR's own trial of `updated`, spliced into the
/// event body as `"teeth_trial"`, right after `because` (`body_with_trial`).
/// `att` is the tool server's stamp of the call, spliced after the
/// record as `"att"`; `None` writes no key.
/// `parent_rev` is the head the caller read the item from: the write lands
/// only while that is still the head, so an item that changed between the
/// read and this write is refused (the log's own compare-and-swap,
/// `append_mutate_checked`) and nothing is appended. `None` keeps the old
/// behaviour: the single current head.
///
/// The grounds the two tracks switched on, for every writer that
/// comes through here: `gate::revise_weakening` (every widened weakening
/// needs a because), `gate::a4_ground` (a check whose literal the text does
/// not name, when this write attaches or changes it or unnames it),
/// `old_stock_ground` (THOR's old-stock mark, only from its retest),
/// `teeth_tag_ground` (a new `teeth:` label only with the record that
/// implies it), and `without_stale_teeth_tags` (a revise that changes what a
/// trial tried, with no record, drops every old label).
// Each argument is a different input of one operation, passed as they are by about 36 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn revise_tried_scoped<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    existing: &Item,
    updated: &Item,
    before: &Item,
    because: Option<&str>,
    ctx: Option<&FilingContext>,
    trial: Option<&TrialRecord>,
    parent_rev: Option<&str>,
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), &updated.id)?;
    guard_order_note(store, actor, &updated.id)?;
    let existing = normalized(existing);
    let updated = normalized(updated);
    let before = normalized(before);
    gate::with_project_root(project_root_for(store, updated.project.as_deref()), || gate::revise(&existing, &updated)).map_err(WriteError::Refused)?;
    gate::revise_weakening(&before, &updated, because).map_err(WriteError::Refused)?;
    gate::a4_ground(Some(&before), &updated, None).map_err(WriteError::Refused)?;
    old_stock_ground(Some(actor), trial).map_err(WriteError::Refused)?;
    teeth_tag_ground(Some(&before), &updated, trial).map_err(WriteError::Refused)?;
    // Judged as `capacity_for_revise` judges it: an item that keeps
    // every binding it stands on is answered by its own servings first, the
    // same rule the reply's note and THOR's own retest use.
    if let Capacity::DeadOnArrival(refusal) | Capacity::Full(refusal) =
        capacity_for_revise(store, &before, &updated, &crate::served::now_iso8601()).map_err(WriteError::Store)?
    {
        return Err(WriteError::Refused(refusal));
    }
    // The same evaluation-filing gate `revise` runs. This entry point - the
    // one the assistant's own `revise` tool uses - never ran it at all, so
    // adding the tag to an existing report, or moving a tagged report to
    // another project, filed an evaluation with no condition checked. Judged
    // against `before`, the item exactly as stored: `existing` may be a
    // cleared baseline (see this function's own doc comment) whose project
    // was blanked on purpose.
    // A revise that files is stored like a new filing: THOR's machine
    // section for THIS evaluation, then the writer's own text - the part
    // below the machine block the report carried before, when it had one.
    let updated = if gate::newly_filed_as_evaluation(&before, &updated) {
        filed_evaluation_report(store, &updated, gate::machine_block(&before.text), ctx)
            .map_err(WriteError::Refused)?
            .unwrap_or(updated)
    } else {
        updated
    };
    let reason = because.map(str::trim).filter(|r| !r.is_empty());
    let written = without_stale_teeth_tags(&before, &updated, trial);
    let mut body = match reason {
        Some(reason) => body_with_because(&written, reason).map_err(WriteError::Serialize)?,
        None => canonical_body(&written).map_err(WriteError::Serialize)?,
    };
    if let Some(trial) = trial {
        body = body_with_trial(&body, trial).map_err(WriteError::Serialize)?;
    }
    body = with_att(body, att).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked(session_id, lineage_id, actor, EventKind::FactRevised, &updated.id, parent_rev, &body)
        .map_err(WriteError::Store)
}

/// THE TEETH-LABEL GROUND: a `teeth:` tag that is new on this write - not
/// carried by the head it replaces - is refused unless the write carries a
/// trial record whose verdict implies exactly that tag. Removing a tag is
/// always allowed. The label is only a readable copy of the record, so a
/// writer (a bin, the CLI, a hand-built call) can never set one THOR's trial
/// did not decide: `model.exe declare --tags teeth:proven-guard` must not
/// store a proven label nothing had ever tried.
pub(super) fn teeth_tag_ground(before: Option<&Item>, updated: &Item, trial: Option<&TrialRecord>) -> Result<(), Refusal> {
    let implied = trial.and_then(implied_teeth_tag);
    for tag in updated.tags.iter().filter(|t| t.starts_with(TEETH_TAG_PREFIX)) {
        let carried = before.is_some_and(|b| b.tags.contains(tag));
        if carried || implied == Some(tag.as_str()) {
            continue;
        }
        return Err(Refusal {
            kind: Default::default(),
            problem: format!("'{tag}' starts with '{TEETH_TAG_PREFIX}', which only THOR's own trial writes"),
            fix: "drop it from the tags - write the rule through remember or revise, and THOR tries it and adds the \
                  one label its verdict implies"
                .to_string(),
        });
    }
    Ok(())
}

/// THE OLD-STOCK FENCE: a trial record carrying THOR's old-stock mark
/// (`TrialFields::a4_old_stock`) is written only by THOR's own retest, on an
/// item that already exists - never by a declare, and never by any other
/// writer, a write tool's own trial included. `actor` is the name `fence`
/// let through (`None` for a declare); a reserved name only ever gets that
/// far as a `SystemActor`, so `retest` here is THOR's retest itself.
pub(super) fn old_stock_ground(actor: Option<&str>, trial: Option<&TrialRecord>) -> Result<(), Refusal> {
    let Some(mark) = trial.and_then(|t| t.fields().a4_old_stock.as_ref()) else { return Ok(()) };
    if actor == Some(RETEST_ACTOR) {
        return Ok(());
    }
    Err(Refusal {
        kind: Default::default(),
        problem: format!(
            "this write carries THOR's mark that an old contains check ('{}' in {}) counts as a tooth although the \
             text does not name it - only THOR's retest writes that mark, on a rule that already exists",
            gate::shown_literal(&mark.literal),
            mark.path
        ),
        fix: "write the rule without it: name the literal in the text, and THOR's trial of the write decides the rest"
            .to_string(),
    })
}

/// The one `teeth:` label a trial record implies: proven with evidence,
/// wired, or note - none while an A4 failure keeps the verdict undecided,
/// unless THOR's retest counted it as old contains stock.
pub(super) fn implied_teeth_tag(record: &TrialRecord) -> Option<&'static str> {
    let fields = record.fields();
    if !fields.a4.is_empty() && fields.a4_old_stock.is_none() {
        return None;
    }
    Some(match fields.verdict {
        RecordedVerdict::RuleProven if !fields.evidence.is_empty() => TEETH_PROVEN_TAG,
        RecordedVerdict::RuleProven | RecordedVerdict::RuleWired => TEETH_WIRED_TAG,
        RecordedVerdict::Note => TEETH_NOTE_TAG,
    })
}

/// STRIP-ON-CHANGE: `updated` as it is written. A revise that changes
/// what a trial tries (its `fingerprint`: kind, text, anchors, check, project
/// or severity) and carries no trial record drops every `teeth:` tag, so a bin
/// that copies tags forward can never carry a stale label onto an item nobody
/// tried again. The item is then undecided until it is tried, which doctor
/// shows.
pub(super) fn without_stale_teeth_tags(before: &Item, updated: &Item, trial: Option<&TrialRecord>) -> Item {
    if trial.is_some() || fingerprint(before) == fingerprint(updated) {
        return updated.clone();
    }
    let mut written = updated.clone();
    written.tags.retain(|t| !t.starts_with(TEETH_TAG_PREFIX));
    written
}

/// `canonical_body`, with one extra trailing key appended: `"because":
/// "<reason>"`. Spliced onto the end of the already-serialised bytes rather
/// than merged through a `serde_json::Value` map - going through `Value`
/// would lose the declared field order `canonical_body`'s own doc comment
/// relies on (`serde_json::Map` sorts its keys unless the crate's
/// `preserve_order` feature is on, which this workspace deliberately does
/// not enable). `parse_body` (a plain `Item` deserialize, with no
/// `deny_unknown_fields`) reads a body built this way exactly as it always
/// has - the extra key is simply ignored; `because_reason` below is the one
/// place that reads it back out.
pub(super) fn body_with_because(item: &Item, because: &str) -> Result<String, serde_json::Error> {
    let body = canonical_body(item)?;
    let reason = serde_json::to_string(because)?;
    debug_assert!(body.ends_with('}'), "canonical_body always produces a JSON object");
    Ok(format!("{},\"because\":{reason}}}", &body[..body.len() - 1]))
}

/// `body` with two more trailing keys, `"root":"<path>","root_at":"<time>"` -
/// the working copy the installer registered, and when. Spliced on exactly
/// the way `body_with_because` splices `because`. Only `declare_project_record`
/// and `revise_project_root` ever call this; `root_registrations` is the one
/// place that reads it back.
///
/// `root_at` exists because an event carries no wall-clock time of its own
/// (see `Revision`): without it neither doctor nor the session start could
/// say since when a working copy is registered.
#[cfg(test)]
pub(super) fn body_with_root(body: &str, root: &str, at: &str) -> Result<String, serde_json::Error> {
    body_with_root_machine(body, root, at, None)
}

/// `body_with_root`, plus a trailing `"machine":"<id>"` key when the working
/// copy is registered for one machine (`model::machine`). `None` writes
/// exactly the bytes `body_with_root` always wrote.
pub(super) fn body_with_root_machine(body: &str, root: &str, at: &str, machine: Option<&str>) -> Result<String, serde_json::Error> {
    let root = serde_json::to_string(root)?;
    let at = serde_json::to_string(at)?;
    debug_assert!(body.ends_with('}'), "canonical_body always produces a JSON object");
    let machine = match machine {
        Some(id) => format!(",\"machine\":{}", serde_json::to_string(id)?),
        None => String::new(),
    };
    Ok(format!("{},\"root\":{root},\"root_at\":{at}{machine}}}", &body[..body.len() - 1]))
}

/// The `because` a `fact_revised` event body carries, if any - present only
/// on one written by `revise_because` for a revision `gate::revise_weakening`
/// judged a weakening; `None` for every other event, an ordinary `revise`
/// included. Mirrors `tombstone_reason` above: never fails, a body this
/// cannot parse simply carries none.
pub(super) fn because_reason(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body).ok()?.get("because")?.as_str().map(str::to_string)
}
