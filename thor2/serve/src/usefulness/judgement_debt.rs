use super::*;

/// How many SESSIONS an item must have fired in, since its last verdict, before
/// it is owed one - asked about inside the project's evaluation only, never at
/// a turn's end. It counts once per session, however often the item
/// was shown there (the owner's the number then means
/// that many sessions). One number shared by the evaluation's judgement list, the filing
/// gate and doctor, so none of them can drift from it. It was 40 until
/// Which was too high to ever ask anything: every evaluation report
/// of the previous two weeks listed 0 items while hundreds of notes were served
/// again and again and never judged. The evaluation lists at most
/// `model::store::judgement_list_cap` of the owed notes, most-served first, so the
/// lower threshold does not turn into a wall of verdicts.
///
/// "SINCE its last verdict", not "with no verdict ever", and the difference
/// is the whole point. A lifetime judged-set meant one answer settled an
/// item for good, which is the same defect `decay::is_stale` carried until
/// A verdict given once, about an item that has since drifted,
/// outranked a reader who would answer differently today. It also made the
/// cheap answer the damaging one, because the debt asks first about the
/// items that fire most - exactly the ones whose bindings are worth
/// revisiting. Ten more sessions is a long way to earn a second question.
pub const JUDGEMENT_DEBT_AFTER: usize = 10;

/// The fewest notes one evaluation lists for a verdict when anything is owed,
/// most-served first - the owner's the
/// list grows with the backlog up to `model::store::EVALUATION_JUDGEMENT_LIST_MAX`
/// (`model::store::judgement_list_cap`). Mirrors
/// `model::store::EVALUATION_JUDGEMENT_LIST_MIN` (kept equal by a test).
pub const EVALUATION_JUDGEMENT_LIST_MIN: usize = 5;

/// The actor the hook stamps on every delivery (`ItemServed`) it records for
/// a real assistant session - and the ONLY actor whose firings ever become
/// judgement debt (`served_since_last_verdict` below).
///
/// WHY THIS IS THE RULE, NOT A PREFERENCE. A program that is
/// not an assistant can now drive this memory's own moment boundary too - it
/// asks `hook` what applies before a LOCAL model acts - and its firings are
/// recorded exactly like an assistant's: same event kind, same log. Every
/// recorded firing feeds the judgement debt, the standing question "did this
/// item belong where it fired", and the only one who can ever answer that is
/// an assistant session that was actually there to see it fire. A verdict
/// guessed from a list, without having been there, is precisely the guessed
/// verdict this project's own evaluation routine forbids. So a firing counts
/// toward the debt only when it was served to someone who could ever be
/// asked to judge it - identified here by actor, since that is the one
/// column every delivery already carries and the hook already stamps
/// consistently. Every other actor's own firings stay VISIBLE
/// (`served_to_other_actors` below) but can never become somebody else's
/// debt.
pub const ASSISTANT_DELIVERY_ACTOR: &str = "hook";

