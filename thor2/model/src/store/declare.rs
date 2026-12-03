use super::*;

/// `declare`, with a root to run the neighbourhood toll against.
///
/// THE TOLL, AND WHY IT IS HERE RATHER THAN IN A CHORE LIST SOMEWHERE.
/// Maintenance that lives beside the work is a suggestion, and suggestions
/// are exactly what an agent skips - measured on this project repeatedly, by
/// its own author and by this assistant on the day this was written. The
/// only thing that is not a suggestion is a refusal on something the writer
/// actually wants. So: adding a fact to a target where an EXISTING fact's
/// own proof has gone false is refused, and the refusal names them.
///
/// Deliberately narrow, in three ways:
/// - It is local. You pay for the one target you are touching, never for a
///   backlog somewhere else. A toll that says "clear everything first" gets
///   routed around, and then the store stops growing, which is worse than a
///   store that is slightly stale.
/// - It fires on `declare` only, never on `revise` or `retract`. Those ARE
///   the maintenance; tolling them would charge people for doing the thing.
/// - It needs a root. Without one there is nothing to run a check against
///   and the toll simply does not exist, exactly like every other check in
///   this system when its anchor does not resolve.
pub fn declare_in<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    item: &Item,
    root: Option<&Path>,
) -> Result<Event, WriteError> {
    declare_in_scoped(store, session_id, lineage_id, actor, item, root, None, None, None)
}

/// `declare_in`, for a write that may FILE an evaluation report: `ctx` says
/// which evaluation it files for and that the filing comes through a THOR
/// tool call (see `FilingContext`). Every other write passes `None` and is
/// untouched; an evaluation report with `None` is refused.
///
/// `trial` is the record of THOR's own trial of this item, spliced into the
/// event body as `"teeth_trial"` (`body_with_trial`); `att` is the tool
/// server's stamp of the call that makes the write, spliced after it as
/// `"att"`. `None` for either writes no key.
// Each argument is a different input of one operation, passed as they are by its 11 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn declare_in_scoped<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    item: &Item,
    root: Option<&Path>,
    ctx: Option<&FilingContext>,
    trial: Option<&TrialRecord>,
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    declare_in_scoped_because(store, session_id, lineage_id, actor, item, root, ctx, trial, att, None)
}

/// `declare_in_scoped`, for a writer that gives a reason: `because` is spliced
/// into the event body (`body_with_because`) the way a revise's is, so `history`
/// shows it. A dispute (`legitimate_calls`, `may_change`, `accept_refusing`)
/// on a new rule carries one, and the evaluation reads it back from here.
// Each argument is a different input of one operation, passed as they are by its 6 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn declare_in_scoped_because<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    item: &Item,
    root: Option<&Path>,
    ctx: Option<&FilingContext>,
    trial: Option<&TrialRecord>,
    att: Option<&Att>,
    because: Option<&str>,
) -> Result<Event, WriteError> {
    let actor = actor.into();
    fence(store, actor, &item.id)?;
    if let Some(root) = root {
        // A `Contains`/`Absent`/`AbsentAll` check_path may now name a
        // DIRECTORY (see `Check::Absent`'s own doc comment) - checked ONLY
        // in the one shape this can decide without breaking the existing,
        // deliberate leniency for a FILE check_path that is not written yet
        // (see the `deliberate-anchor` tag `archive` already honours for
        // that pattern): when `check_path` ALREADY resolves, right now, to a
        // real directory, `gate::check_dir_check_path_exists` re-proves it
        // is not one of the filesystem's own roots. A check_path that
        // resolves to nothing at all is left exactly as ambiguous as it
        // always was between "a file not written yet" and "a directory not
        // created yet" - this cannot tell the two apart any more than
        // `declare`'s own pure validation could, so it is not refused here;
        // see this project's own report on this change for the exact,
        // narrower gap that leaves open (a directory check_path with a typo
        // is not caught until something is written under it).
        let dir_check_path = item.check.as_ref().and_then(|check| match check {
            Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } => {
                Some(path.as_str())
            }
            Check::PathExists { .. } | Check::Forbidden { .. } | Check::Requires { .. } => None,
        });
        if let Some(path) = dir_check_path {
            if root.join(path).is_dir() {
                gate::check_dir_check_path_exists(path, root).map_err(WriteError::Refused)?;
            }
        }
        let stale = unsettled_neighbours(store, &normalized(item), root).map_err(WriteError::Store)?;
        if !stale.is_empty() {
            let named = stale
                .iter()
                .map(|n| format!("'{}' (on {})", n.id, n.target))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(WriteError::Refused(Refusal {
                kind: Default::default(),
                problem: format!(
                    "the target you are anchoring to already holds {} fact(s) whose own proof now comes out FALSE: {named}. Adding a fact next to one that has gone stale is how a memory stops being worth trusting",
                    stale.len()
                ),
                fix: "settle those first, then write this. Fixing one is cheap: revise it with a corrected check (its text is kept when you do not pass any), or retract it with a reason if it is simply gone. Then this write goes through untouched".to_string(),
            }));
        }
    }
    declare_gated(store, session_id, lineage_id, actor, item, ctx, trial, att, None, because, None)
}

