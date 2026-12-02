use super::*;

/// The writer may never set, clear or fake the label a fact carries (see
/// `model::store::TEETH_TAG_PREFIX`'s own doc comment). Checked against the
/// CALLER'S OWN tags, as given in `args`, before anything else looks at them:
/// the label is only a readable copy of THOR's trial record, and the trial
/// (`serve::teeth::trial_for_write`) is the one place that writes it. The
/// store refuses a new label with no record behind it for every other writer
/// too; this is the friendlier message for the one door an agent uses.
///
/// THOR's evaluation start records are covered too: an id beginning
/// with `evaluation-start-` and the tag `evaluation-start` are THOR's own. The
/// store's reserved-id fence is the authority (`model::store::fence`); this is
/// the friendlier first message.
///
/// THOR's own open points are covered too: an id THOR keeps for them
/// (`model::store::is_machine_point_id`) is never a writer's. Their TAGS are
/// refused by `refuse_an_open_point_tag`, which a revise calls once it has
/// read the item (a legacy point keeps the tag it already has).
pub(crate) fn refuse_a_forged_teeth_tag(id: &str, tags: &[String]) -> Result<(), String> {
    if model::store::is_machine_point_id(id.trim()) {
        return Err(format!(
            "{} Nothing was written: '{}' is an id THOR keeps for its own open points - it writes one when something \
             only the owner can lift holds a rule, and closes it at the first evaluation start after that lifts. Give \
             your own item another id; to move a stuck rule, run THOR's trial on it (mcp__thor__revise with only the \
             rule's id) and make the one fix it names.",
            model::store::MACHINE_POINT_REFUSAL,
            id.trim()
        ));
    }
    if id.trim().starts_with(model::store::EVALUATION_START_PREFIX) {
        return Err(format!(
            "invalid 'id': '{id}' begins with '{prefix}', which THOR keeps for its own record of an evaluation start - \
             only THOR writes one, when an evaluation starts, and nothing else may change it. Nothing was written. \
             Give your own item an id that does not begin with '{prefix}' (for an evaluation report: \
             'eval-<project>-<date>', or that id with -2, -3 ... added when it is already taken).",
            id = id.trim(),
            prefix = model::store::EVALUATION_START_PREFIX
        ));
    }
    if tags.iter().any(|t| t == model::store::EVALUATION_START_TAG) {
        return Err(format!(
            "invalid 'tags': '{tag}' is THOR's own tag for its record of an evaluation start - only THOR writes it. \
             Nothing was written. Drop '{tag}' from the tags (an evaluation report carries '{report}' instead).",
            tag = model::store::EVALUATION_START_TAG,
            report = model::store::EVALUATION_REPORT_TAG
        ));
    }
    if let Some(bad) = tags.iter().find(|t| t.starts_with(model::store::TEETH_TAG_PREFIX)) {
        return Err(format!(
            "invalid 'tags': '{bad}' starts with '{prefix}', which this tool reserves for itself - whether a \
             rule is on the rule track (a proven guard, or wired) or a note is decided by THOR's own trial of \
             it, never by what a caller writes in 'tags'. Drop it: every rule and orientation is tried when it \
             is written, and the label its verdict implies is added once the write goes through.",
            prefix = model::store::TEETH_TAG_PREFIX
        ));
    }
    Ok(())
}

/// Open points are written and closed by THOR itself: a caller may
/// not put the tag `open-point`, or a tag starting `about:` or `blocker:`, on
/// anything. Checked against the tags THE CALLER SUPPLIES that the item does
/// not already carry - `existing` is the head a revise replaces - so a legacy
/// open point (filed by an agent before this build) can still be corrected
/// or retracted; it just settles nothing and holds no filing.
///
/// A Report tagged `open-point` that names a heavy rule would count that rule as settled for the
/// evaluation filing, which is why nobody but THOR files one.
pub(crate) fn refuse_an_open_point_tag(tags: &[String], existing: Option<&Item>) -> Result<(), String> {
    let carried = |tag: &String| existing.is_some_and(|e| e.tags.contains(tag));
    let Some(bad) = tags.iter().find(|t| model::store::is_open_point_tag(t) && !carried(t)) else { return Ok(()) };
    Err(format!(
        "{}. Nothing was written: the tag '{bad}' marks THOR's own record of what holds a rule, and nobody files one. \
         Drop the tag. If a rule cannot be decided yet, run THOR's trial on it (mcp__thor__revise with only the rule's \
         id) and make the one fix it names; a rule held by something only the owner can lift gets its open point from \
         THOR at the next evaluation start.",
        model::store::OPEN_POINT_REFUSAL
    ))
}

/// The three dispute arguments of a write, as the trial reads
/// them. Each entry is a whole call or span; the trial refuses an empty one.
pub(crate) fn disputes_of(legitimate_calls: &[String], may_change: &[String], accept_refusing: &[String]) -> serve::teeth::Disputes {
    serve::teeth::Disputes {
        legitimate_calls: legitimate_calls.to_vec(),
        may_change: may_change.to_vec(),
        accept_refusing: accept_refusing.to_vec(),
    }
}

