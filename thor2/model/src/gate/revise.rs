use super::*;

/// A field the existing item carried but the revised item drops. Named so a
/// caller sees exactly which field to carry forward, not just "invalid".
fn dropped_field(name: &'static str) -> Refusal {
    Refusal::new(
        format!("the revise drops the existing '{name}' field"),
        format!("carry the existing '{name}' value forward in the revised item, or revise it deliberately rather than omitting it"),
    )
}

/// The write-time gate for a revise: everything `declare` requires, PLUS no
/// field the existing item had may silently vanish (refusal ground 9).
pub fn revise(existing: &Item, updated: &Item) -> Result<(), Refusal> {
    secret_ground(Some(existing), updated)?;
    teeth_answer_contradictions(Some(existing), updated)?;
    check_machine_section_kept(existing, updated)?;
    // The same concession for ground 20: an item that was ALREADY anchored to
    // nothing but a symbol stays correctable. Refusing those would lock the
    // very backlog this ground exists to drain - you could no longer fix a
    // typo, add a falsifier or re-anchor one without first solving it.
    let carried_symbol_only = !existing.bindings.is_empty()
        && existing
            .bindings
            .iter()
            .all(|b| matches!(b, Binding::Target { kind: TargetKind::Symbol, .. }));
    // The same concession for ground 21: archive material that was ALREADY
    // stored without a scope stays correctable. 603 such items exist, and
    // freezing them until someone files them would make fixing a typo or an
    // expiry impossible - the backlog this ground exists to stop growing.
    let carried_unscoped = existing.project.as_deref().map(str::trim).unwrap_or("").is_empty();
    // The same concession for ground 25: a dead-moment binding the item
    // ALREADY carried stays correctable - only a NEWLY added one is
    // refused. `existing.bindings` itself is the grandfather list here
    // (never a filtered-down "just the dead ones"): ground 25 only ever
    // checks membership of one exact binding at a time, so handing it
    // everything already there costs nothing and needs no separate filter.
    // Only a Rule or Orientation can have carried bindings (archive material
    // may carry none), so only then does "carried nothing" mean an item that
    // was ALREADY stored unbound (ground 1) and stays correctable.
    let carried = existing.kind.can_fire().then_some(existing.bindings.as_slice());
    declare_inner(updated, carried_symbol_only, carried_unscoped, carried)?;
    if !existing.bindings.is_empty() && updated.bindings.is_empty() {
        return Err(dropped_field("bindings"));
    }
    if existing.severity.is_some() && updated.severity.is_none() {
        return Err(dropped_field("severity"));
    }
    if existing.project.is_some() && updated.project.is_none() {
        return Err(dropped_field("project"));
    }
    if !existing.tags.is_empty() && updated.tags.is_empty() {
        return Err(dropped_field("tags"));
    }
    if existing.expires.is_some() && updated.expires.is_none() {
        return Err(dropped_field("expires"));
    }
    if existing.key.is_some() && updated.key.is_none() {
        return Err(dropped_field("key"));
    }
    if existing.falsifier.is_some() && updated.falsifier.is_none() {
        return Err(dropped_field("falsifier"));
    }
    if existing.check.is_some() && updated.check.is_none() {
        return Err(dropped_field("check"));
    }
    // GROUND 30: an open point (`crate::store::OPEN_POINT_TAG`)
    // may be carried forward exactly once - see `crate::store::
    // OPEN_POINT_CARRIED_PREFIX`'s own doc comment for why. Checked against
    // `updated.tags` alone, whichever item carried the open-point tag: a
    // revise that adds the tag AND an over-limit count in the same call is
    // refused exactly like one that only bumped the count on an item that
    // already had it.
    // GROUND 30: an open point stays one until it is
    // CLOSED, and closing is a retraction with a reason. Dropping the tag
    // made the point vanish from every list that asks about it, with no
    // reason recorded - measured on a copy of a real store, one revise did
    // it. Lowering the carried count re-opened the one carry the point has.
    // LEGACY POINTS ONLY: ground 30 judges the open points an
    // agent filed before THOR wrote them itself. THOR's own are written and
    // closed by `eval-machine`, past this gate, and carry no `carried:` tag.
    if existing.tags.iter().any(|t| t == crate::store::OPEN_POINT_TAG) {
        if !updated.tags.iter().any(|t| t == crate::store::OPEN_POINT_TAG) {
            return Err(Refusal::new(
                format!("this revise drops the '{}' tag from an open point", crate::store::OPEN_POINT_TAG),
                "an open point is closed by retracting it with a reason that says how it was resolved - never by \
                 taking its tag away, which hides it from every list that asks about it",
            ));
        }
        if crate::store::open_point_carried_count(&updated.tags) < crate::store::open_point_carried_count(&existing.tags) {
            return Err(Refusal::new(
                "this revise lowers an open point's own carried count",
                "a carry, once made, stays on record - close the point by retracting it with a reason, or ask the \
                 owner what to do with it",
            ));
        }
    }
    if existing.tags.iter().any(|t| t == crate::store::OPEN_POINT_TAG)
        || updated.tags.iter().any(|t| t == crate::store::OPEN_POINT_TAG)
    {
        let new_count = crate::store::open_point_carried_count(&updated.tags);
        if new_count > 1 {
            return Err(Refusal::new(
                format!(
                    "this revise would set an open point's own carried count to {new_count}, but an open point \
                     may be carried forward exactly once"
                ),
                format!(
                    "a second carry needs the owner's own decision, not another automated pass: retract this open \
                     point with a reason if it is resolved, or ask the owner directly what to do with it - never \
                     raise the \
                     '{}' tag past 1",
                    crate::store::OPEN_POINT_CARRIED_PREFIX
                ),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The retract-time gate. `declare`/`revise` above never call this and this
// never calls them: retracting is a different act, the same way `archive` is
// (see `store::retract`'s own doc comment) - it gets its own door rather than
// a ground bolted onto `declare_inner`. Until now that door carried one rule
// only ("a reason is required"), enforced in `store::retract` itself. This is
// the first case that needed a real ground behind it too.

/// GROUND 27: retracting the seeded first-session note
/// (`crate::store::SETUP_NOTE_ID`, seeded by `ops::install::
/// working_contract`) is refused until the owner's own answers are on
/// record.
///
/// Why: The note itself already asks, in its own text,
/// for a first session to walk the owner through AGENTS.md's setup
/// questions before other work, then retract it - and until now that WAS
/// the entire enforcement: prose in a Rule's own body, read or skipped
/// exactly like any other sentence handed to a busy agent, with nothing
/// downstream able to tell a session that actually asked from one that
/// just wanted the note gone. This project has measured that exact shape
/// fail before: the crowding advisory (`serve`'s own Stop-hook debt) sat
/// unread for months as a note beside a write, until it was given a debt
/// that holds the turn instead of a sentence that hopes. This ground is the
/// retract-time half of the identical fix - see `serve::setup_debt` in
/// `serve/src/bin/serve/stop_debts.rs` for the Stop-hook half that holds the turn
/// while the note is still live.
///
/// `answers_recorded` is the caller's job to establish, never this
/// function's: `store::retract` reads whether a live item named
/// `crate::store::OWNER_SETUP_ANSWERS_ID` exists and hands the plain answer
/// in, so this stays exactly as pure as `declare`/`revise` above - no
/// store, no I/O, just two constant strings and a bool.
///
/// Refuses ONLY `SETUP_NOTE_ID`, and only without recorded answers. Every
/// other id, and this same id once the answers exist, clears with
/// `Ok(())` - retract's other rule (a reason is required) is enforced
/// separately, in `store::retract` itself, unconditionally for every id,
/// and is not this ground's concern.
///
/// "The owner does not want any of this" is answered exactly like any other
/// answer: write it down as `OWNER_SETUP_ANSWERS_ID` and this clears. The
/// refusal below says so in as many words - a reluctant owner must never
/// become the one person this note can never stop asking about.
pub fn retract(entity_id: &str, answers_recorded: bool) -> Result<(), Refusal> {
    if entity_id != crate::store::SETUP_NOTE_ID || answers_recorded {
        return Ok(());
    }
    Err(Refusal::new(
        format!(
            "'{}' cannot be retracted yet - nothing on record shows the owner was ever walked \
             through AGENTS.md's \"First session with a new owner\" questions",
            crate::store::SETUP_NOTE_ID
        ),
        format!(
            "raise those questions with him in plain language (how replies should read, which \
             lanes he wants, which starting rules to keep, whether he wants a project marker), \
             apply what he chooses where it belongs - the defaults when he does not engage: short \
             replies, his own language, work lane only, every starting note kept, no waiting - \
             then store what applies as '{}' - a Report with no scope is enough, this id needs \
             none, and \"he does not want any of this\" is itself a valid answer to record. Only \
             then does retracting '{}' go through",
            crate::store::OWNER_SETUP_ANSWERS_ID,
            crate::store::SETUP_NOTE_ID
        ),
    ))
}