pub fn declare<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    item: &Item,
) -> Result<Event, WriteError> {
    declare_scoped(store, session_id, lineage_id, actor, item, None, None)
}

/// `declare`, with the filing context and the call's stamp
/// `declare_in_scoped` describes.
pub fn declare_scoped<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    item: &Item,
    ctx: Option<&FilingContext>,
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    declare_gated(store, session_id, lineage_id, actor.into(), item, ctx, None, att, None, None, None)
}

/// Everything `declare_scoped` does, plus the trial record `declare_in_scoped`
/// carries (`body_with_trial`) and - for the installer's project record only
/// (`declare_project_record`) - the registered working copy spliced onto the
/// body as the trailing `"root"`/`"root_at"` keys.
// Each argument is a different input of one operation, passed as they are by its 4 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(super) fn declare_gated(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: WriteActor<'_>,
    item: &Item,
    ctx: Option<&FilingContext>,
    trial: Option<&TrialRecord>,
    att: Option<&Att>,
    root: Option<(&str, &str, Option<&str>)>,
    because: Option<&str>,
    copy_machine: Option<&str>,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor, &item.id)?;
    let item = normalized(item);
    gate::with_project_root(project_root_for(store, item.project.as_deref()), || gate::declare(&item)).map_err(WriteError::Refused)?;
    old_stock_ground(None, trial).map_err(WriteError::Refused)?;
    teeth_tag_ground(None, &item, trial).map_err(WriteError::Refused)?;
    if let Some(refusal) = near_duplicate_refusal(store, &item).map_err(WriteError::Store)? {
        return Err(WriteError::Refused(refusal));
    }
    // GROUND 29 (gate::check_opposition): a live item's check requiring the
    // exact opposite of this new item's own check, on the same file, is
    // refused before either near-duplicate detection or capacity gets a say
    // - see `find_opposing_check`'s own doc comment for the project-scoping
    // rule and `gate::check_opposition`'s for the full reasoning and the
    // measurement behind it.
    if let Some(refusal) = find_opposing_check(store, &item).map_err(WriteError::Store)? {
        return Err(WriteError::Refused(refusal));
    }
    // CONTRACT R1's own refusal class, unpaid an item that
    // cannot reach a block is cover that looks real and never fires. Only the
    // provable half refuses here; the rest comes back as a note on the write
    // (see `capacity`). `Full` is the same provable half extended to a single
    // Path/Dir/Command binding that is already at capacity on its own - see
    // `full_reliable_anchor` for why that count is reliable where a Moment's
    // is not.
    if let Capacity::DeadOnArrival(refusal) | Capacity::Full(refusal) =
        capacity(store, &item).map_err(WriteError::Store)?
    {
        return Err(WriteError::Refused(refusal));
    }
    // THE EVALUATION-FILING GATE - see this file's own
    // "evaluation obligation" section, right above `OWNER_SETUP_ANSWERS_ID`.
    // A no-op for every write that is not itself an evaluation report. One
    // that passes is stored with THOR's machine section above the writer's
    // own text.
    // A report written in a session on a read-only copy (`file_copy_evaluation`)
    // is stored with the machine section the drain composed from the copy's
    // attestation, and takes no filing context: there is no evaluation start
    // on this log for it.
    let item = match copy_machine {
        Some(block) => {
            let mut filed = item.clone();
            filed.text = format!("{block}{}", item.text);
            filed
        }
        None => filed_evaluation_report(store, &item, None, ctx).map_err(WriteError::Refused)?.unwrap_or(item),
    };
    let reason = because.map(str::trim).filter(|r| !r.is_empty());
    let mut body = match reason {
        Some(reason) => body_with_because(&item, reason).map_err(WriteError::Serialize)?,
        None => canonical_body(&item).map_err(WriteError::Serialize)?,
    };
    if let Some(trial) = trial {
        body = body_with_trial(&body, trial).map_err(WriteError::Serialize)?;
    }
    body = with_att(body, att).map_err(WriteError::Serialize)?;
    if let Some((root, at, machine)) = root {
        body = body_with_root_machine(&body, root, at, machine).map_err(WriteError::Serialize)?;
    }
    store
        .append_created_unless_live(session_id, lineage_id, actor, &item.id, &body)
        .map_err(|e| match e.downcast::<thor_core::event_store::MutateConflict>() {
            Ok(_) => WriteError::Refused(id_in_use_refusal(&item.id)),
            Err(e) => WriteError::Store(e),
        })
}