/// What a refusal says about the reason it was given, by its length in characters.
fn reason_given(chars: usize) -> String {
    match chars {
        0 => "none was given".to_string(),
        n => format!("the one given is {n} characters"),
    }
}

/// A dispute needs its reason: a wrong dispute turns a rule that bites into a note that can never
/// refuse anything, so the writer must say why. Refuses a
/// write that names any of the three dispute arguments with a `because` of
/// fewer than `DISPUTE_REASON_MIN_CHARS` characters, offering the better path
/// first. Nothing is tried or written on a refusal.
pub(crate) fn refuse_a_dispute_without_reason(
    because: Option<&str>,
    legitimate_calls: &[String],
    may_change: &[String],
    accept_refusing: &[String],
) -> Result<(), String> {
    let named: Vec<&str> = [
        ("legitimate_calls", !legitimate_calls.is_empty()),
        ("may_change", !may_change.is_empty()),
        ("accept_refusing", !accept_refusing.is_empty()),
    ]
    .iter()
    .filter(|(_, used)| *used)
    .map(|(name, _)| *name)
    .collect();
    if named.is_empty() {
        return Ok(());
    }
    let said = because.map(str::trim).unwrap_or("");
    let min = model::store::DISPUTE_REASON_MIN_CHARS;
    if said.chars().count() >= min {
        return Ok(());
    }
    let have = reason_given(said.chars().count());
    Err(format!(
        "REFUSED: {} is a dispute, and a dispute needs 'because': one sentence of at least {min} characters saying WHY the \
         named span may change, or why the call is legitimate, while the rule stays true ({have}). Nothing was written. \
         THE BETTER PATH FIRST: first try to hang a check on the literal that IS the rule's subject (name it in the \
         rule's text, then pass check_kind and check_literals); dispute only an incidental span. A dispute turns a rule \
         that bites into a note that can never refuse anything, and a wrong one stays hidden until someone audits it. \
         If the span really is incidental, send the same call again with because, for example: because: \"the version \
         number moves with every release, so that line may change while the rule stays true\". The reason is kept in \
         this item's history (see 'history') and shown to the owner at the next evaluation.",
        named.join(", ")
    ))
}

/// CALL 2 OF AN EVALUATION'S DISPUTES holds the same floor as writing one: a
/// revise that carries a `because` and no check and no dispute argument, on a
/// rule that stands on a dispute, is the confirmation of that dispute - and a
/// reason shorter than `DISPUTE_REASON_MIN_CHARS` characters is refused, as
/// the same reason is when the dispute is written. (THOR's settlement counts
/// only a reason of that length too, so a filler would settle nothing either
/// way; refusing it here says so at once.) A revise of a rule with no dispute,
/// or one that hangs a check, keeps its own `because` rules.
pub(crate) fn refuse_a_short_confirmation(store: &EventStore, args: &ReviseArgs) -> Result<(), String> {
    let Some(because) = args.because.as_deref() else { return Ok(()) };
    let names_check = args.check_kind.is_some()
        || args.check_path.is_some()
        || args.check_literal.is_some()
        || !args.check_literals.is_empty()
        || args.clear_check;
    let names_dispute = !args.legitimate_calls.is_empty() || !args.may_change.is_empty() || !args.accept_refusing.is_empty();
    let said = because.trim().chars().count();
    let min = model::store::DISPUTE_REASON_MIN_CHARS;
    if names_check || names_dispute || said >= min {
        return Ok(());
    }
    let Some(dispute) = model::store::current_dispute_in_words(store, args.id.trim()) else { return Ok(()) };
    let have = reason_given(said);
    Err(format!(
        "REFUSED: '{}' stands on a dispute ({dispute}), and confirming it needs a 'because': one sentence of at least {min} \
         characters saying WHY the named span may change, or why the call is legitimate, while the rule stays true ({have}). \
         Nothing was written. Open the rule and the file or command it is about first: if the disputed literal IS the rule's \
         subject, hang the real check instead (name it in the text and pass check_kind and check_literals); if the rule is \
         simply wrong, retract it with a reason. For an incidental span, send the same call again with your own reason, for \
         example: because: \"the version number moves with every release, so that line may change while the rule stays true\"",
        args.id.trim()
    ))
}

