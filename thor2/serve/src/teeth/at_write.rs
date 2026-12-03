//! The trial at the write gate: the outcome for a write and the refused-write record.

use super::*;

// ------------------------------------------------------------ at the write
//
// Every Rule/Orientation write through a write tool (remember, revise, pin,
// unpin, and a replica's queued write at the drain) goes through here (step
// 8): its trial decides the check it is stored with, its `teeth:` label and
// its record, or refuses it. A write that changes nothing a trial tries
// (tags, falsifier, expires, key) runs no trial and keeps the last matching
// record.

/// What THOR's trial decided for one write.
#[derive(Debug, Clone)]
pub enum WriteTrial {
    /// No trial ran: the kind is never tried, or the write changes nothing a
    /// trial tries. `item` keeps the head's `teeth:` label.
    Unchanged { item: Item, receipt: Vec<String> },
    /// Tried: write `item` (its check and label as the verdict decided) with
    /// `record`. `because` is the trial's own reason when it cleared a check
    /// the item carried before and the writer gave none - it goes into the
    /// item's history.
    Tried { item: Item, record: Box<TrialRecord>, outcome: Outcome, receipt: Vec<String>, because: Option<String> },
    /// Refused: nothing may be written on the item. Recorded once as a
    /// `GateRefused` by `teeth-write`.
    Refused { code: RefuseCode, message: String, receipt: Vec<String> },
}

/// The log seq of the trial record `id`'s head is judged by, when one counts.
fn record_seq(store: &EventStore, id: &str) -> Option<i64> {
    let events = store.get_events_by_entity(id).ok()?;
    events.iter().rev().find_map(|e| matches!(model::store::trial_of(e), Ok(Some(_))).then_some(e.seq))
}

/// Record a write the trial refused (`model::store::record_refused_write`),
/// as THOR's `teeth-write` actor.
pub fn record_refused_write(
    store: &mut EventStore,
    session_id: &str,
    id: &str,
    code: RefuseCode,
    forcing: &[String],
    text: &str,
) -> Result<Event, WriteError> {
    model::store::record_refused_write(
        store,
        session_id,
        SystemActor::new(model::store::TEETH_WRITE_ACTOR),
        id,
        code.as_str(),
        forcing,
        text,
    )
}

/// THOR's trial of one write (see this section's banner). `item` is the item
/// exactly as the writer asked for it, `before` the head it replaces (a
/// revise, pin or unpin), `because` the writer's own. `retry_undecided`: a
/// revise that names no field at all still runs the trial when no trial
/// record counts for the head - the one way an old rule is tried without
/// inventing a change to it.
// Each argument is a different input of one operation, passed as they are by its 6 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn trial_for_write(
    store: &mut EventStore,
    db: Option<&Path>,
    session: &SessionCtx,
    corpus: &mut Corpus,
    item: &Item,
    before: Option<&Item>,
    because: Option<&str>,
    disputes: &Disputes,
    retry_undecided: bool,
) -> WriteTrial {
    if !item.kind.can_fire() {
        return WriteTrial::Unchanged { item: item.clone(), receipt: Vec::new() };
    }
    if let Some(before) = before {
        let verdict = model::store::current_verdict(store, &item.id);
        let retry = retry_undecided && matches!(verdict, model::store::CurrentVerdict::Undecided { .. });
        // A dispute the head does not stand on yet IS something a trial reads:
        // a revise that only adds or changes one must run the trial with it.
        let new_dispute = !disputes.is_empty() && *disputes != standing_disputes(store, before);
        if !retry && !new_dispute && model::store::fingerprint(before) == model::store::fingerprint(item) {
            // The label is the head's own: a writer never sets one, and a
            // write that changes nothing tried keeps the one the head has.
            let mut kept = item.clone();
            kept.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            kept.tags.extend(before.tags.iter().filter(|t| t.starts_with(model::store::TEETH_TAG_PREFIX)).cloned());
            let line = match (&verdict, record_seq(store, &item.id)) {
                (model::store::CurrentVerdict::Undecided { why }, _) => format!(
                    "teeth: undecided - {why}. This write changes nothing a trial tries (its text, anchors, check, \
                     project and severity), so none ran"
                ),
                (_, Some(seq)) => format!(
                    "teeth unchanged: the trial at log seq {seq} still matches its text, anchors, check, project and \
                     severity"
                ),
                (_, None) => "teeth unchanged".to_string(),
            };
            // A rule an open evaluation still owes is NOT settled by a write
            // that changes nothing: say so before the reassuring line.
            let line = match crate::eval_session::still_owed(store, item) {
                Ok(Some(owed)) => format!("{owed} - {line}"),
                Ok(None) => line,
                Err(error) => format!("whether an open evaluation still owes this rule could not be checked ({error}) - {line}"),
            };
            return WriteTrial::Unchanged { item: kept, receipt: vec![line] };
        }
    }
    corpus.refresh(store);
    let root = model::checkout::check_root(store, item);
    let hist = history_for_write(store, before, item, because);
    let parent_rev = before.and_then(|_| head(store, &item.id).ok()).map(|(_, rev)| rev);
    let trial_result = {
        let env = Env { store, db };
        let write = Write { item, before, because, parent_rev };
        trial(&env, &write, &root, session, corpus, disputes, &hist)
    };
    match trial_result.outcome.clone() {
        Outcome::Refuse { code, message } => {
            let session_id = session.session_id.as_deref().unwrap_or("mcp");
            if let Err(e) = record_refused_write(store, session_id, &item.id, code, &trial_result.forcing, &item.text) {
                crate::trace::point(&format!("teeth: the refused write of '{}' was not recorded: {e}", item.id));
            }
            WriteTrial::Refused { code, message, receipt: trial_result.receipt }
        }
        outcome => {
            let stored = stored_item(item, &trial_result).expect("only a refusal has no stored item");
            let record = trial_result.record.clone().expect("only a refusal has no record");
            let cleared = before.is_some_and(|b| b.check.is_some()) && stored.check.is_none();
            let trial_because = match (cleared, because.map(str::trim).filter(|b| !b.is_empty())) {
                (true, None) => Some(format!(
                    "THOR's trial put it on the note track: {}",
                    trial_result.receipt.first().cloned().unwrap_or_else(|| "no tooth holds".to_string())
                )),
                _ => None,
            };
            WriteTrial::Tried { item: stored, record: Box::new(record), outcome, receipt: trial_result.receipt, because: trial_because }
        }
    }
}