/// The refusal for a new item that says what a live one already says, or answers to its key.
pub(super) fn near_duplicate_refusal(store: &EventStore, item: &Item) -> anyhow::Result<Option<Refusal>> {
    let Some((existing_id, why)) = find_near_duplicate(store, item)? else { return Ok(None) };
    Ok(Some(match why {
        Collision::Text => Refusal {
            kind: Default::default(),
            problem: format!("this is a near-duplicate of an existing live item (id '{existing_id}')"),
            fix: format!("revise the existing item '{existing_id}' instead of storing a second copy of the same fact"),
        },
        // A different problem needs different words: the texts may share
        // nothing at all. What collides is the ADDRESS, and a second one
        // is unreachable - `by_key` answers with the first.
        Collision::Key => Refusal {
            kind: Default::default(),
            problem: format!("an item already answers to this key, give or take case and punctuation (id '{existing_id}')"),
            fix: format!(
                "add to '{existing_id}' instead - a second item on the same key can never be reached, since a key \
                 lookup answers with the first. If this really is a different collection, give it a key that \
                 differs by more than a capital or a hyphen"
            ),
        },
    }))
}

/// THE CHEAP REFUSALS OF A NEW RULE, BEFORE ITS TRIAL. A new rule
/// is tried before it is stored, and the trial is the expensive part of a write. A rule whose
/// id is already in use, or that says what a live rule already says, is refused here, before
/// the trial, by calling the very functions `declare` calls (`id_in_use_refusal`,
/// `near_duplicate_refusal`). `declare` still makes both checks itself: this only says them sooner.
pub fn refusal_before_trial(store: &EventStore, item: &Item) -> Result<(), WriteError> {
    let item = normalized(item);
    if show(store, &item.id).is_ok() {
        return Err(WriteError::Refused(id_in_use_refusal(&item.id)));
    }
    match near_duplicate_refusal(store, &item).map_err(WriteError::Store)? {
        Some(refusal) => Err(WriteError::Refused(refusal)),
        None => Ok(()),
    }
}

/// The refusal for a remember whose id already carries a live item: storing it
/// would be a second head, which diverges the item and sidesteps every gate a
/// revise passes.
pub(super) fn id_in_use_refusal(id: &str) -> Refusal {
    Refusal {
        kind: Default::default(),
        problem: format!("the id '{id}' is already in use by a live item, and a second item under it would split it in two"),
        fix: format!("use revise to change '{id}', or pick another id for this new note"),
    }
}