/// A resolve discards heads. Discarding the head of a pinned note or of a rule
/// that needs the owner's go, in favour of one that loosens it (no pin, a
/// weaker check, no owner-approval, or a retraction), is a loosening like any
/// revise or retract of it, and passes the same gates: the owner's own quoted
/// words (`serve::unpin_gate::owner_rule_go`, `serve::unpin_gate::judge`).
pub(crate) fn refuse_a_resolve_that_loosens(
    s: &EventStore,
    args: &ResolveArgs,
    root: Option<&std::path::Path>,
    session: Option<&str>,
) -> Result<(), String> {
    let events = s.get_events_by_entity(&args.id).map_err(|e| format!("could not resolve: {e}"))?;
    let kept = events.iter().find(|e| e.this_hash == args.keep);
    let kept_item = kept.filter(|e| e.kind != thor_core::event_store::EventKind::FactRetracted).and_then(|e| model::store::parse_body(&e.body).ok());
    for rev in &args.discard {
        let Some(event) = events.iter().find(|e| e.this_hash == *rev) else { continue };
        if event.kind == thor_core::event_store::EventKind::FactRetracted {
            continue;
        }
        // A head that cannot be read cannot be judged: whether it is a pinned or owner-approval
        // rule is unknown, so discarding it is refused rather than waved through.
        let old = model::store::parse_body(&event.body).map_err(|e| {
            format!(
                "REFUSED: the head {rev} cannot be read as a note ({e}), so whether discarding it loosens a pinned or                  owner-approval rule could not be checked. Nothing was changed."
            )
        })?;
        let pinned = serve::unpin_gate::is_pinned(&old.bindings);
        let owner = model::store::is_owner_approval(&normalized_item(&old));
        if !pinned && !owner {
            continue;
        }
        let (what, unpinned) = match &kept_item {
            Some(new) => (
                model::gate::owner_rule_loosened(&normalized_item(&old), &normalized_item(new)),
                pinned && !serve::unpin_gate::is_pinned(&new.bindings),
            ),
            None => (vec!["the head you keep is a retraction, or cannot be read as a note".to_string()], pinned),
        };
        if owner && !what.is_empty() {
            serve::unpin_gate::owner_rule_go(s, &args.id, args.because.as_deref(), session, serve::time::now_unix(), &what, "because")?;
        }
        if unpinned {
            let root = gate_root(root)?;
            serve::unpin_gate::judge(s, &old, args.because.as_deref(), &root, session, serve::time::now_unix(), serve::unpin_gate::Takedown::Revise)?;
        }
    }
    Ok(())
}

/// The folder the unpin gate judges a pinned note's check in: the checkout this server was started
/// in, else its working folder. With neither the gate has nowhere to look, and an empty path would
/// read every file as missing, so the call is refused instead.
pub(crate) fn gate_root(root: Option<&Path>) -> Result<PathBuf, String> {
    root.map(Path::to_path_buf).or_else(|| std::env::current_dir().ok()).ok_or_else(|| {
        "REFUSED: this server has no checkout and its working folder cannot be read, so there is nowhere to judge the \
            note's check. Nothing was changed. Start the tool server inside the project's folder."
            .to_string()
    })
}

/// A write to an item an open evaluation froze may only be made by an attested THOR call of the
/// evaluating session; any other write would make that evaluation's filing refused. A call whose
/// in-flight check already says side door is therefore refused here, before anything is written,
/// so a script or a second client learns it at once and the evaluation stands. Every other write
/// through a side door still lands (it simply never counts as attested), and a verdict (`mark`)
/// is never refused here: it settles nothing and is listed in the machine section.
pub(crate) fn refuse_a_side_door_on_a_frozen_item(store: &EventStore, id: &str, att: &model::store::Att) -> Result<(), String> {
    if att.inflight.as_deref() != Some(model::store::INFLIGHT_SIDE_DOOR) {
        return Ok(());
    }
    let Some(start) = model::store::open_evaluation_freezing(store, id.trim()) else { return Ok(()) };
    let door = att.side_door.as_deref().unwrap_or("no reason recorded");
    Err(model::store::refusal_sentence(&model::store::frozen_side_door_refusal(id.trim(), &start, door)))
}

/// Refuse a check that holds only in the linked worktree this server was
/// started in, and not in its main checkout.
///
/// Every check is judged against the main checkout, by doctor and by the commit gates that sweep a
/// project's checks. A `contains` check on code that exists only in an uncommitted worktree is
/// false on main and would block every commit there. A check whose literal or file exists only in
/// the worktree is a claim about work that has not landed; it belongs after the merge.
pub(crate) fn refuse_a_worktree_only_check(
    check: Option<&model::item::Check>,
    root: Option<&std::path::Path>,
    worktree: Option<&std::path::Path>,
) -> Result<(), String> {
    let (Some(check), Some(root), Some(worktree)) = (check, root, worktree) else { return Ok(()) };
    if worktree == root {
        return Ok(());
    }
    let here = model::check::run(check, worktree);
    let main = model::check::run(check, root);
    if here == model::check::Outcome::Holds && main != model::check::Outcome::Holds {
        return Err(format!(
            "REFUSED: this check holds only in your worktree ('{}') and not in the main checkout ('{}') - the one \
             every check is judged against, by doctor and by the commit gates. Stored now, it would read as a false \
             memory there and block unrelated commits. Attach it once this change is merged into the main checkout; \
             until then, store the fact without the check (its falsifier still says what would prove it wrong).",
            worktree.display(),
            root.display()
        ));
    }
    Ok(())
}
