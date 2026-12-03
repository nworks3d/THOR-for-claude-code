use super::*;

/// The refusal for a pin the owner did not ask for in his own words (nothing was written).
pub(crate) fn owner_pin_refusal(id: &str, quoted: &str, record_hint: &str) -> String {
    let unwitnessed = if serve::order_earlier::quote_candidates(quoted).is_empty() {
        ""
    } else {
        " The words you quoted are not one whole message of the last two the owner typed (this turn's or the one before) that names this note (a piece of it, a message about something else, a helper's text and your own text do not count)."
    };
    let unwitnessed = format!("{unwitnessed}{record_hint}");
    format!(
        "REFUSED: nothing was changed. '{id}' would be pinned, which brings it into every conversation, and that start block is the owner's: only he decides what goes in it.{unwitnessed} Ask the owner in one plain sentence whether this has to come along in every conversation (name the note's id '{id}' in your question). When he has said yes in one of his last two messages, repeat the call with `because` holding his whole message between double quotes. If it only matters for one subject, leave Always out and bind the note to its project (a binding of kind project) instead."
    )
}

/// The two ways a pin can be blocked and answered: a place-bound rule (answered by a reason) and
/// a full start block (answered by the owner's go, which makes an overflow pin).
const PIN_BLOCK_ANSWERS: usize = 2;
/// The fewest characters a reason needs to say why a place-bound rule must hold in every conversation.
const PLACE_REASON_MIN_CHARS: usize = 20;

/// THE TWO PIN RULES' WAYS OUT, settled before anything is tried or
/// written. The start block is for rules that hold in every conversation:
///
/// - a write that ADDS `Always` to a rule that names a place is refused unless `because` (at least
///   20 characters) says why it must hold in every conversation; the pin is then written with
///   `PIN_PLACE_REASON_TAG`, the reason is in the item's history and doctor lists it;
/// - a pin that would not fit the full block is refused unless `because` quotes, between double
///   quotes, one whole message the owner typed in one of his last two messages about this note (the hook leaves its
///   witness record, `serve::unpin_gate`, the same check an unpin by the owner's go uses); the pin
///   is then written as an overflow pin (`OVERFLOW_PIN_TAG`), delivered at the first prompt of each
///   context instead of in the block, as far as that second budget goes.
///
/// A pin that already stands is never touched; only the tags it carried stay. A caller's own
/// copies of the two tags are dropped: only this function adds them, after the check. The gate in
/// `model::store::capacity` then judges the item with the tags it carries.
pub(crate) fn settle_pin_exceptions(
    store: &EventStore,
    existing: Option<&Item>,
    updated: &mut Item,
    because: Option<&str>,
    session: Option<&str>,
) -> Result<(), String> {
    use model::store::{PinBlock, OVERFLOW_PIN_TAG, PIN_PLACE_REASON_TAG};
    let markers = [PIN_PLACE_REASON_TAG, OVERFLOW_PIN_TAG];
    // Not pinned: the markers are inert (a take-down keeps the tags the plan carried).
    if !serve::unpin_gate::is_pinned(&updated.bindings) {
        return Ok(());
    }
    updated.tags.retain(|t| !markers.contains(&t.as_str()));
    if let Some(existing) = existing.filter(|e| serve::unpin_gate::is_pinned(&e.bindings)) {
        updated.tags.extend(existing.tags.iter().filter(|t| markers.contains(&t.as_str())).cloned());
        return Ok(());
    }
    // A remember under the id of a live note is refused by the write itself, with its own words.
    if existing.is_none() && model::store::show(store, &updated.id).is_ok() {
        return Ok(());
    }
    let reason = because.map(str::trim).unwrap_or_default();
    let refused = |refusal| format!("REFUSED: {}", model::store::WriteError::Refused(refusal));
    // THE START BLOCK IS THE OWNER'S: a pin is added only on his own go, the very
    // check an unpin on his words uses. His quoted message is also the reason the place rule asks.
    let owner_go = store
        .path()
        .as_deref()
        .is_some_and(|db| serve::unpin_gate::owner_go_recorded(db, &updated.id, reason, session, serve::time::now_unix()));
    if !owner_go {
        let hint = serve::prompt_record::empty_record_hint(store.path().as_deref(), session);
        return Err(owner_pin_refusal(&updated.id, reason, &hint));
    }
    // A pin can be blocked by each of its two exceptions once (the place reason, then the
    // overflow tag); the check after both answers must find the way clear.
    for _ in 0..=PIN_BLOCK_ANSWERS {
        match model::store::pin_block(store, updated).map_err(|e| format!("REFUSED: the pin rules could not be checked: {e}"))? {
            None => return Ok(()),
            Some(PinBlock::PlaceBound(refusal)) => {
                if reason.chars().count() < PLACE_REASON_MIN_CHARS {
                    return Err(refused(refusal));
                }
                updated.tags.push(PIN_PLACE_REASON_TAG.to_string());
            }
            Some(PinBlock::Full { overflow: false, .. }) => updated.tags.push(OVERFLOW_PIN_TAG.to_string()),
            Some(PinBlock::Full { refusal, overflow: true }) => return Err(refused(refusal)),
        }
    }
    Err(format!("REFUSED: '{}' is still blocked from the session start block after both exceptions were applied. Nothing was written.", updated.id))
}

/// Write a pin or unpin: the binding change goes through the same gate and
/// the same trial as any revise (it changes what a trial tries: the reach of
/// the rule), and lands with the trial's record.
// Each argument is a different input of one operation, passed as they are by its 2 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_binding_change(
    store: &mut EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    session: &serve::teeth::SessionCtx,
    existing: &Item,
    updated: &Item,
    because: Option<&str>,
    verb: &str,
    stamp: &Stamp,
    unpin: Option<model::store::UnpinStamp>,
) -> Result<String, String> {
    let mut att = stamp.att();
    att.unpin = unpin;
    refuse_a_side_door_on_a_frozen_item(store, &existing.id, &att)?;
    let root = model::store::project_root_for(store, updated.project.as_deref());
    model::gate::with_project_root(root, || model::gate::revise(&normalized_item(existing), &normalized_item(updated)))
        .map_err(|r| format!("REFUSED: {}", model::store::WriteError::Refused(r)))?;
    let (written, record, notes, trial_because) = match run_trial(
        store,
        corpus,
        session,
        updated,
        Some(existing),
        because,
        &serve::teeth::Disputes::default(),
        false,
    ) {
        serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
        serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt, None),
        serve::teeth::WriteTrial::Tried { item, record, receipt, because, .. } => (item, Some(*record), receipt, because),
    };
    let mut baseline = existing.clone();
    baseline.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
    if written.check.is_none() {
        baseline.check = None;
    }
    let because = because.map(str::to_string).or(trial_because);
    match model::store::revise_tried_scoped(
        store,
        stamp.column(),
        LINEAGE_ID,
        ACTOR,
        &baseline,
        &written,
        existing,
        because.as_deref(),
        None,
        record.as_ref(),
        None,
        Some(&att),
    ) {
        Ok(event) => {
            let mut out = format!("{verb} '{}' (event seq {})", written.id, event.seq);
            for line in notes {
                out.push_str(&format!("\n  note: {line}"));
            }
            Ok(out)
        }
        Err(e) => Err(format!("REFUSED: {e}")),
    }
}