/// How many times each item has fired since its own last verdict - a mark of
/// usefulness OR noise resets its running count back to zero, same as a
/// verdict resets `judgement_debt`'s own question about that item. Extracted
/// From `bin/serve/hook_stop.rs`'s `judgement_debt`, which does not fold
/// this inline: that left `ops::health` with no honest way to report the
/// same backlog the Stop hook actually acts on short of hand-rolling a
/// second copy of this exact fold and risking it drift from the real one.
/// One fold, two callers now (`judgement_debt` and `judgement_debt_counts`
/// below).
///
/// COUNTS ONLY A SERVING WHOSE ACTOR IS `ASSISTANT_DELIVERY_ACTOR`
/// (- see that constant's own doc comment for why). A verdict
/// still resets the count regardless of who was served in between: a
/// verdict is about the ITEM, not about the audience, so `ItemMarkedUseful`/
/// `ItemMarkedNoise` are never filtered by actor here, only `ItemServed` is.
/// An item served only by another actor therefore never even gets an entry
/// in the returned map - exactly as if it had never fired at all - which is
/// what keeps it out of `owed_items` below, and so out of the judgement debt
/// entirely.
///
/// ONLY AN ATTESTED VERDICT RESETS THE COUNT. Measured: a
/// `serve mark` typed into a shell cleared an item's debt exactly as a
/// verdict of the session that saw it fire did, so the debt could be paid by
/// anything that can run a program. A verdict resets its item's count here
/// only once its recorded verification (`model::store::attested_write_seqs`,
/// written at a Stop of the session by `crate::attest::
/// record_write_verifications`) says it was made through an attested THOR
/// call. A verdict from the CLI, a second client or an older binary is still
/// written, and still counts for decay, but clears no debt (`unattested_
/// verdicts` below, which doctor names); one made this turn counts from the
/// Stop that verifies it.
pub fn served_since_last_verdict(store: &EventStore) -> HashMap<String, usize> {
    let Ok(events) = store.firings_and_verdicts() else { return HashMap::new() };
    let attested = model::store::attested_write_seqs(store).unwrap_or_default();
    // Counted once per session: the sessions served since the last
    // verdict, and only the firings that still count (`counted_sessions`).
    let mut servings: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for (seq, kind, id, actor, session) in events {
        match kind {
            EventKind::ItemServed if actor == ASSISTANT_DELIVERY_ACTOR => {
                servings.entry(id).or_default().push((seq, session));
            }
            EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise if attested.contains(&seq) => {
                servings.insert(id, Vec::new());
            }
            _ => {}
        }
    }
    servings
        .into_iter()
        .map(|(id, list)| {
            // A log that cannot be read counts every session, as before the bindings were checked.
            let n = model::store::counted_sessions(store, &id, &list)
                .map_or_else(|_| list.iter().map(|(_, s)| s).collect::<std::collections::HashSet<_>>().len(), |sessions| sessions.len());
            (id, n)
        })
        .collect()
}

/// How many verdicts (`ItemMarkedUseful`/`ItemMarkedNoise`) on the log have
/// no recorded verification saying they were made through an attested THOR
/// call - the ones `served_since_last_verdict` above never resets on. Doctor
/// names this count, so a verdict that cleared nothing is never silent.
pub fn unattested_verdicts(store: &EventStore) -> usize {
    let Ok(events) = store.firings_and_verdicts() else { return 0 };
    let attested = model::store::attested_write_seqs(store).unwrap_or_default();
    events
        .iter()
        .filter(|(seq, kind, ..)| {
            matches!(kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise) && !attested.contains(seq)
        })
        .count()
}

/// How many firings each NON-assistant actor has ever received, across
/// every item together - a plain count, never fed into the judgement debt
/// (see `ASSISTANT_DELIVERY_ACTOR`'s own doc comment for why only an
/// assistant's own firings ever become debt). Exists so that traffic stays
/// VISIBLE instead of silently vanishing the moment `served_since_last_
/// verdict` above stopped counting it - `ops::health::judgement_debt_line`
/// names this map instead of staying quiet about it. Never includes
/// `ASSISTANT_DELIVERY_ACTOR` itself: that traffic is exactly what `served_
/// since_last_verdict` above already counts, and counting it twice, in two
/// different shapes, would only invite the two to drift apart.
pub fn served_to_other_actors(store: &EventStore) -> HashMap<String, usize> {
    let Ok(events) = store.event_kinds_with_actor() else { return HashMap::new() };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (kind, _id, actor) in events {
        if kind == EventKind::ItemServed && actor != ASSISTANT_DELIVERY_ACTOR {
            *counts.entry(actor).or_default() += 1;
        }
    }
    counts
}

/// Whether `bindings` carries the `Always` binding - THE one definition of
/// "pinned" every judgement-debt surface now shares, so the four places that
/// ask "is this owed a verdict" (the Stop-time ask, doctor's two judgement-
/// debt lines, and the evaluation debt's own owed count) can never drift
/// apart about what "pinned" means. `owed_items` below routes three of the
/// four through this directly; `bin/serve/hook_stop.rs`'s own `judgement_debt` (the
/// Stop-time ask) calls it too, since it cannot call `owed_items` itself -
/// see that function's own doc comment for why its session-scoped filters
/// keep it a separate fold - but must still exclude the identical set.
///
/// The identical literal test already lives, unshared, in
/// `serve::decay::DecayContext::is_stale`, `ops::health::unjudged_line`/
/// `pinned_line`, and the `pin`/`unpin` tools (`mcp::lib`); none of those are
/// part of the judgement debt this closes, so none of them are routed
/// through this function today - left as they are, on purpose, rather than
/// widening this change to a repository-wide rename.
pub fn is_pinned(bindings: &[model::item::Binding]) -> bool {
    bindings.iter().any(|b| matches!(b, model::item::Binding::Always))
}

/// One live, non-pinned item over the judgement-debt threshold, before any
/// checkout scoping - the single fold `judgement_debt_counts` and
/// `judgement_debt_named` below both build on, so a store-wide count and a
/// checkout's own named list can never quietly disagree about what "owed"
/// means the way two independent folds could drift apart.
pub(crate) struct Owed {
    pub(crate) id: String,
    pub(crate) count: usize,
    pub(crate) project: Option<String>,
    pub(crate) kind: model::item::Kind,
    pub(crate) bindings: Vec<model::item::Binding>,
}

/// Every live, non-pinned item served `JUDGEMENT_DEBT_AFTER`+ times since its
/// own last verdict, unscoped by project. Extracted out of
/// `judgement_debt_counts`'s own body so `judgement_debt_named` can share the
/// exact same "owed" definition instead of re-deriving it and risking a
/// second copy that silently drifts from the first - the same reasoning
/// `served_since_last_verdict`'s own doc comment already gives for why it is
/// one fold with two callers rather than two folds.
///
/// PINNED (`Always`-bound) ITEMS EXCLUDED HERE, - reversed
/// back from the brief window (to today) where `judgement_debt`
/// counted them on purpose (see that function's own doc comment for the full
/// history of both defects). `serve::decay::DecayContext::is_stale` already
/// ignores a verdict on an `Always`-bound item outright ("an Always-bound
/// item is NEVER stale... it is what Always means"), so a verdict recorded
/// here would change nothing anywhere in the system: asking for one, and
/// spending a whole evaluation judging one, is pure waste. Measured the day
/// this reversed: the named list carried more than thirty Always-bound
/// items, two of them pinned by the owner on purpose, and an evaluation was
/// spent judging every one of them for nothing.
pub(crate) fn owed_items(store: &EventStore) -> Vec<Owed> {
    let served = served_since_last_verdict(store);
    let live = crate::live::live_items(store);
    let live_by_id: HashMap<&str, &crate::live::LiveItem> = live.iter().map(|li| (li.id.as_str(), li)).collect();
    let candidates: Vec<Owed> = served
        .into_iter()
        .filter(|(_, count)| *count >= JUDGEMENT_DEBT_AFTER)
        .filter_map(|(id, count)| {
            let li = live_by_id.get(id.as_str())?;
            Some(Owed { id, count, project: li.item.project.clone(), kind: li.item.kind, bindings: li.item.bindings.clone() })
        })
        .filter(|o| !is_pinned(&o.bindings))
        .collect();
    if candidates.is_empty() {
        return candidates;
    }
    // An item silenced at every place it fired since its last verdict can never
    // fire again there, so no evaluation can list it: it owes nothing.
    let decay = crate::decay::DecayContext::load(store);
    let attested = model::store::attested_write_seqs(store).unwrap_or_default();
    candidates
        .into_iter()
        .filter(|o| !live_by_id.get(o.id.as_str()).is_some_and(|li| silenced_wherever_it_fired(store, &decay, &attested, &li.item)))
        .collect()
}

/// Whether `item` is silenced (`DecayContext::is_stale_at_place`) at every place
/// it has fired since its last attested verdict. A serving that recorded no
/// place, or one this item has no place for, is not silenced: it can fire there
/// again, and then it is owed as usual.
pub(crate) fn silenced_wherever_it_fired(store: &EventStore, decay: &crate::decay::DecayContext, attested: &HashSet<i64>, item: &model::item::Item) -> bool {
    if decay.is_stale(item) {
        return true;
    }
    let events = store.get_events_by_entity(&item.id).unwrap_or_default();
    let last_verdict = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise) && attested.contains(&e.seq))
        .map(|e| e.seq)
        .max()
        .unwrap_or(0);
    let mut fired = false;
    for event in events.iter().filter(|e| e.seq > last_verdict && e.kind == EventKind::ItemServed && e.actor == ASSISTANT_DELIVERY_ACTOR) {
        fired = true;
        let trigger = serde_json::from_str::<model::served::ItemServed>(&event.body).ok().and_then(|b| b.trigger).unwrap_or_default();
        let places = crate::rank::places_of_trigger(item, &trigger);
        if places.is_empty() || !places.iter().all(|place| decay.is_stale_at_place(item, place)) {
            return false;
        }
    }
    fired
}

/// (store-wide count of items in judgement debt, how many of those this
/// checkout's own project accounts for) - backs a `doctor` line naming both
/// numbers.
///
/// WHY THIS EXISTS SEPARATELY FROM `bin/serve/hook_stop.rs`'s OWN `judgement_debt`.
/// That function additionally scopes to one live session's own
/// `EventStore::served_ids_in_session` - "did the reader being asked ever
/// see this fire" - which only has a truthful answer inside a real session.
/// `doctor` runs cold, outside any session, so it cannot ask that question
/// at all; the honest thing it CAN still report is how large the backlog is
/// store-wide, and how much of it this checkout's own project would ever be
/// asked about (`project::applies_to`: that project by name, or no project
/// at all - global). Scoping doctor's own count to "this session" would not
/// make it more honest, it would make it silent - there is no session here
/// to scope to.
///
/// PINNED ITEMS ARE EXCLUDED, the same as `ops::health::unjudged_line`
/// already excludes them - the two disagreeing, for the few days
/// `judgement_debt` (`bin/serve/hook_stop.rs`) counted them, was exactly the drift
/// `owed_items` now exists to close: this count and `judgement_debt_named`
/// below both read the exclusion from that one shared fold, so a doctor line
/// can never again silently disagree with the mechanism it reports on.
pub fn judgement_debt_counts(store: &EventStore, checkout_project: Option<&str>) -> (usize, usize) {
    let owed = owed_items(store);
    let total = owed.len();
    let in_project =
        owed.iter().filter(|o| crate::project::applies_to(o.project.as_deref(), checkout_project)).count();
    (total, in_project)
}

/// One item over the judgement-debt threshold, NAMED rather than merely
/// counted: its id, how many times it fired since its own last verdict, its
/// kind, and the bindings that say WHERE it fires - the place an evaluation
/// must judge "did it belong there" against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgementDebtItem {
    pub id: String,
    pub count: usize,
    pub kind: model::item::Kind,
    pub bindings: Vec<model::item::Binding>,
    /// WHICH of the bindings above actually fired last - see `model::
    /// served::ItemServed::trigger`'s own doc comment for the three shapes
    /// and the defect this closes (an evaluation could name a binding but
    /// never the place among what it reaches an item had really been
    /// firing). `None` when the item has never fired, when its newest
    /// serving predates this field, or when that serving carried no trigger
    /// of its own (a prompt-triggered serve) - `model::served::last_trigger`
    /// makes no distinction between those three, and neither does this.
    pub last_trigger: Option<String>,
}

/// Why: `judgement_debt_counts` above tells `doctor` how big
/// the backlog is, but never which items make it up - an end-of-session
/// evaluation meant to settle "did it belong where it fired" had only a
/// number to work from, never a list to walk, and the only other route was
/// reading the store by hand (see `ops::health::judgement_debt_line`'s own
/// doc comment for the rest of that history).
///
/// Every item over the threshold that applies to `checkout_project` - its own
/// project, or global - by the exact same `project::applies_to` rule
/// `judgement_debt_counts` already uses for its `in_project` half, so the two
/// can never disagree about which items are this checkout's business. AN ITEM
/// OWED ONLY TO ANOTHER PROJECT IS EXCLUDED HERE, not merely left uncounted:
/// `ops::health::judgement_debt_line` can only ever show one checkout's own
/// worklist, and naming another project's items would send this checkout's
/// owner looking for a place outside his own working copy.
///
/// SORTED BY COUNT DESCENDING, ties broken by id for a deterministic order
/// across runs, so the busiest item - the one a single verdict pays down the
/// most - is always named first.
pub fn judgement_debt_named(store: &EventStore, checkout_project: Option<&str>) -> Vec<JudgementDebtItem> {
    let mut named: Vec<JudgementDebtItem> = owed_items(store)
        .into_iter()
        .filter(|o| crate::project::applies_to(o.project.as_deref(), checkout_project))
        .map(|o| {
            let last_trigger = model::served::last_trigger(store, &o.id);
            JudgementDebtItem { id: o.id, count: o.count, kind: o.kind, bindings: o.bindings, last_trigger }
        })
        .collect();
    named.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.id.cmp(&b.id)));
    named
}
