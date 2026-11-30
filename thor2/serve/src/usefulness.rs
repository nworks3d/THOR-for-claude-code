//! The query side of "was this item ever marked useful" - a plain fold over
//! `ItemMarkedUseful` events in the log, the same shape `serving::serving_stats`
//! already uses for `ItemServed`. Existence only: decay
//! (`crate::decay::DecayContext`) only ever asks "ever, yes or no", never "how
//! many times" - a mark is a permanent, one-way cancellation of decay for that
//! item, not a score.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};

/// Every entity id with at least one `ItemMarkedUseful` event in the log.
/// Fails open like every other reader on this boundary (see
/// `serving::serving_stats`): a broken log yields an empty set rather than an
/// error, since this backs a serve-path decision, not a write path.
///
/// Reads `EventStore::event_kinds` (kind + entity_id only), not
/// `get_all_events`: this fold never looks at a body, a hash, or an actor, so
/// there is no reason to pay for a fully materialized `Event` - body and
/// body_ch included - on every row of the whole log to get there.
pub fn ever_marked_useful(store: &EventStore) -> HashSet<String> {
    let Ok(events) = store.event_kinds() else { return HashSet::new() };
    events
        .into_iter()
        .filter(|(kind, _)| *kind == EventKind::ItemMarkedUseful)
        .map(|(_, entity_id)| entity_id)
        .collect()
}

/// How many times each entity has been called noise, folded from
/// `ItemMarkedNoise` events. A COUNT, not existence: one stray judgement must
/// not retire a rule, a repeated one should - see `crate::decay` for the
/// threshold and where it comes from.
///
/// Fails open like every other reader on this boundary: a broken log yields
/// an empty map, so nothing is ever retired because the log could not be
/// read. Reads `EventStore::event_kinds`, same reasoning as
/// `ever_marked_useful` above.
pub fn noise_counts(store: &EventStore) -> HashMap<String, usize> {
    let Ok(events) = store.event_kinds() else { return HashMap::new() };
    let mut out: HashMap<String, usize> = HashMap::new();
    for (kind, entity_id) in events {
        if kind == EventKind::ItemMarkedNoise {
            *out.entry(entity_id).or_default() += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_never_marked_is_absent_from_the_set() {
        let store = EventStore::in_memory().unwrap();
        assert!(ever_marked_useful(&store).is_empty());
    }

    #[test]
    fn a_marked_item_is_present_in_the_set() {
        let mut store = EventStore::in_memory().unwrap();
        crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
        let marked = ever_marked_useful(&store);
        assert!(marked.contains("x1"));
    }

    #[test]
    fn marking_the_same_item_twice_still_yields_one_membership() {
        let mut store = EventStore::in_memory().unwrap();
        crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
        crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-03T00:00:00Z", "x1", None).unwrap();
        let marked = ever_marked_useful(&store);
        assert_eq!(marked.len(), 1);
        assert!(marked.contains("x1"));
    }

    #[test]
    fn marking_one_item_never_marks_another() {
        let mut store = EventStore::in_memory().unwrap();
        crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
        let marked = ever_marked_useful(&store);
        assert!(!marked.contains("x2"));
    }
}

/// How many SESSIONS an item must have fired in, since its last verdict, before
/// it is owed one - asked about inside the project's evaluation only, never at
/// a turn's end (step 28). It counts once per session, however often the item
/// was shown there (the owner's decision, 2026-10-02: the number then means
/// that many sessions). One number shared by the evaluation's judgement list, the filing
/// gate and doctor, so none of them can drift from it. It was 40 until
/// 2026-11-01, which was too high to ever ask anything: every evaluation report
/// of the previous two weeks listed 0 items while hundreds of notes were served
/// again and again and never judged. The evaluation lists at most
/// `model::store::judgement_list_cap` of the owed notes, most-served first, so the
/// lower threshold does not turn into a wall of verdicts.
///
/// "SINCE its last verdict", not "with no verdict ever", and the difference
/// is the whole point. A lifetime judged-set meant one answer settled an
/// item for good, which is the same defect `decay::is_stale` carried until
/// 2026-08-08: a verdict given once, about an item that has since drifted,
/// outranked a reader who would answer differently today. It also made the
/// cheap answer the damaging one, because the debt asks first about the
/// items that fire most - exactly the ones whose bindings are worth
/// revisiting. Ten more sessions is a long way to earn a second question.
pub const JUDGEMENT_DEBT_AFTER: usize = 10;

/// The fewest notes one evaluation lists for a verdict when anything is owed,
/// most-served first - the owner's decision of 2026-11-01; since 2026-11-20 the
/// list grows with the backlog up to `model::store::EVALUATION_JUDGEMENT_LIST_MAX`
/// (`model::store::judgement_list_cap`). Mirrors
/// `model::store::EVALUATION_JUDGEMENT_LIST_MIN` (kept equal by a test).
pub const EVALUATION_JUDGEMENT_LIST_MIN: usize = 5;

/// The actor the hook stamps on every delivery (`ItemServed`) it records for
/// a real assistant session - and the ONLY actor whose firings ever become
/// judgement debt (`served_since_last_verdict` below).
///
/// WHY THIS IS THE RULE, NOT A PREFERENCE (2026-09-19). A program that is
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
/// (2026-09-08) from `bin/serve.rs`'s `judgement_debt`, which used to fold
/// this inline: that left `ops::health` with no honest way to report the
/// same backlog the Stop hook actually acts on short of hand-rolling a
/// second copy of this exact fold and risking it drift from the real one.
/// One fold, two callers now (`judgement_debt` and `judgement_debt_counts`
/// below).
///
/// COUNTS ONLY A SERVING WHOSE ACTOR IS `ASSISTANT_DELIVERY_ACTOR`
/// (2026-09-19 - see that constant's own doc comment for why). A verdict
/// still resets the count regardless of who was served in between: a
/// verdict is about the ITEM, not about the audience, so `ItemMarkedUseful`/
/// `ItemMarkedNoise` are never filtered by actor here, only `ItemServed` is.
/// An item served only by another actor therefore never even gets an entry
/// in the returned map - exactly as if it had never fired at all - which is
/// what keeps it out of `owed_items` below, and so out of the judgement debt
/// entirely.
///
/// ONLY AN ATTESTED VERDICT RESETS THE COUNT (step 12, D9). Measured: a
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
    let attested = model::store::attested_write_seqs(store);
    // Counted once per session (step 28): the sessions served since the last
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
    servings.into_iter().map(|(id, list)| { let n = model::store::counted_sessions(store, &id, &list).len(); (id, n) }).collect()
}

/// How many verdicts (`ItemMarkedUseful`/`ItemMarkedNoise`) on the log have
/// no recorded verification saying they were made through an attested THOR
/// call - the ones `served_since_last_verdict` above never resets on. Doctor
/// names this count, so a verdict that cleared nothing is never silent.
pub fn unattested_verdicts(store: &EventStore) -> usize {
    let Ok(events) = store.firings_and_verdicts() else { return 0 };
    let attested = model::store::attested_write_seqs(store);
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

#[cfg(test)]
mod assistant_delivery_actor_tests {
    use super::*;

    /// THE DEFECT THIS PREVENTS (2026-09-19): a program that is not an
    /// assistant now drives this memory's moment boundary too, and its own
    /// firings are recorded under a DIFFERENT actor - they must never count
    /// toward the judgement debt, since no assistant session was ever there
    /// to answer "did this belong where it fired" for them. An assistant's
    /// own firing (the default actor the hook stamps) must still count.
    #[test]
    fn a_firing_under_another_actor_never_raises_the_count_while_an_assistant_firing_does() {
        let mut store = EventStore::in_memory().unwrap();
        crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:00Z", &["x1".to_string()]);
        assert_eq!(
            served_since_last_verdict(&store).get("x1"),
            None,
            "another actor's firing must not even create an entry"
        );

        crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:01Z", &["x1".to_string()]);
        assert_eq!(served_since_last_verdict(&store).get("x1"), Some(&1), "an assistant firing must count");
    }

    /// A verdict is about the ITEM, not the audience: it must reset the
    /// count to zero even when every firing before it came from another
    /// actor, and a firing from another actor after the reset must still
    /// never raise it again.
    #[test]
    fn a_verdict_resets_the_count_even_when_the_firings_came_from_another_actor() {
        let mut store = EventStore::in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:00Z", &["x1".to_string()]);
        assert_eq!(served_since_last_verdict(&store).get("x1"), Some(&1), "fixture sanity: one assistant firing counted");

        crate::attest::fixture::attested_mark(&mut store, root.path(), crate::attest::fixture::SESSION, "x1", false, "toolu_x1");
        assert_eq!(served_since_last_verdict(&store).get("x1"), Some(&0), "an attested verdict resets the count");

        crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:02Z", &["x1".to_string()]);
        assert_eq!(
            served_since_last_verdict(&store).get("x1"),
            Some(&0),
            "another actor's firing after the reset must still never raise it"
        );
    }

    /// Per-actor counts, all items folded together, and the assistant's own
    /// actor never appears - that traffic belongs to `served_since_last_
    /// verdict` alone, never counted twice in two different shapes.
    #[test]
    fn served_to_other_actors_counts_per_actor_and_excludes_the_assistant() {
        let mut store = EventStore::in_memory().unwrap();
        crate::deliver::record_delivery(
            &mut store, "s", "l", "probe", "2026-09-19T00:00:00Z",
            &["x1".to_string(), "x2".to_string()],
        );
        crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:01Z", &["x1".to_string()]);
        crate::deliver::record_delivery(&mut store, "s", "l", "other-actor", "2026-09-19T00:00:02Z", &["x1".to_string()]);
        crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:03Z", &["x1".to_string()]);

        let counts = served_to_other_actors(&store);
        assert_eq!(counts.get("probe"), Some(&3), "two ids in one call plus one more call = three firings");
        assert_eq!(counts.get("other-actor"), Some(&1));
        assert_eq!(counts.get(ASSISTANT_DELIVERY_ACTOR), None, "the assistant's own actor must never appear here");
        assert_eq!(counts.len(), 2);
    }
}

/// D9 (step 12): only a verdict whose call a Stop verified as an attested
/// THOR call clears judgement debt.
#[cfg(test)]
mod attested_verdict_tests {
    use super::*;
    use crate::attest::fixture::{attested_mark, attested_mark_unverified, SESSION};

    fn declare_rule(store: &mut EventStore, id: &str) {
        let item = model::item::Item {
            id: id.to_string(),
            kind: model::item::Kind::Rule,
            text: "Run git status before a commit to see what is staged.".to_string(),
            bindings: vec![model::item::Binding::Target {
                kind: model::item::TargetKind::Command,
                value: "git status".to_string(),
            }],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("A commit made without git status never staged the wrong file.".to_string()),
            check: None,
        };
        model::store::declare(store, "s", "l", "a", &item).unwrap();
    }

    fn fired(store: &mut EventStore, id: &str, times: usize) {
        for i in 0..times {
            let at = format!("2026-09-28T00:{:02}:{:02}Z", i / 60, i % 60);
            crate::deliver::record_delivery(store, &crate::deliver::nth_session(SESSION, i), SESSION, ASSISTANT_DELIVERY_ACTOR, &at, &[id.to_string()]);
        }
    }

    /// R12.5: a verdict from the command line (no stamp) and one from a
    /// second client (stamped, but with no tool call id) are written, verified
    /// at the Stop as unattested, and clear nothing.
    #[test]
    fn an_unattested_verdict_clears_no_debt() {
        let root = tempfile::tempdir().unwrap();
        let mut store = EventStore::in_memory().unwrap();
        declare_rule(&mut store, "fx-rule");
        fired(&mut store, "fx-rule", 41);
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&41));
        crate::mark::record_useful(&mut store, "cli", "cli", "cli", "2026-09-28T01:00:00Z", "fx-rule", None).unwrap();
        let side = model::store::Att { args_sha256: "0".repeat(64), ..Default::default() };
        crate::mark::record_useful(&mut store, SESSION, "mcp", "mcp", "2026-09-28T01:00:01Z", "fx-rule", Some(&side))
            .unwrap();
        crate::attest::record_write_verifications_in(&mut store, SESSION, Some(root.path()));
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&41), "no unattested verdict resets the count");
        assert_eq!(unattested_verdicts(&store), 2);
        assert_eq!(model::store::judgement_debt_in_project(&store, None), vec!["fx-rule".to_string()], "the model mirror agrees");
    }

    /// G12.4: an attested verdict clears the debt - from the Stop that
    /// verifies it, not before - and firings after it count again.
    #[test]
    fn an_attested_verdict_clears_it_from_the_verifying_stop() {
        let root = tempfile::tempdir().unwrap();
        let mut store = EventStore::in_memory().unwrap();
        fired(&mut store, "fx-rule", 41);
        attested_mark_unverified(&mut store, root.path(), SESSION, "fx-rule", false, "toolu_V1");
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&41), "not verified yet");
        assert_eq!(unattested_verdicts(&store), 1);
        crate::attest::record_write_verifications_in(&mut store, SESSION, Some(root.path()));
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&0), "cleared from the verifying Stop");
        assert_eq!(unattested_verdicts(&store), 0);
        fired(&mut store, "fx-rule", 3);
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&3));
        attested_mark(&mut store, root.path(), SESSION, "fx-rule", true, "toolu_V2");
        assert_eq!(served_since_last_verdict(&store).get("fx-rule"), Some(&0), "a noise verdict clears it the same way");
    }
}

/// Whether `bindings` carries the `Always` binding - THE one definition of
/// "pinned" every judgement-debt surface now shares, so the four places that
/// ask "is this owed a verdict" (the Stop-time ask, doctor's two judgement-
/// debt lines, and the evaluation debt's own owed count) can never drift
/// apart about what "pinned" means. `owed_items` below routes three of the
/// four through this directly; `bin/serve.rs`'s own `judgement_debt` (the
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
struct Owed {
    id: String,
    count: usize,
    project: Option<String>,
    kind: model::item::Kind,
    bindings: Vec<model::item::Binding>,
}

/// Every live, non-pinned item served `JUDGEMENT_DEBT_AFTER`+ times since its
/// own last verdict, unscoped by project. Extracted (2026-09-12) out of
/// `judgement_debt_counts`'s own body so `judgement_debt_named` can share the
/// exact same "owed" definition instead of re-deriving it and risking a
/// second copy that silently drifts from the first - the same reasoning
/// `served_since_last_verdict`'s own doc comment already gives for why it is
/// one fold with two callers rather than two folds.
///
/// PINNED (`Always`-bound) ITEMS EXCLUDED HERE, since 2026-09-12 - reversed
/// back from the brief window (2026-09-08 to today) where `judgement_debt`
/// counted them on purpose (see that function's own doc comment for the full
/// history of both defects). `serve::decay::DecayContext::is_stale` already
/// ignores a verdict on an `Always`-bound item outright ("an Always-bound
/// item is NEVER stale... it is what Always means"), so a verdict recorded
/// here would change nothing anywhere in the system: asking for one, and
/// spending a whole evaluation judging one, is pure waste. Measured the day
/// this reversed: the named list carried more than thirty Always-bound
/// items, two of them pinned by the owner on purpose, and an evaluation was
/// spent judging every one of them for nothing.
fn owed_items(store: &EventStore) -> Vec<Owed> {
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
    let attested = model::store::attested_write_seqs(store);
    candidates
        .into_iter()
        .filter(|o| !live_by_id.get(o.id.as_str()).is_some_and(|li| silenced_wherever_it_fired(store, &decay, &attested, &li.item)))
        .collect()
}

/// Whether `item` is silenced (`DecayContext::is_stale_at_place`) at every place
/// it has fired since its last attested verdict. A serving that recorded no
/// place, or one this item has no place for, is not silenced: it can fire there
/// again, and then it is owed as usual.
fn silenced_wherever_it_fired(store: &EventStore, decay: &crate::decay::DecayContext, attested: &HashSet<i64>, item: &model::item::Item) -> bool {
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
/// WHY THIS EXISTS SEPARATELY FROM `bin/serve.rs`'s OWN `judgement_debt`.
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
/// `judgement_debt` (`bin/serve.rs`) counted them, was exactly the drift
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

/// THE GAP THIS CLOSES. `judgement_debt_counts` above tells `doctor` how big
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

#[cfg(test)]
mod judgement_debt_counting_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};

    fn declare(store: &mut EventStore, id: &str, project: Option<&str>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("something worth knowing about {id}"),
            bindings: vec![Binding::Moment(intent::Action::Commit)],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    /// Served under `ASSISTANT_DELIVERY_ACTOR` (2026-09-19): `served_since_
    /// last_verdict` now counts only that actor's own firings toward the
    /// judgement debt (see that constant's own doc comment), so a fixture
    /// meant to actually cross the threshold has to serve under it - the
    /// literal placeholder "t" this helper used before would now be silently
    /// invisible to every count this whole module asserts on.
    fn serve_n(store: &mut EventStore, id: &str, times: usize) {
        for i in 0..times {
            crate::deliver::record_delivery(store, &crate::deliver::nth_session("s", i), "s", ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
        }
    }

    /// `model` cannot import this crate's constants, so it keeps its own copies;
    /// they must never drift apart (the owner's numbers, 2026-11-01).
    #[test]
    fn the_judgement_numbers_are_the_same_in_model_and_serve() {
        assert_eq!(JUDGEMENT_DEBT_AFTER, model::store::JUDGEMENT_DEBT_AFTER);
        assert_eq!(EVALUATION_JUDGEMENT_LIST_MIN, model::store::EVALUATION_JUDGEMENT_LIST_MIN);
        assert_eq!((JUDGEMENT_DEBT_AFTER, EVALUATION_JUDGEMENT_LIST_MIN), (10, 5));
    }

    #[test]
    fn an_empty_store_owes_nothing_anywhere() {
        let store = EventStore::in_memory().unwrap();
        assert_eq!(judgement_debt_counts(&store, None), (0, 0));
        assert_eq!(judgement_debt_counts(&store, Some("thor")), (0, 0));
    }

    #[test]
    fn firing_under_the_threshold_owes_nothing() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "rarely", None);
        serve_n(&mut store, "rarely", JUDGEMENT_DEBT_AFTER - 1);
        assert_eq!(judgement_debt_counts(&store, None), (0, 0));
    }

    #[test]
    fn a_global_item_counts_toward_every_project() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "global-owed", None);
        serve_n(&mut store, "global-owed", JUDGEMENT_DEBT_AFTER);
        assert_eq!(judgement_debt_counts(&store, Some("thor")), (1, 1));
        assert_eq!(judgement_debt_counts(&store, Some("acme")), (1, 1));
        assert_eq!(judgement_debt_counts(&store, None), (1, 1));
    }

    #[test]
    fn a_project_scoped_item_counts_only_for_its_own_checkout() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "acme-owed", Some("acme"));
        serve_n(&mut store, "acme-owed", JUDGEMENT_DEBT_AFTER);
        assert_eq!(
            judgement_debt_counts(&store, Some("thor")),
            (1, 0),
            "store-wide sees it, a different checkout's project does not"
        );
        assert_eq!(judgement_debt_counts(&store, Some("acme")), (1, 1));
    }

    #[test]
    fn a_retracted_item_never_inflates_either_count() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "gone", None);
        serve_n(&mut store, "gone", JUDGEMENT_DEBT_AFTER);
        assert_eq!(judgement_debt_counts(&store, None), (1, 1), "fixture sanity: owed while live");
        model::store::retract(&mut store, "t", "t", "t", "gone", "no longer needed", None).unwrap();
        assert_eq!(judgement_debt_counts(&store, None), (0, 0), "a dead item is not a debt");
    }

    #[test]
    fn a_verdict_pays_down_the_store_wide_count() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "settled", None);
        serve_n(&mut store, "settled", JUDGEMENT_DEBT_AFTER);
        assert_eq!(judgement_debt_counts(&store, None).0, 1);
        // A verdict from the command line pays nothing (step 12, D9) ...
        crate::mark::record_useful(&mut store, "s", "s", "t", "2026-09-08T00:00:00Z", "settled", None).unwrap();
        assert_eq!(judgement_debt_counts(&store, None).0, 1);
        // ... one made through an attested THOR call does.
        let root = tempfile::tempdir().unwrap();
        crate::attest::fixture::attested_mark(&mut store, root.path(), crate::attest::fixture::SESSION, "settled", false, "toolu_S");
        assert_eq!(judgement_debt_counts(&store, None).0, 0);
    }

    // ------------------------------------------------- judgement_debt_named

    /// Exactly the items over the threshold that apply to this checkout (its
    /// own project, plus global), and nothing under the threshold - sorted by
    /// count descending so the busiest debt leads.
    #[test]
    fn named_list_contains_exactly_the_items_over_threshold_for_this_checkout_sorted_by_count_descending() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "rarely", None);
        serve_n(&mut store, "rarely", JUDGEMENT_DEBT_AFTER - 1);
        declare(&mut store, "quiet-debt", None);
        serve_n(&mut store, "quiet-debt", JUDGEMENT_DEBT_AFTER);
        declare(&mut store, "loud-debt", Some("thor"));
        serve_n(&mut store, "loud-debt", JUDGEMENT_DEBT_AFTER + 5);

        let named = judgement_debt_named(&store, Some("thor"));
        let ids: Vec<&str> = named.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["loud-debt", "quiet-debt"], "under-threshold item must be absent: {ids:?}");
        assert_eq!(named[0].count, JUDGEMENT_DEBT_AFTER + 5);
        assert_eq!(named[1].count, JUDGEMENT_DEBT_AFTER);
    }

    /// The same exclusion `a_project_scoped_item_counts_only_for_its_own_checkout`
    /// proves for the count - here proved for the named list: an item owed
    /// only to a DIFFERENT project must not be named for this checkout, even
    /// though it is still real store-wide debt.
    #[test]
    fn named_list_excludes_an_item_owed_only_to_another_project() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "acme-owed", Some("acme"));
        serve_n(&mut store, "acme-owed", JUDGEMENT_DEBT_AFTER);

        let for_thor = judgement_debt_named(&store, Some("thor"));
        assert!(for_thor.is_empty(), "a different checkout's project must not see it named: {for_thor:?}");

        let for_acme = judgement_debt_named(&store, Some("acme"));
        assert_eq!(for_acme.len(), 1);
        assert_eq!(for_acme[0].id, "acme-owed");
    }

    // ------------------------------------------------- pinned exclusion

    fn declare_pinned(store: &mut EventStore, id: &str, project: Option<&str>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("something worth knowing about {id}"),
            bindings: vec![Binding::Always],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    /// THE DEFECT THIS PREVENTS. An Always-bound item's own verdicts are
    /// already inert - `decay::DecayContext::is_stale` never reads them for
    /// a pinned item ("an Always-bound item is NEVER stale... it is what
    /// Always means") - so asking for one, and spending a whole evaluation
    /// judging one, is pure waste. Measured 2026-09-12: an evaluation was
    /// spent judging more than thirty of these for nothing, two of them
    /// pinned by the owner on purpose.
    #[test]
    fn an_always_bound_item_served_past_the_threshold_is_never_owed() {
        let mut store = EventStore::in_memory().unwrap();
        declare_pinned(&mut store, "pinned-owed", None);
        serve_n(&mut store, "pinned-owed", JUDGEMENT_DEBT_AFTER);
        assert_eq!(judgement_debt_counts(&store, None), (0, 0));
    }

    /// The control: change only the binding, keep everything else about the
    /// fixture identical, and the same shape of item becomes owed - proving
    /// the exclusion above is about the binding, not some other accident of
    /// the fixture.
    #[test]
    fn the_identical_item_without_always_is_owed() {
        let mut store = EventStore::in_memory().unwrap();
        declare(&mut store, "not-pinned-owed", None);
        serve_n(&mut store, "not-pinned-owed", JUDGEMENT_DEBT_AFTER);
        assert_eq!(judgement_debt_counts(&store, None), (1, 1));
    }

    #[test]
    fn the_named_list_never_contains_an_always_bound_item() {
        let mut store = EventStore::in_memory().unwrap();
        declare_pinned(&mut store, "pinned-named", None);
        serve_n(&mut store, "pinned-named", JUDGEMENT_DEBT_AFTER + 5);
        declare(&mut store, "trigger-named", None);
        serve_n(&mut store, "trigger-named", JUDGEMENT_DEBT_AFTER);

        let named = judgement_debt_named(&store, None);
        let ids: Vec<&str> = named.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["trigger-named"], "an Always-bound item must never be named: {ids:?}");
    }

    /// The evaluation debt's own "items currently owe a verdict" context
    /// count (`bin/serve.rs`'s `evaluation_debt` message) is `judgement_
    /// debt_counts`'s `in_project` half - an all-pinned backlog, however
    /// large, must still read as zero, the same exclusion `an_always_
    /// bound_item_served_past_the_threshold_is_never_owed` above already
    /// proves for a single item.
    #[test]
    fn a_large_all_pinned_backlog_still_reads_as_zero_owed() {
        let mut store = EventStore::in_memory().unwrap();
        for i in 0..15 {
            let id = format!("pinned-eval-{i}");
            declare_pinned(&mut store, &id, None);
            serve_n(&mut store, &id, JUDGEMENT_DEBT_AFTER);
        }
        let owed_in_project = judgement_debt_counts(&store, None).1;
        assert_eq!(owed_in_project, 0, "an all-pinned backlog must never feed the evaluation debt's own context count");
    }
}

/// Noise judgements recorded SINCE each item's most recent mark of
/// usefulness, rather than over its whole life.
///
/// WHY THE "EVER" FORM WAS WRONG. `ever_marked_useful` made a single useful
/// verdict permanent: no amount of later evidence could ever retire that
/// item again, and there is no operation anywhere in this system that undoes
/// one. Two independent reviews found the same consequence on 2026-08-08:
/// the judgement debt asks first about the items served most often, which
/// are exactly the ones already winning every place, so the only maintenance
/// loop in the system was quietly making the dominant items immortal - and
/// the cheap answer (plain `mark`, one call) was the one that did it, while
/// the honest answer needs two.
///
/// The rule now is simply that the LATEST verdict counts. A useful mark
/// still protects, and one stray noise still decides nothing, because
/// retiring still needs two. What it no longer does is outrank a reader who
/// changed their mind later, with better information.
pub fn noise_since_last_useful(store: &EventStore) -> HashMap<String, usize> {
    let Ok(events) = store.event_kinds() else { return HashMap::new() };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (kind, id) in events {
        match kind {
            EventKind::ItemMarkedUseful => {
                counts.insert(id, 0);
            }
            EventKind::ItemMarkedNoise => *counts.entry(id).or_default() += 1,
            _ => {}
        }
    }
    counts
}

/// The noise recorded about one item since its last useful mark and its last
/// change of text, check or bindings, split by PLACE (2026-11-20).
///
/// A noise mark names the place it is about when it can (`model::marked::
/// place_label`: the binding the note last fired through in the marking
/// session, or a place the marker named). Two marks at the SAME place silence
/// the note at that place only (`DecayContext::is_stale_at`). A mark with no
/// place - every one written before places existed - counts for everywhere, so
/// two of those silence the note everywhere, exactly as before. Marks at
/// `decay::NOISE_PLACES_BEFORE_GLOBAL` or more DIFFERENT places say the note is
/// wrong in general, and silence it everywhere too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoiseTally {
    /// Noise marks that name no place.
    pub placeless: usize,
    /// Noise marks per place label, only places with at least one left.
    pub places: std::collections::BTreeMap<String, usize>,
}

impl NoiseTally {
    /// A tally of `n` marks that name no place (what a store with no places in
    /// it always holds).
    pub fn placeless(n: usize) -> Self {
        NoiseTally { placeless: n, places: Default::default() }
    }

    pub fn add_noise(&mut self, place: Option<&str>) {
        match place {
            Some(p) => *self.places.entry(p.to_string()).or_default() += 1,
            None => self.placeless += 1,
        }
    }

    /// A useful mark: at a place it clears that place's marks only; with no
    /// place it clears them all, as a useful mark always did.
    pub fn clear_useful(&mut self, place: Option<&str>) {
        match place {
            Some(p) => {
                self.places.remove(p);
            }
            None => *self = NoiseTally::default(),
        }
    }

    /// Every mark this tally holds, whatever its place.
    pub fn total(&self) -> usize {
        self.placeless + self.places.values().sum::<usize>()
    }

    /// Marks at one place (never the placeless ones).
    pub fn at(&self, place: &str) -> usize {
        self.places.get(place).copied().unwrap_or(0)
    }
}

/// What decay needs from the verdicts, in ONE pass over the verdict events only:
/// `(ever_marked_useful, noise since the last useful mark, per place)`, read with
/// `EventStore::verdict_places` so the log's firings (98 percent of it on a
/// long-lived store) are never read, and once instead of twice.
/// `decay::DecayContext::load` runs on every hook call.
///
/// For a store whose verdicts all name no place the tallies hold exactly the
/// counts `noise_since_last_useful` returns. Fails open like the folds it
/// replaced: a broken log yields two empty collections.
pub fn mark_folds(store: &EventStore) -> (HashSet<String>, HashMap<String, NoiseTally>) {
    let Ok(events) = store.verdict_places() else {
        return (HashSet::new(), HashMap::new());
    };
    let mut ever_useful: HashSet<String> = HashSet::new();
    let mut tallies: HashMap<String, NoiseTally> = HashMap::new();
    for (_, kind, id, place) in events {
        match kind {
            EventKind::ItemMarkedUseful => {
                tallies.entry(id.clone()).or_default().clear_useful(place.as_deref());
                ever_useful.insert(id);
            }
            EventKind::ItemMarkedNoise => tallies.entry(id).or_default().add_noise(place.as_deref()),
            _ => {}
        }
    }
    (ever_useful, tallies)
}

/// The place a verdict event's body names, when it names one.
fn place_in_body(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body).ok()?.get("place")?.as_str().map(str::to_string)
}

/// `id`'s noise marks since its last mark of usefulness OR its last revision
/// that changed what the rule says: its text, its check or its bindings.
///
/// WHY. A verdict judges the version that was served when it was given.
/// `mechanische-agentbrief-verbiedt-subagenten` was called noise twice as a
/// plain note, then gained a refusing check and about eight rewrites, and
/// decay kept hiding it for the two old verdicts. A revision that changes none
/// of those three (a tag, a severity, the falsifier) judged the same rule, so
/// it clears nothing.
///
/// One entity's own events only, so the caller pays for it only for the few
/// ids that already sit at a threshold. A body that does not parse is
/// skipped and clears nothing.
pub fn tally_since_last_change(store: &EventStore, id: &str) -> NoiseTally {
    let Ok(events) = store.get_events_by_entity(id) else { return NoiseTally::default() };
    let mut tally = NoiseTally::default();
    let mut before: Option<model::item::Item> = None;
    for event in events {
        match event.kind {
            EventKind::ItemMarkedUseful => tally.clear_useful(place_in_body(&event.body).as_deref()),
            EventKind::ItemMarkedNoise => tally.add_noise(place_in_body(&event.body).as_deref()),
            EventKind::FactCreated | EventKind::FactRevised => {
                let Ok(item) = model::store::parse_body(&event.body) else { continue };
                let changed = before
                    .as_ref()
                    .is_some_and(|b| b.text != item.text || b.check != item.check || b.bindings != item.bindings);
                if changed {
                    tally = NoiseTally::default();
                }
                before = Some(item);
            }
            _ => {}
        }
    }
    tally
}

// ------------------------------------------------------------------------
// The evaluation debt (2026-09-12, trigger rewritten twice on 2026-09-16):
// `bin/serve.rs`'s Stop hook, once per session, asks the owner to run the
// WHOLE end-of-session evaluation (`ops::install::seed_eval_command`'s
// routine) rather than judging one more item, once this project has gone
// long enough without one. See `bin/serve.rs`'s own `evaluation_debt` for
// the Stop-hook wiring; everything below is the pure/reusable half, kept
// here for the same reason `JUDGEMENT_DEBT_AFTER` and `judgement_debt_counts`
// already are: `doctor` (`ops::health::judgement_debt_line`) needs the exact
// same numbers and the exact same sidecar, never a second copy that can
// silently drift from what the hook actually acts on.
//
// THE FIRST REWRITE (earlier the same day) replaced a single global "newest
// verdict" clock - reset by a verdict on ANY item that applied to a
// checkout, global items included, so it went days without ever firing on a
// copy of the owner's own store - with a per-project sidecar tracking how
// long a backlog of ten-or-more items had sat continuously at or over that
// ceiling, and whether an evaluation report had been seen since.
//
// THE SECOND REWRITE, THIS ONE, drops the ceiling entirely - decision by the
// owner, 2026-09-16. A count of items owed was never actually the thing he
// wanted to gate on: a project with a small, well-kept backlog could go
// without an evaluation forever, and a project that crossed ten items for a
// single busy hour got asked about regardless of how little time had
// actually been spent there. What he wants instead is simpler - the
// evaluation asked for once a day, per project a session actually works in,
// once that session has put in enough time there for the ask to be worth
// answering (half an hour was tried and rejected as too little; an hour
// stands). Two facts kept per project in the sidecar now drive the "once a
// day" half: `tracking_since` (when this project was first seen at a
// main-session Stop at all - set once, never cleared, so a quiet day no
// longer resets anything the way falling back under the old ceiling used
// to) and `last_evaluation_seen` (unchanged - see `evaluation_report_ids`
// below). A third fact, read fresh from the session rather than the
// sidecar, drives the "enough time" half: how long THIS session has worked
// in the project, from the earliest `item_served` event it recorded here to
// now (`EVAL_MIN_SESSION_MINUTES` below) - a session that only just arrived
// must not be told to stop and evaluate before it has done anything here
// worth evaluating. The item count is still shown in the Stop hook's own
// message, for context - never as a condition any more.
//
// A THIRD REWRITE, THE SAME DAY (`no evaluation is asked outside a
// project, where no report can be filed`): never for a checkout that
// resolves to NO project at all, regardless of how stale or well-worked it
// looks. Filing the one thing that silences this debt - a Report tagged
// `evaluation-report` - is a write `model::gate::declare` judges like any
// other, and ground 21 (`NO_SCOPE_PROBLEM`) refuses to declare a Report, or
// any other archive-kind item, with no project at all. A checkout with no
// project could never file the report that would silence this ask, so
// asking it at all would hold a turn once a day, forever, with no honest
// way out. `bin/serve.rs`'s `evaluation_debt` and its own call site both
// gate on this independently (see that function's own doc comment);
// `update_eval_debt_state` below is skipped at the same call site too, so a
// no-project checkout's sidecar entry (keyed `""`, see `project_key`)
// never grows a `tracking_since` clock nothing could ever act on. A `""`
// entry already sitting in a sidecar written before this existed - the
// owner's own live sidecar held exactly one, started 2026-09-16 21:56,
// from before this gate existed - is left exactly as it is: inert, never
// read for a no-project checkout any more, never deleted either.
//
// A FOURTH REWRITE, THE SAME DAY (owner's decision, 2026-09-16: he does not
// want to ever have to run an evaluation himself, so a debt that could still
// be waited out - once per session, or once every 24 rolling hours from
// whichever of `tracking_since`/`last_evaluation_seen` was later - was not
// enough). The rule is now "once a day, per project, and it does not let
// go": once this session has worked here for `EVAL_MIN_SESSION_MINUTES`,
// the obligation holds for as long as no evaluation report for this project
// has been FIRST SEEN on the current UTC CALENDAR DAY (`eval_done_today`,
// `crate::time::same_utc_day`) - a report seen yesterday no longer buys
// today's silence, the way a report seen 23 hours ago used to.
// `tracking_since` drops out of the predicate entirely: still written, on
// the very first Stop a project is ever seen at (`update_eval_debt_state`'s
// own `get_or_insert`, unchanged), and an old sidecar still reads it under
// either its current name or its pre-2026-09-16 `over_ceiling_since` alias
// - just never again compared against "now" to decide anything. The
// once-per-SESSION gate (`bin/serve.rs`'s old `eval_debt_asked_path`/
// `eval_debt_not_yet_asked_this_session`/`record_eval_debt_asked`, a
// session-keyed sidecar file distinct from this one, all three retired by
// this rewrite) is gone too: the debt now blocks the first Stop of EVERY
// turn for as long as it holds, with Claude Code's own `stop_hook_active`
// (`bin/serve.rs`'s `hook_once`, the `already_fired` branch at the very top
// of its `Stop` arm) the only thing standing between that and blocking a
// retry of the same turn too - this debt adds no second copy of that
// safety, it relies on the one already there, same as every other debt in
// that function. Every ask is now counted on THIS PROJECT's own sidecar
// entry instead of a session's (`asked_count`, `first_asked_since_report`
// below) - "once per session" stopped meaning anything once the debt could
// fire more than once in one, so what a reader needs instead is how many
// times, and since when, this project has gone unanswered; both reset to
// zero/`None` the moment `update_eval_debt_state` below next sees a new
// report, the same Stop that already stamps `last_evaluation_seen`.
//
// A FIFTH REWRITE (2026-09-17: "after three hours of work a new evaluation
// is due, covering what happened since the last one and the state of the
// work"). The UTC-calendar-day rule above still decides the FIRST ask of
// the day, but is no longer the only one: the owner found that a report
// filed first thing in the morning bought silence for the rest of a long
// working day, however far the project drifted after it. Two changes.
// First, "how long has this session worked here" stops being a single
// wall-clock measurement from one `item_served` timestamp
// (`session_first_served_in_project`, retired by this rewrite - it lived in
// `bin/serve.rs`) and becomes ACCRUED WORK: every hook event of a session
// (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `Stop` - a subagent's
// own included, see `record_hook_event`'s own doc comment) adds the gap
// since that exact (project, session) pair's own previous event, but only
// when the gap is under `EVAL_PAUSE_MINUTES` - an idle session accrues
// nothing while it waits. `SessionWorkState` carries this running total per
// session, inside the same per-project sidecar entry this section's other
// fields already live in, and resets to zero exactly when `tracking_since`
// never did: a new UTC day, or a new evaluation report seen for the project
// (`session_work_reset_needed`). Second, `eval_debt_owed` now asks a
// different question depending on whether today's report already exists:
// none yet -> the first threshold, `EVAL_FIRST_WORK_MINUTES`, unchanged in
// value from the retired `EVAL_MIN_SESSION_MINUTES`; one already seen today
// -> `EVAL_REPEAT_WORK_MINUTES`, measured from whenever that report reset
// the accrual, so a long day keeps asking every three hours instead of
// going quiet until the next UTC midnight.
//
// PART G (2026-10-09) SUPERSEDES THE ROLLING 16 HOURS AND THE 3-HOUR RE-ASK
// BELOW. The owner's end state was always ONE evaluation per WEEK per project
// as a rot check ("Doel was 1x per week"), and the preconditions are met (the
// write gate tries every rule, teeth rot is zero, fresh-agent blind tests
// pass). The rhythm now follows the plan (`serve::plan`): a small plan is
// strictly weekly; Max is weekly and daily while rot is found. The history
// below is kept because the reasons for the work clock (gap-filtered accrual,
// no UTC day, no tracking_since) still hold: only the window length and the
// repeat changed.
//
// A SEVENTH REWRITE (2026-09-17) drops the UTC CALENDAR DAY itself, the one
// piece every rewrite above kept: "today" becomes a rolling
// `EVAL_REPORT_COVERS_HOURS` (16) hours from `last_evaluation_seen`
// (`eval_report_covers`, replacing `eval_done_today`/`crate::time::
// same_utc_day`), and `session_work_reset_needed` drops its own UTC-day
// clause to match - the accrual now restarts only when there is no anchor
// yet or a newer report has been seen, never on a midnight crossing.
//
// THE DAY THIS WAS MEASURED (acme-shop eval 2, 2026-09-17). The report
// was filed about 01:30 local time (23:30 UTC); the Stop hook demanded a new
// evaluation at 02:09 local (00:09 UTC), 39 minutes later; `doctor` said
// "today's evaluation is not done" while naming that very report as the
// newest thing in the store. Local midnight for the owner is 02:00 UTC, so
// the UTC calendar day split one working night into two "days" 39 minutes
// apart - the exact shape every earlier rewrite's own UTC-day choice was
// building toward without ever being asked to answer.
//
// WHY A ROLLING WINDOW, AND WHY 16 HOURS. A night worker's day ends when
// they sleep, not at an arbitrary meridian their assistant's clock happens
// to cross - so "today" was never the right question; "recently enough"
// is. Sixteen hours covers a normal night session (report filed in the
// small hours) clean through to the next afternoon without a spurious
// repeat ask, while still making yesterday afternoon's report due again
// this morning rather than buying silence for a second working day. No
// grace period, no `tracking_since` revival: still exactly `EVAL_FIRST_
// WORK_MINUTES`/`EVAL_REPEAT_WORK_MINUTES` of accrued work either way,
// measured from whichever reset last applied - only what "still covers"
// means has changed.

/// How many minutes of ACCRUED WORK (see `SessionWorkState`/`accrue_
/// session_work` below - gap-filtered hook events of this session, so an
/// idle pause contributes nothing) this project must see, since the last
/// reset, before the evaluation debt is willing to speak AT ALL FOR THE
/// FIRST TIME TODAY. An hour, not the half hour first tried: the owner
/// rejected half an hour as too little, on 2026-09-16, because it hijacked
/// the very first question of a session before there was anything to
/// evaluate yet.
///
/// RENAMED FROM `EVAL_MIN_SESSION_MINUTES` (2026-09-17, the fifth rewrite -
/// see this section's own doc comment): the value is unchanged, only the
/// name and what it is measured against - a single wall-clock minutes-since
/// measurement gave way to gap-filtered accrued work - so the name now says
/// which of the two thresholds below this one is (the FIRST ask of the day;
/// `EVAL_REPEAT_WORK_MINUTES` is the other).
pub const EVAL_FIRST_WORK_MINUTES: i64 = 60;


/// A gap this long or longer between two consecutive hook events of the same
/// (project, session) pair is a pause, not work, and contributes nothing to
/// either threshold above - see `accrue_session_work`. Half an hour: long
/// enough that a normal think-then-type rhythm, or one slow tool call, never
/// reads as a pause, short enough that a lunch break or an overnight gap
/// reliably does.
pub const EVAL_PAUSE_MINUTES: i64 = 30;

/// How far the accrued-work sidecar is allowed to drift from what
/// `record_hook_event` last actually wrote to disk before it bothers
/// writing again - see that function's own doc comment for why a small,
/// sub-threshold gap can safely stay unwritten (the next write telescopes
/// it in exactly) and why a `Stop` event, or a reset that just happened,
/// is never subject to this throttle at all.
const EVAL_WORK_WRITE_THROTTLE_SECS: i64 = 60;

/// After the weekly check found rot on a Max plan, how many hours until the
/// next one: "daily while rot is found". A day, not a clock-day: it is the
/// project's own work that asks, one hour in.
pub const EVAL_ROT_RECHECK_HOURS: i64 = 24;

/// How many hours a filed evaluation covers under `cadence`: a week, or a day
/// while a Max project shows rot. A small plan has no daily mode, so `rot` is
/// ignored there.
pub fn covers_hours(cadence: EvalCadence, rot: bool) -> i64 {
    match (cadence, rot) {
        (EvalCadence::WeeklyUnlessRot, true) => EVAL_ROT_RECHECK_HOURS,
        _ => EVAL_WEEKLY_DAYS * 24,
    }
}

/// Holds (the last evaluation STILL COVERS this project) when
/// `last_evaluation_seen` is `Some`, AND `now_unix` is within `hours` hours
/// AFTER it - never before: a `seen` in the future (clock skew, a hand-edited
/// sidecar) must not silence anything early, so `now_unix - seen` has to land
/// in `0..hours` hours, not merely under it. `None` - no evaluation report has
/// ever been seen for this project - reads as "does not cover", never as
/// "covers forever". `doctor` (`ops::health`), which runs cold outside any
/// session, uses this too, so the two never disagree about the window.
pub fn eval_report_covers(last_evaluation_seen: Option<i64>, now_unix: i64, hours: i64) -> bool {
    let Some(seen) = last_evaluation_seen else { return false };
    (0..hours * 3600).contains(&(now_unix - seen))
}

/// THE WHOLE PURE PREDICATE (part G, 2026-10-09). The 16-hour rolling window
/// and the 3-hour repeat are gone: the rhythm is ONE evaluation per week per
/// project, tied to the plan (`cadence_for`).
///
/// Holds when the project accrued at least `EVAL_FIRST_WORK_MINUTES` of work
/// (every session together, parallel minutes counted once) AND its newest valid
/// evaluation is at least `covers_hours(cadence, rot)` old (or there is none).
/// `rot` (`eval_filing::project_rot`, read from the log) only matters on
/// `WeeklyUnlessRot`: there it shortens the wait to a day, and it ends by
/// itself the moment a counting evaluation finds none. On `Weekly` it is
/// ignored: a small plan is strictly weekly. No repeat ask, no risk counters:
/// the weekly floor (`weekly_floor_due`) applies beside this in both cadences.
pub fn eval_debt_owed(cadence: EvalCadence, accrued_minutes: i64, last_evaluation_seen: Option<i64>, now_unix: i64, rot: bool) -> bool {
    cadence != EvalCadence::Off
        && accrued_minutes >= EVAL_FIRST_WORK_MINUTES
        && !eval_report_covers(last_evaluation_seen, now_unix, covers_hours(cadence, rot))
}

// ------------------------------------------------ step 17: cadence and clock
//
// THE PER-PROJECT WORK CLOCK (B8). Until step 17 the evaluation was asked of
// ONE session once IT had worked an hour in the project, so two sessions of
// forty and twenty-five minutes, one after the other or side by side, left a
// project with more than an hour of work and no ask at all. The clock is now
// the PROJECT's (`ProjectEvalState::work`): every hook event of every session
// adds the gap since the project's own previous event, when that gap is a
// working one, so parallel sessions never count twice. The ask still lands on
// one session: a main session with at least `EVAL_OWN_WORK_MINUTES` of its own
// work in the project since its newest valid evaluation (F14: a short
// `claude -p` run or a scheduled task with nothing of its own is never held),
// never at its first Stop in the project (Q10), and never while another
// session runs the evaluation (D12, `evaluation_running_elsewhere`), for at
// most an hour per start.
//
// WHAT RESETS IT. Only a new VALID evaluation, read from the log at a Stop
// (`update_eval_debt_state`), resets the project clock and every session's
// own accrual in the project. No hook event resets anything from the
// sidecar's own `last_evaluation_seen` any more: that field is a copy any
// local process can write (N3), and a hand-set value used to reset a
// session's accrual on its next tool call (the step-16 leftover).
//
// WHAT A SIDECAR EDIT CAN STILL DO, AND WHAT BOUNDS IT (N3). Zeroing the
// minutes delays the ask; it never settles anything. Two readers bound it:
// the Stop takes this session's own minutes from its transcript tail when
// they are larger (`attest::session_minutes_from_transcript`), and the weekly
// floor (`weekly_floor_due`) reads the log only.

/// Which rule decides when a project owes its evaluation - see
/// `eval_debt_owed`. Resolved from the plan (`cadence_for`), never a JSON
/// switch an agent could flip (the Z10 class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalCadence {
    /// A small plan (Pro and anything below Max, or a plan nobody could read):
    /// strictly once every `EVAL_WEEKLY_DAYS` days, whatever is found. The
    /// evaluation draws on the same limits as the user's own work.
    Weekly,
    /// Max: once a week, and once a day while the project shows rot.
    WeeklyUnlessRot,
    /// The user switched the weekly ask off (first-session question 4). Nothing
    /// is asked, the weekly floor included; `/thor-eval` still works by hand.
    Off,
}

/// The rhythm this store runs: off when the user switched the weekly check off,
/// else the one its plan gives.
pub fn cadence_in(db: &std::path::Path) -> EvalCadence {
    match crate::plan::weekly_check_on(db) {
        true => cadence_for(crate::plan::current(db)),
        false => EvalCadence::Off,
    }
}

/// The rhythm for a plan (`serve::plan`).
pub fn cadence_for(plan: crate::plan::Plan) -> EvalCadence {
    match plan {
        crate::plan::Plan::Max => EvalCadence::WeeklyUnlessRot,
        crate::plan::Plan::Small => EvalCadence::Weekly,
    }
}

/// What doctor adds to the cadence line for a project that is on the daily
/// rhythm: the reason, in words. `None` when it is not.
pub fn rot_clause(store: &EventStore, cadence: EvalCadence, project: Option<&str>) -> Option<String> {
    if cadence != EvalCadence::WeeklyUnlessRot {
        return None;
    }
    let reason = crate::eval_filing::project_rot(store, project?)?;
    Some(format!("; project '{}' is on the daily rhythm now: {reason}", project?))
}

/// The one sentence doctor prints about the cadence.
pub fn cadence_clause(cadence: EvalCadence) -> &'static str {
    match cadence {
        EvalCadence::Weekly => "evaluation cadence: once a week per project, never daily (smaller plan)",
        EvalCadence::WeeklyUnlessRot => "evaluation cadence: once a week per project, daily while rot is found (Max plan)",
        EvalCadence::Off => "evaluation cadence: off (the weekly ask was switched off by the owner; /thor-eval still works by hand)",
    }
}

/// The one plain line an evaluation ask carries about which rhythm applies and
/// why. `rot` is whether the project shows rot right now.
pub fn mode_line(cadence: EvalCadence, rot: bool) -> String {
    mode_line_why(cadence, rot.then_some(""))
}

/// `mode_line` with the reason the project shows rot (`eval_filing::project_rot`):
/// a daily rhythm says why it is daily. An empty reason says nothing more.
pub fn mode_line_why(cadence: EvalCadence, rot_reason: Option<&str>) -> String {
    let rot = rot_reason.is_some();
    match (cadence, rot) {
        (EvalCadence::Weekly, _) => format!(
            "Rhythm: your plan is a smaller one, so this check runs once a week at most ({EVAL_WEEKLY_DAYS} days), never daily, to leave your limit for your own work."
        ),
        (EvalCadence::WeeklyUnlessRot, false) => format!(
            "Rhythm: your plan is Max, and the project looks clean, so this check runs once a week ({EVAL_WEEKLY_DAYS} days)."
        ),
        (EvalCadence::Off, _) => "Rhythm: the weekly check is switched off.".to_string(),
        (EvalCadence::WeeklyUnlessRot, true) => match rot_reason.filter(|r| !r.trim().is_empty()) {
            Some(reason) => format!(
                "Rhythm: your plan is Max and something is wrong in this project, so the check runs daily until a counting evaluation finds nothing; the reason now: {reason}. Then it goes back to once a week."
            ),
            None => "Rhythm: your plan is Max and something is wrong in this project, so the check runs daily until a counting evaluation finds nothing; then it goes back to once a week."
                .to_string(),
        },
    }
}

/// How old a valid evaluation may be before a project with nothing wrong owes
/// the next one, in days.
pub const EVAL_WEEKLY_DAYS: i64 = 7;

/// Minutes of its OWN work a session must have in a project, since that
/// project's newest valid evaluation, before its Stop may be held for the
/// project's evaluation (F14, Q27).
pub const EVAL_OWN_WORK_MINUTES: i64 = 10;

/// THE WEEKLY FLOOR (D13): a project with activity in the log in the last
/// this-many days and no valid evaluation in as many days is due, whatever
/// the sidecar says.
pub const EVAL_FLOOR_DAYS: i64 = 7;


/// The time an event carries in its own body, when it carries one: a served
/// item's `served_at`, a verdict's `marked_at`, an evaluation start's
/// `started_unix`. Every other event (a write, an attester record) carries
/// none: a reader dates it by the newest dated event at or before it - a
/// lower bound, so "recent" is never read too generously.
pub fn event_time(event: &thor_core::event_store::Event) -> Option<i64> {
    match event.kind {
        EventKind::ItemServed | EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise => {
            let body: serde_json::Value = serde_json::from_str(&event.body).ok()?;
            let at = body.get("served_at").or_else(|| body.get("marked_at"))?.as_str()?;
            crate::time::unix_from_iso8601(at)
        }
        EventKind::FactCreated if event.entity_id.starts_with(model::store::EVALUATION_START_PREFIX) => {
            model::store::frozen_of(&event.body).map(|f| f.started_unix)
        }
        _ => None,
    }
}

/// The kinds of event that change an item or give a verdict: a WRITE.
fn is_write_kind(kind: EventKind) -> bool {
    model::store::ATTESTED_WRITE_KINDS.contains(&kind) || kind == EventKind::FactReprojected
}

/// The ids of every live item scoped to exactly `project` (the item's own
/// `project` field).
pub fn items_of_project(store: &EventStore, project: &str) -> HashSet<String> {
    crate::live::live_items(store)
        .into_iter()
        .filter(|li| li.item.project.as_deref() == Some(project))
        .map(|li| li.id)
        .collect()
}

/// What the log shows of `project` since `since_unix`: whether any served
/// item or write scoped to it came from a Claude Code session (UUID-shaped),
/// and which sessions. A write carries no time and is dated by the newest
/// dated event before it. Reads the log newest first and stops at the first
/// dated event older than `since_unix`; with `first_only` it stops at the
/// first hit.
pub fn project_activity(store: &EventStore, project: &str, since_unix: i64, first_only: bool) -> (bool, std::collections::BTreeSet<String>) {
    let mut sessions = std::collections::BTreeSet::new();
    let ids = items_of_project(store, project);
    let mut pending: Vec<String> = Vec::new();
    let mut any = false;
    let _ = store.visit_newest_first(|event| {
        let ours = ids.contains(&event.entity_id)
            && crate::attest::is_uuid_shaped(&event.session_id)
            && (event.kind == EventKind::ItemServed
                || (is_write_kind(event.kind) && !model::store::RESERVED_ACTORS.contains(&event.actor.as_str())));
        match event_time(event) {
            Some(at) if at < since_unix => return false,
            Some(_) => {
                if ours {
                    sessions.insert(event.session_id.clone());
                }
                any |= ours || !pending.is_empty();
                sessions.extend(pending.drain(..));
            }
            None if ours => pending.push(event.session_id.clone()),
            None => {}
        }
        !(first_only && any)
    });
    (any, sessions)
}

/// THE WEEKLY FLOOR (D13, N3), from the log only: `project` showed activity
/// in the last `EVAL_FLOOR_DAYS` days (a served item or a write scoped to
/// it, from a Claude Code session) and has had no valid evaluation in as
/// many days. Zeroing the work-clock sidecar can delay the ask by at most
/// this much. Applies in both cadences.
pub fn weekly_floor_due(store: &EventStore, project: &str, now_unix: i64) -> bool {
    // The floor counts from the project's first activity in this memory: a project younger than
    // the floor has not been without an evaluation for a week.
    if project_is_young(store, project, now_unix) {
        return false;
    }
    let since = now_unix - EVAL_FLOOR_DAYS * 86400;
    let valid = crate::eval_filing::newest_valid_evaluation(store, Some(project));
    let filed = valid.as_ref().and_then(|v| v.filed_at.as_deref()).and_then(crate::eval_filing::unix_of_timestamp);
    if filed.is_some_and(|at| at >= since) {
        return false;
    }
    project_activity(store, project, since, true).0
}

/// When `project` began in this memory: the time near the log position of its opened record
/// (written by the installer when the project got its memory). `None` for a project with no such
/// record (an older memory): it is then taken as old, never as young.
pub fn project_first_seen(store: &EventStore, project: &str) -> Option<i64> {
    let first = store.get_events_by_entity(&model::store::project_opened_id(project)).ok()?.into_iter().next()?;
    model::store::time_near_seq(store, first.seq).or_else(|| model::store::time_after_seq(store, first.seq))
}

/// Whether `project` began in this memory less than `EVAL_FLOOR_DAYS` ago.
pub fn project_is_young(store: &EventStore, project: &str, now_unix: i64) -> bool {
    project_first_seen(store, project).is_some_and(|at| now_unix - at < EVAL_FLOOR_DAYS * 86400)
}

/// Whether an evaluation of `project` would have something to judge, from the lists it freezes
/// (never from the owner's own messages): an item owed a verdict, a pinned note to re-read, a
/// dispute to verify, a rule of the project the trial has not decided, a rule the false-block
/// sweep flags, or a place that is too crowded. `session` is the session that would be asked.
pub fn something_to_judge(store: &EventStore, project: &str, session: &str, now_unix: i64) -> bool {
    let Some(frozen) = model::store::frozen_now(store, session, project, "check", now_unix) else { return true };
    if !frozen.judgement.is_empty() || !frozen.reread.is_empty() || !frozen.outranked.is_empty() {
        return true;
    }
    if !model::store::unverified_disputes(store, project, frozen.prev_report_seq, &[]).is_empty() {
        return true;
    }
    if crate::live::live_items(store)
        .into_iter()
        .any(|li| li.item.project.as_deref() == Some(project) && li.item.kind.can_fire() && model::store::settlement(store, &li.id, None).is_owed())
    {
        return true;
    }
    store.path().is_some_and(|db| {
        let ids = items_of_project(store, project);
        crate::sweep::flagged_rule_ids(&db, store).iter().any(|id| ids.contains(id))
    })
}

/// THE FIRST ASK OF A NEW MEMORY WAITS: a project younger than `EVAL_FLOOR_DAYS` that never had a
/// valid evaluation is not asked until there is something to judge (`something_to_judge`), or
/// until it is that old. A memory minutes old has nothing on any list, and holding the turn for
/// an evaluation of nothing was the first thing a new user met.
pub fn first_ask_waits(store: &EventStore, project: &str, session: &str, now_unix: i64) -> bool {
    project_is_young(store, project, now_unix)
        && crate::eval_filing::newest_valid_evaluation(store, Some(project)).is_none()
        && !something_to_judge(store, project, session, now_unix)
}

/// THE RUNNING EVALUATION ELSEWHERE (D12, step 24), from the log only:
/// another session holds an open evaluation of `project` - not void, not
/// superseded, its report not filed - and that session showed activity on
/// the log within `model::store::EVALUATION_IDLE_MINUTES`. Activity is any
/// event of that session (`session_idle_minutes`), never the start's age:
/// measured 2026-10-01, a 60-minute cap on the start's age let a second
/// session start the same project's evaluation beside one that was still
/// being worked, and the two voided each other. No file's modification time
/// is read. The newest such start, with how many minutes its session has
/// been quiet.
pub fn evaluation_running_elsewhere(
    store: &EventStore,
    project: &str,
    session: &str,
    now_unix: i64,
) -> Option<(model::store::EvaluationStart, i64)> {
    model::store::open_evaluation_starts_of_project(store, project, now_unix)
        .into_iter()
        .filter(|s| s.frozen.session != session)
        .filter_map(|s| {
            let idle = session_idle_minutes(store, &s.frozen.session, now_unix, model::store::EVALUATION_IDLE_MINUTES)?;
            Some((s, idle))
        })
        .max_by_key(|(s, _)| s.seq)
}

/// How many whole minutes ago `session` last showed activity on the log -
/// any event of that session, dated as `event_time` says (an undated event is
/// dated by the newest dated event before it, a lower bound) - when that was
/// within `within_minutes` of `now_unix`; `None` when the session showed none
/// in that window. Reads the log newest first and stops at the window's edge.
pub fn session_idle_minutes(store: &EventStore, session: &str, now_unix: i64, within_minutes: i64) -> Option<i64> {
    let since = now_unix - within_minutes * 60;
    let mut found = false;
    let mut at: Option<i64> = None;
    let _ = store.visit_newest_first(|event| {
        let its = event.session_id == session;
        match event_time(event) {
            Some(when) => {
                if when < since {
                    return false;
                }
                if its || found {
                    at = Some(when);
                    return false;
                }
                true
            }
            None => {
                found |= its;
                true
            }
        }
    });
    at.map(|when| minutes_ago(now_unix, when))
}

/// The work clock of one project as a Stop (or a skill call opening the
/// routine) reads it, once the decision is to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalClock {
    /// The project's clock (`ProjectEvalState::work`), its minutes never
    /// below this session's own.
    pub work: SessionWorkState,
    /// This session's own minutes in the project since its newest valid
    /// evaluation: the larger of the sidecar's and its transcript's.
    pub own_minutes: i64,
    /// Due by the weekly floor alone, not by the clock.
    pub by_floor: bool,
}

/// Whether `project` owes its evaluation now, by `work` (the project's clock:
/// its minutes and risk counters) under `cadence`, or by the weekly floor.
/// `None`: not due; `Some(by_floor)`: due, and whether only the floor made it
/// so. `state` is the project's sidecar entry as `update_eval_debt_state`
/// left it (its `last_evaluation_seen` comes from the log).
pub fn project_due(
    store: &EventStore,
    state: &ProjectEvalState,
    project: &str,
    work: &SessionWorkState,
    now_unix: i64,
    cadence: EvalCadence,
) -> Option<bool> {
    if cadence == EvalCadence::Off {
        return None;
    }
    // WHETHER THE PROJECT SHOWS ROT costs a walk of the whole log (2 seconds on 340,000 events,
    // measured 2026-11-29 at every Stop). It is read only when it can change the answer: with
    // rot the project is due and without it is not. In the first day after an evaluation nothing
    // is due whatever it says, and after a week the project is due whatever it says. When it is
    // read, the answer is used again for half an hour (`ask_cache::rot_kept`).
    let minutes = work.accrued_secs / 60;
    let seen = state.last_evaluation_seen;
    let rot_decides = cadence == EvalCadence::WeeklyUnlessRot
        && eval_debt_owed(cadence, minutes, seen, now_unix, true)
        && !eval_debt_owed(cadence, minutes, seen, now_unix, false);
    let rot = rot_decides
        && crate::ask_cache::rot_kept(store, project, now_unix, || crate::eval_filing::project_rot(store, project).is_some());
    let by_clock = eval_debt_owed(cadence, minutes, seen, now_unix, rot);
    if by_clock {
        return Some(false);
    }
    weekly_floor_due(store, project, now_unix).then_some(true)
}

/// What a main session's Stop decides about one project (step 17).
#[derive(Debug, Clone, PartialEq, Eq)]
// One value per Stop, matched by the Stop hook and the copy evaluation; boxing the Elsewhere record would change every match on it.
#[allow(clippy::large_enum_variant)]
pub enum StopDecision {
    /// Hold the turn with the evaluation ask.
    Ask(EvalClock),
    /// Due, but another session runs its evaluation (D12): one line, no hold.
    /// With how many minutes that session has been quiet on the log.
    Elsewhere(model::store::EvaluationStart, i64),
    /// Not this session's ask, and why.
    Quiet(&'static str),
}

/// WHO IS ASKED (step 17), for one project `session` worked in: the project
/// is due (`project_due`); the session has at least `EVAL_OWN_WORK_MINUTES`
/// of its own work there since the project's newest valid evaluation - the
/// larger of the sidecar's number and its transcript's (`timeline`, the
/// tamper check); with `first_stop_is_free`, this is not its first Stop in
/// the project (Q10: neither the sidecar's Stop count nor the transcript
/// shows an earlier turn there); and no other session runs the evaluation
/// right now (D12). `stop_here` says the Stop just counted was in this
/// project. `state` is as `update_eval_debt_state` left it.
#[allow(clippy::too_many_arguments)]
pub fn stop_decision(
    store: &EventStore,
    state: &ProjectEvalState,
    project: &str,
    session: &str,
    timeline: &[crate::attest::TimedLine],
    stop_here: bool,
    first_stop_is_free: bool,
    now_unix: i64,
    cadence: EvalCadence,
) -> StopDecision {
    let own_minutes = own_minutes_in(state, project, session, timeline);
    let mut work = state.work.clone();
    work.accrued_secs = work.accrued_secs.max(own_minutes * 60);
    // THIS SESSION'S OWN OPEN EVALUATION FIRST (step 24): it was started for
    // this session, so it is owed here until its report is filed - whatever
    // the clock, the gates, or another session's start say. Measured
    // 2026-10-01: a session with an open evaluation was told "running in
    // another session" about a second evaluation that should never have
    // started, and was never asked for its own again.
    if model::store::open_evaluation_start_at(store, session, project, now_unix).is_some() {
        return StopDecision::Ask(EvalClock { work, own_minutes, by_floor: false });
    }
    if own_minutes < EVAL_OWN_WORK_MINUTES {
        return StopDecision::Quiet(SHORT_SESSION);
    }
    if cadence != EvalCadence::Off && first_ask_waits(store, project, session, now_unix) {
        return StopDecision::Quiet(NEW_MEMORY);
    }
    let Some(by_floor) = project_due(store, state, project, &work, now_unix, cadence) else {
        return StopDecision::Quiet("the project is not due");
    };
    if first_stop_is_free && first_stop_here(state, project, session, timeline, stop_here) {
        return StopDecision::Quiet(FIRST_STOP);
    }
    if let Some((start, idle)) = evaluation_running_elsewhere(store, project, session, now_unix) {
        return StopDecision::Elsewhere(start, idle);
    }
    StopDecision::Ask(EvalClock { work, own_minutes, by_floor })
}

const SHORT_SESSION: &str = "this session has less than ten minutes of its own work here";
const FIRST_STOP: &str = "this is the session's first Stop here";
const NEW_MEMORY: &str = "the project is new and there is nothing to judge yet";

/// This session's own minutes of work in `project` since the project's newest
/// valid evaluation: the larger of the sidecar's number and its transcript's
/// (`timeline`, the tamper check). `state` is the project's sidecar entry.
pub fn own_minutes_in(state: &ProjectEvalState, project: &str, session: &str, timeline: &[crate::attest::TimedLine]) -> i64 {
    let own_secs = state.sessions.get(session).map_or(0, |s| s.accrued_secs);
    (own_secs / 60).max(crate::attest::minutes_in(timeline, project, state.last_evaluation_seen))
}

/// Whether the Stop just counted is this session's first in `project` (Q10):
/// neither the sidecar's Stop count nor the transcript shows an earlier turn
/// there. `stop_here` says the Stop just counted was in this project.
pub fn first_stop_here(
    state: &ProjectEvalState,
    project: &str,
    session: &str,
    timeline: &[crate::attest::TimedLine],
    stop_here: bool,
) -> bool {
    let stops = state.sessions.get(session).map_or(0, |s| s.stops);
    stops.saturating_sub(u32::from(stop_here)) == 0 && !crate::attest::earlier_turn_in(timeline, project)
}

/// The moment a Stop of `session` counts its work from at the earliest: the oldest evaluation
/// among the folder's own project and every project the sidecar holds this session's work in.
/// `None` when one of them never had an evaluation that counts, or the sidecar knows none of
/// them (a new session, a sidecar that was reset): then everything is read.
pub fn timeline_floor(all: &EvalDebtState, session: &str, folder_project: Option<&str>) -> Option<i64> {
    let folder = folder_project.map(|p| all.get(p).and_then(|state| state.last_evaluation_seen));
    let worked = all
        .iter()
        .filter(|(key, state)| !key.is_empty() && state.sessions.contains_key(session))
        .map(|(_, state)| state.last_evaluation_seen);
    // `None` sorts first, so one project without an evaluation makes the floor `None`.
    folder.into_iter().chain(worked).min().flatten()
}

/// THE ASK FOLLOWS THE WORK (D11): every project the Stop considers for
/// `session`, in order - the folder's own project first, then every other
/// project the sidecar holds this session's work in (newest first), then
/// every project its transcript attributes a line to. A `cd` into another
/// project, or into a folder of no project, no longer moves or silences it.
pub fn projects_of_session(all: &EvalDebtState, session: &str, folder_project: Option<&str>, from_transcript: &[String]) -> Vec<String> {
    let mut out: Vec<String> = folder_project.map(str::to_string).into_iter().collect();
    let mut worked: Vec<(&String, i64)> = all
        .iter()
        .filter(|(key, _)| !key.is_empty())
        .filter_map(|(key, state)| state.sessions.get(session).map(|s| (key, s.last_event_unix.unwrap_or(i64::MIN))))
        .collect();
    worked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    for project in worked.into_iter().map(|(key, _)| key.clone()).chain(from_transcript.iter().cloned()) {
        if !out.contains(&project) {
            out.push(project);
        }
    }
    out
}

/// Whole days between `then_unix` and `now_unix`, floored, never negative -
/// the one "N day(s) ago" rule both `doctor`'s judgement-debt line and the
/// Stop hook's own evaluation-debt message use for the same instant, so
/// neither ever rounds it differently from the other.
pub fn days_ago(now_unix: i64, then_unix: i64) -> i64 {
    (now_unix - then_unix).max(0) / 86400
}

/// `days_ago` in plain words: "today", "yesterday" or "N days ago" - never
/// "0 day(s) ago".
pub fn days_ago_words(now_unix: i64, then_unix: i64) -> String {
    match days_ago(now_unix, then_unix) {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n => format!("{n} days ago"),
    }
}

#[cfg(test)]
mod days_ago_words_tests {
    use super::days_ago_words;

    #[test]
    fn says_today_yesterday_and_days_never_zero_days() {
        let now = 10 * 86400;
        assert_eq!(days_ago_words(now, now), "today");
        assert_eq!(days_ago_words(now, now - 3600), "today");
        assert_eq!(days_ago_words(now, now - 86400), "yesterday");
        assert_eq!(days_ago_words(now, now - 3 * 86400), "3 days ago");
        assert_eq!(days_ago_words(now, now + 500), "today", "a clock slip never reads as a negative age");
    }
}

/// Whole minutes between `then_unix` and `now_unix`, floored, never
/// negative - `days_ago`'s own rule in a different unit. Used to be the
/// evaluation debt's own "how long has this session worked here" clock;
/// retired from that role 2026-09-17 (fifth rewrite, this section's own doc
/// comment) in favour of `SessionWorkState::accrued_secs`, which measures
/// gap-filtered accrued work rather than plain wall-clock elapsed time.
/// Kept as a general-purpose sibling of `days_ago` above.
pub fn minutes_ago(now_unix: i64, then_unix: i64) -> i64 {
    (now_unix - then_unix).max(0) / 60
}

/// The sidecar's own map key for a project - `""` stands for "no project" (a
/// checkout that resolves to no project at all, `None`). Never a real
/// project's own key: `project::resolve_project` never returns `Some("")` -
/// a blank marker line falls through to the git root instead (see that
/// function's own doc comment) - so this can never collide with a real one.
fn project_key(project: Option<&str>) -> &str {
    project.unwrap_or("")
}

// --------------------------------------------------- the repeat's own risk
//
// THE SIXTH REWRITE (2026-09-17, owner's decision): a REPEAT ask (a report
// already exists for today) must no longer fire on accrued time alone.
// Measured on two of the owner's own real sessions: an unconditional repeat
// landed on a calm moment - no code touched since the last test or build
// run, nothing summarized - six times out of ten. The FIRST evaluation of
// the day (no report yet today) is UNCHANGED: it keeps no risk condition at
// all, only the accrued-time floor (`eval_debt_owed` below).
//
// Two risks, either one enough: `SessionWorkState::edits_since_test`
// reaching `EVAL_REPEAT_MIN_UNTESTED_EDITS`, or `SessionWorkState::
// compacted_since_anchor` being true. Both live alongside `accrued_secs` in
// the exact same per-(project, session) struct, and reset at the exact same
// moments (a new UTC day, or a new evaluation report seen for the project -
// `session_work_reset_needed`), since they answer the identical question
// "since the last reset" that `accrued_secs` already does.

/// How many Edit/Write/NotebookEdit calls on a non-doc file, since the last
/// test or build command, are enough to count as a risk on their own - see
/// `HookEventKind::UntestedEdit`/`SessionWorkState::edits_since_test`. Three,
/// not one: a single edit is routine and would make the repeat fire on
/// almost any three-hour stretch of real work, which is exactly the
/// unconditional-repeat defect this rewrite exists to close; three in a row
/// with no test or build run in between is a real pattern, not noise.
pub const EVAL_REPEAT_MIN_UNTESTED_EDITS: u32 = 3;

/// Commands that reset `SessionWorkState::edits_since_test` back to zero when
/// they appear in a Bash/PowerShell call's own command text - matched as a
/// plain substring (`str::contains`), deliberately: a real invocation carries
/// flags, a working directory change, output redirection and the rest around
/// the bare runner name, and a substring match catches all of that without
/// ever having to parse a shell command line. Read generically off whichever
/// tool call carries a `command` field at all (`absent_guard::
/// proposed_command`'s own stance, "nothing here hard-codes that name") - a
/// `Bash` tool and a `PowerShell` tool alike, on whichever platform the
/// session happens to run on.
///
/// A NAMED CONSTANT LIST, not a config file or a per-project setting: THOR
/// itself works across many of the owner's own projects, of several
/// different languages and build tools, so this stays generic rather than
/// tuned to any one of them - unrelated to, and deliberately not shared
/// with, `eval-command.example.md`'s own narrower `allowed-tools` list (the
/// commands THAT file pre-approves for running THIS evaluation routine
/// itself, a Rust workspace's own subset of this list).
pub const EVAL_TEST_RUNNER_COMMANDS: &[&str] =
    &["cargo test", "cargo build", "npm test", "npm run test", "npm run verify", "node --test", "pytest", "python -m pytest", "python -m unittest", "python3 -m unittest", "py -m unittest", "py -3 -m unittest", "-m unittest", "pio run", "pio test", "make test", "go test", "dotnet test"];

/// File extensions an Edit/Write/NotebookEdit call never counts toward
/// `edits_since_test` for, even with no test or build run since - prose and
/// documentation carry no behaviour a test could ever catch failing, so
/// editing one is not the risk this counter exists to flag.
const EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS: &[&str] = &[".md", ".txt", ".rst"];

/// What one hook event means for the two risk counters above - decided once,
/// at the call site in `bin/serve.rs` where the raw JSON payload is still in
/// scope (`classify_hook_event` below), so `accrue_session_work` itself never
/// needs to know Claude Code's own payload shape, only this closed
/// vocabulary. `Copy`: cheap enough, and passed by value everywhere it is
/// used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEventKind {
    /// An Edit, Write or NotebookEdit call on a file whose extension is not
    /// in `EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS`.
    UntestedEdit,
    /// A Bash/PowerShell-style call whose own command text contains one of
    /// `EVAL_TEST_RUNNER_COMMANDS`.
    TestRun,
    /// A `SessionStart` whose own `source` field reads `"compact"`.
    CompactStart,
    /// Everything else - contributes to the accrued-work clock only, neither
    /// risk counter moves.
    Other,
}

/// The pure classification `bin/serve.rs` calls once per hook event, straight
/// off the raw payload fields it already has in scope, before ever touching
/// `accrue_session_work`/`record_hook_event` below - see `HookEventKind`'s
/// own doc comment for why this stays a plain function of a few borrowed
/// strings rather than the whole `serde_json::Value` payload: a pure function
/// of plain fields is unit-testable with no fixture JSON at all.
///
/// ORDER OF CHECKS: a compaction is decided first and returns immediately -
/// `event_name`/`source` are meaningless for a PreToolUse-shaped payload, so
/// there is no ambiguity to break here. A command matching a test/build
/// runner wins over the untested-edit check below it on purpose, though in
/// practice the two can never both be true of the same real Claude Code
/// payload anyway (a Bash/PowerShell call carries a `command` and no
/// `file_path`; an Edit/Write/NotebookEdit call carries a `file_path` and no
/// `command` - the identical non-overlap `bin/serve.rs`'s own command-guard
/// doc comment already notes for the same two shapes).
pub fn classify_hook_event(event_name: &str, tool_name: &str, file_path: Option<&str>, command: Option<&str>, source: Option<&str>) -> HookEventKind {
    if event_name == "SessionStart" && source == Some("compact") {
        return HookEventKind::CompactStart;
    }
    if let Some(command) = command {
        if EVAL_TEST_RUNNER_COMMANDS.iter().any(|runner| command.contains(runner)) {
            return HookEventKind::TestRun;
        }
    }
    if matches!(tool_name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
        if let Some(file_path) = file_path {
            if !EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS.iter().any(|ext| file_path.ends_with(ext)) {
                return HookEventKind::UntestedEdit;
            }
        }
    }
    HookEventKind::Other
}

#[cfg(test)]
mod classify_hook_event_tests {
    use super::*;

    #[test]
    fn an_edit_on_a_source_file_is_an_untested_edit() {
        assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("src/main.rs"), None, None), HookEventKind::UntestedEdit);
    }

    #[test]
    fn a_write_on_a_source_file_is_an_untested_edit() {
        assert_eq!(classify_hook_event("PreToolUse", "Write", Some("src/new.rs"), None, None), HookEventKind::UntestedEdit);
    }

    #[test]
    fn a_notebook_edit_on_a_notebook_is_an_untested_edit() {
        assert_eq!(classify_hook_event("PreToolUse", "NotebookEdit", Some("analysis.ipynb"), None, None), HookEventKind::UntestedEdit);
    }

    /// Case named in the build brief: a .md edit does not count.
    #[test]
    fn an_edit_on_a_markdown_file_does_not_count() {
        assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("README.md"), None, None), HookEventKind::Other);
    }

    #[test]
    fn an_edit_on_a_txt_or_rst_file_does_not_count_either() {
        assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("notes.txt"), None, None), HookEventKind::Other);
        assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("docs/index.rst"), None, None), HookEventKind::Other);
    }

    #[test]
    fn an_edit_with_no_file_path_at_all_does_not_count() {
        assert_eq!(classify_hook_event("PreToolUse", "Edit", None, None, None), HookEventKind::Other);
    }

    #[test]
    fn a_read_or_bash_call_on_a_source_file_path_is_not_an_edit_at_all() {
        // Only Edit/Write/NotebookEdit ever carry the risk - a tool that
        // merely NAMES a source file (Read, or a Bash call whose command
        // happens to mention one) must never count as touching it.
        assert_eq!(classify_hook_event("PreToolUse", "Read", Some("src/main.rs"), None, None), HookEventKind::Other);
    }

    #[test]
    fn a_bash_command_containing_a_runner_substring_is_a_test_run() {
        assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some("cargo test --workspace"), None), HookEventKind::TestRun);
    }

    #[test]
    fn a_powershell_command_containing_a_runner_substring_is_a_test_run() {
        assert_eq!(classify_hook_event("PreToolUse", "PowerShell", None, Some("cd thor2; cargo build --release"), None), HookEventKind::TestRun);
    }

    #[test]
    fn every_named_runner_substring_is_recognised() {
        for runner in EVAL_TEST_RUNNER_COMMANDS {
            let command = format!("cd project && {runner} --flag");
            assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some(&command), None), HookEventKind::TestRun, "{runner}");
        }
    }

    #[test]
    fn a_command_matching_no_runner_is_not_a_test_run() {
        assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some("git status"), None), HookEventKind::Other);
    }

    #[test]
    fn a_session_start_with_compact_source_is_a_compact_start() {
        assert_eq!(classify_hook_event("SessionStart", "", None, None, Some("compact")), HookEventKind::CompactStart);
    }

    #[test]
    fn a_session_start_with_a_different_source_is_not_a_compact_start() {
        assert_eq!(classify_hook_event("SessionStart", "", None, None, Some("startup")), HookEventKind::Other);
    }

    #[test]
    fn a_session_start_with_no_source_at_all_is_not_a_compact_start() {
        assert_eq!(classify_hook_event("SessionStart", "", None, None, None), HookEventKind::Other);
    }

    #[test]
    fn a_compact_source_on_a_different_event_name_is_never_a_compact_start() {
        // "compact" only means anything as a SessionStart's own source -
        // guards against a coincidental match on some other event's payload.
        assert_eq!(classify_hook_event("PreToolUse", "", None, None, Some("compact")), HookEventKind::Other);
    }
}

/// One session's own running account of ACCRUED WORK inside one project -
/// see this section's own doc comment, fifth rewrite, for the whole story.
/// Lives inside that project's `ProjectEvalState`, keyed by session id
/// (`ProjectEvalState::sessions`), since the obligation this backs is
/// always asked of ONE session at a time, never the project as a whole.
///
/// `#[serde(default)]` on every field, the same stance `ProjectEvalState`
/// itself already takes: a sidecar written before this field existed at all
/// must still parse, reading a session it has never heard of as the
/// all-default "no work accrued yet" state rather than a parse failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionWorkState {
    /// When this accrual period started - `None` before this (project,
    /// session) pair has ever seen a hook event. Reset to `Some(now)`
    /// alongside `accrued_secs` by `session_work_reset_needed`/`accrue_
    /// session_work` below; otherwise left exactly as it was, the same
    /// "set once, moves only on a reset" shape `tracking_since` above uses.
    #[serde(default)]
    pub anchor_unix: Option<i64>,
    /// Seconds of work accrued since `anchor_unix` - the sum of every gap
    /// between two consecutive hook events of this exact (project, session)
    /// pair that was itself under `EVAL_PAUSE_MINUTES`. Never decreases
    /// except by a full reset back to zero.
    #[serde(default)]
    pub accrued_secs: i64,
    /// The instant of the most recent hook event this (project, session)
    /// pair was seen at - the basis `accrue_session_work` measures its next
    /// gap from. Distinct from `anchor_unix`: this one moves on EVERY event,
    /// reset or not, while `anchor_unix` only ever moves on a reset.
    #[serde(default)]
    pub last_event_unix: Option<i64>,
    /// How many Edit/Write/NotebookEdit calls on a non-doc file have fired
    /// since `anchor_unix`, minus whichever of those a test or build command
    /// has since cancelled out - see `HookEventKind::UntestedEdit`/`TestRun`
    /// and this section's own "the repeat's own risk" doc comment. Reset to
    /// zero by the same full reset that zeroes `accrued_secs` (a new UTC day,
    /// or a new evaluation report), AND independently by a test/build
    /// command that changes nothing else about this state.
    #[serde(default)]
    pub edits_since_test: u32,
    /// Whether a `SessionStart` with `"source": "compact"` has arrived for
    /// this session since `anchor_unix` - see `HookEventKind::CompactStart`.
    /// Sticky once true (a compaction earlier in this same anchor period is
    /// still a real risk now), reset only by the same full reset that zeroes
    /// `accrued_secs`.
    #[serde(default)]
    pub compacted_since_anchor: bool,
    /// How many main-session Stops of this session were seen in this project
    /// (step 17, Q10: a session's first Stop in a project is never held).
    /// Survives every reset: it counts Stops, not work. Always 0 in the
    /// project clock (`ProjectEvalState::work`). A sidecar copy any local
    /// process can write, so the Stop also asks the session's transcript
    /// whether an earlier turn ended in the project (`attest::earlier_turn_in`).
    #[serde(default)]
    pub stops: u32,
}

/// Whether `session`'s own accrual must restart rather than fold one more
/// gap onto what it already carries - see this section's own doc comment,
/// fifth rewrite. Two cases, both "start over": no event has ever been seen
/// for this (project, session) pair (`anchor_unix` is `None`); or a newer
/// evaluation report has been seen for the project than this accrual period
/// ever accounted for (`last_evaluation_seen` strictly later than
/// `anchor_unix` - a report seen BEFORE this period began was already the
/// reason for the reset that started it, most recently).
///
/// NO LONGER TAKES `now_unix`, AND NO LONGER RESETS ON A CALENDAR-DAY
/// CROSSING - dropped 2026-09-17 (seventh rewrite, this section's own doc
/// comment) alongside `eval_done_today`/`crate::time::same_utc_day`, which
/// this used to call for exactly that clause. `eval_report_covers`'s own
/// rolling window has no midnight to cross in the first place, so there is
/// no longer an instant "a fresh `EVAL_FIRST_WORK_MINUTES` ask becomes
/// possible again" tied to the calendar for this to chase - only the two
/// cases above ever restart the accrual now. This also retired the elaborate
/// "pin the fixture at noon UTC" workaround `serve/tests/evaluation_debt_
/// stop_hook.rs`'s own `seed_session_work_with_risk` needed for the old
/// clause: measured there, a fixture built from literal "now" could land on
/// a different UTC day than the real hook subprocess's own clock read
/// moments later when a test happened to run within the fixture's own
/// minutes of real UTC midnight, so `seed_session_work_with_risk` had to
/// dodge the boundary instead of just using "now" - a race that no longer
/// exists once nothing here reads a calendar day at all.
fn session_work_reset_needed(session: &SessionWorkState, last_evaluation_seen: Option<i64>) -> bool {
    match session.anchor_unix {
        None => true,
        Some(anchor) => last_evaluation_seen.is_some_and(|seen| seen > anchor),
    }
}

/// One hook event's worth of work, folded onto `session`'s own running
/// total - the pure heart of the accrual (see this section's own doc
/// comment, fifth rewrite). A reset (`session_work_reset_needed` above)
/// discards whatever was accrued before it outright and starts a fresh
/// anchor at `now_unix`, contributing no gap of its own - there is no
/// honest "previous event" to measure against once the period it belonged
/// to is over. Otherwise, the gap since `session.last_event_unix` (`now_
/// unix` itself when this pair has an anchor but, oddly, no recorded event -
/// never observed in practice, since a reset always sets both together; the
/// safe "no gap" fallback rather than a panic) is real work when it is
/// under `EVAL_PAUSE_MINUTES` and is added in full; at or over it, it is a
/// pause and adds nothing - though `last_event_unix` still moves forward to
/// `now_unix` regardless, so a LATER short gap is never measured against a
/// stale instant from before the pause (the defect a naive "only update on
/// a write" version would have - see `record_hook_event`'s own doc comment
/// on the write throttle for why that one is safe and this one would not
/// be). A negative gap (clock skew) is clamped to zero, never subtracted.
///
/// `event` (sixth rewrite, 2026-09-17 - see this section's own "the repeat's
/// own risk" doc comment) folds onto the two risk counters the identical way
/// a reset already folds onto `accrued_secs`: a reset discards them outright,
/// then this same event's own kind seeds the fresh period (an `UntestedEdit`
/// that itself triggered a reset still counts as the period's first edit;
/// nothing else does). Otherwise: `UntestedEdit` adds one to `edits_since_
/// test`, `TestRun` drops it straight back to zero, `CompactStart` sets
/// `compacted_since_anchor` (sticky - never cleared by anything but a reset),
/// and `Other` touches neither.
pub fn accrue_session_work(session: &SessionWorkState, now_unix: i64, last_evaluation_seen: Option<i64>, event: HookEventKind) -> SessionWorkState {
    if session_work_reset_needed(session, last_evaluation_seen) {
        return SessionWorkState {
            anchor_unix: Some(now_unix),
            accrued_secs: 0,
            last_event_unix: Some(now_unix),
            edits_since_test: u32::from(event == HookEventKind::UntestedEdit),
            compacted_since_anchor: event == HookEventKind::CompactStart,
            stops: session.stops,
        };
    }
    let gap = now_unix - session.last_event_unix.unwrap_or(now_unix);
    let add = if (0..EVAL_PAUSE_MINUTES * 60).contains(&gap) { gap } else { 0 };
    let edits_since_test = match event {
        HookEventKind::UntestedEdit => session.edits_since_test + 1,
        HookEventKind::TestRun => 0,
        HookEventKind::CompactStart | HookEventKind::Other => session.edits_since_test,
    };
    SessionWorkState {
        anchor_unix: session.anchor_unix,
        accrued_secs: session.accrued_secs + add,
        last_event_unix: Some(now_unix),
        edits_since_test,
        compacted_since_anchor: session.compacted_since_anchor || event == HookEventKind::CompactStart,
        stops: session.stops,
    }
}

/// This project's own two facts for the evaluation debt's trigger (see this
/// section's own doc comment for why a per-project sidecar replaced a single
/// global verdict clock). `#[serde(default)]` on every field: a sidecar
/// written by an earlier partial run, or hand-written for a test, must still
/// parse, with "nothing known yet" rather than a parse failure - the same
/// fail-open stance `capture::Marker`'s own fields already take.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEvalState {
    /// The first time a main-session Stop was ever seen in this project -
    /// `None` before that has ever happened. Set once
    /// (`update_eval_debt_state`'s `get_or_insert`) and never cleared again:
    /// unlike the ceiling-crossing clock this replaced (`over_ceiling_since`,
    /// still the name a sidecar written before 2026-09-16 carries - see the
    /// `serde(alias)` below for why that value carries over unchanged), a
    /// quiet day, or the judgement debt dropping to zero, no longer resets
    /// anything: the question this field answers is no longer "how long has
    /// a backlog sat over some line" but simply "how long has THOR been
    /// tracking this project at all".
    #[serde(alias = "over_ceiling_since", default)]
    pub tracking_since: Option<i64>,
    /// Every id of a live Report of this project carrying the `evaluation-report`
    /// tag, as of the most recent Stop that looked (a retracted report drops out
    /// at the next one). A record of what is on file, nothing more: since step 16 a
    /// report on file silences nothing until THOR's validator says it counts
    /// (`last_evaluation_seen` below reads that from the log).
    #[serde(default)]
    pub known_report_ids: std::collections::BTreeSet<String>,
    /// When this project's evaluation was filed: the transcript timestamp of
    /// the filing call's result of the newest VALID evaluation report of the
    /// project (`eval_filing::newest_valid_evaluation`) - `None` when it has
    /// none. Since step 16 it comes from the log only and is overwritten from
    /// it at every main-session Stop (`update_eval_debt_state`): a value
    /// written here by hand is gone before anything reads it.
    #[serde(default)]
    pub last_evaluation_seen: Option<i64>,
    /// The id of that report, named so a reader (`doctor`, the Stop hook's
    /// own message) can point at which report silences this. From the log
    /// only, like `last_evaluation_seen`.
    #[serde(default)]
    pub last_evaluation_report_id: Option<String>,
    /// How many times the Stop hook has blocked a turn for this project's
    /// evaluation debt since the last report was seen - added 2026-09-16
    /// (fourth rewrite, this section's own doc comment) to replace the old
    /// once-per-SESSION sidecar (`bin/serve.rs`'s retired `eval-debt-
    /// asked.json`) now that the debt blocks every turn instead of at most
    /// one per session, so a reader needs to know how many times THIS
    /// PROJECT has been asked, not merely whether one particular session
    /// already heard it once. Reset to 0 the moment a new report is seen
    /// (`update_eval_debt_state` below, the same branch that stamps `last_
    /// evaluation_seen`) - counts asks SINCE THE LAST REPORT, never a
    /// lifetime total.
    #[serde(default)]
    pub asked_count: u32,
    /// The instant the FIRST of those asks happened - `None` when nothing
    /// is currently unanswered (no report is owed right now, or the debt
    /// has never fired since the last one was seen). Set once
    /// (`record_eval_debt_asked`'s own `get_or_insert`) and reset to `None`
    /// alongside `asked_count` the moment a new report is seen.
    #[serde(default)]
    pub first_asked_since_report: Option<i64>,
    /// Every session's own accrued-work account inside this project, keyed
    /// by session id - added 2026-09-17 (fifth rewrite, this section's own
    /// doc comment) alongside `accrue_session_work`/`record_hook_event`.
    /// `#[serde(default)]` so a sidecar written before this field existed
    /// parses with an empty map, exactly the "no work accrued yet" state a
    /// session this old sidecar never heard of would read as anyway.
    #[serde(default)]
    pub sessions: std::collections::BTreeMap<String, SessionWorkState>,
    /// THE PROJECT'S OWN WORK CLOCK (step 17, B8): every hook event of every
    /// session in this project adds the gap since the PROJECT's previous
    /// event, when that gap is under `EVAL_PAUSE_MINUTES` - so parallel
    /// sessions are counted once - and the risk counters likewise per
    /// project. `eval_debt_owed` reads this. Reset only by a new valid
    /// evaluation read from the log (`update_eval_debt_state`). A sidecar
    /// written before this field existed starts it from its largest session
    /// accrual (`record_hook_event`), never from zero.
    #[serde(default)]
    pub work: SessionWorkState,
}

/// The whole sidecar: one [`ProjectEvalState`] per project key (see
/// [`project_key`]).
pub type EvalDebtState = std::collections::BTreeMap<String, ProjectEvalState>;

/// Where the evaluation debt's trigger state lives, next to the store - the
/// same directory and the same naming convention as every other sidecar on
/// this boundary (`eval-debt-asked.json`, `teeth-asked.json`, `session-
/// watermark.json`, all in `bin/serve.rs`).
pub fn eval_debt_state_path(db: &Path) -> PathBuf {
    db.parent().unwrap_or_else(|| Path::new(".")).join("eval-debt-state.json")
}

/// Read the whole sidecar. FAIL-OPEN, the same stance every sidecar on this
/// boundary already takes (`capture::read_markers`, `bin/serve.rs`'s own
/// session-watermark reader): a missing file, an unreadable one, or one that
/// fails to parse all come back as an empty map - "nothing known yet", never
/// an error, since this backs a Stop-time read/write path that must never
/// block and a `doctor` read path that must never speak on failure.
pub fn read_eval_debt_state(db: &Path) -> EvalDebtState {
    std::fs::read_to_string(eval_debt_state_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The sidecar for a read-modify-write, under its lock (hold the returned lock
/// until the write is done). `None` when the file is there but cannot be
/// read right now: the caller then keeps the file and skips its update. A
/// file that does not parse is set aside and read as an empty state
/// (`store_dir::read_json_for_update`).
fn lock_and_read_eval_debt_state(db: &Path) -> (crate::store_dir::FileLock, Option<EvalDebtState>) {
    let path = eval_debt_state_path(db);
    let lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&path));
    let state = crate::store_dir::read_json_for_update::<EvalDebtState>(&path).map(Option::unwrap_or_default);
    (lock, state)
}

/// This project's own two facts, or the all-default "nothing known yet"
/// state when the sidecar - or just this project's own entry in it - does
/// not exist. READ-ONLY: `doctor` (`ops::health::judgement_debt_line`) calls
/// this, and only this, never [`update_eval_debt_state`] below - a read-only
/// diagnostic must never write, or the two facts it reports would depend on
/// whichever tool happened to run last.
pub fn project_eval_state(db: &Path, project: Option<&str>) -> ProjectEvalState {
    read_eval_debt_state(db).remove(project_key(project)).unwrap_or_default()
}

/// The project `session_id` last did work in, read from this same sidecar -
/// `None` when the session never worked inside any project at all.
///
/// THE DEFECT THIS CLOSES (2026-09-26). Every debt resolved "which project"
/// from the payload's CURRENT working directory alone, so a session that had
/// worked in a project for an hour and then changed directory to a folder
/// that belongs to no project - a scratch folder, a temp dir - made every
/// debt about that project fall silent: the work was still owed, the Stop
/// that should ask for it simply no longer knew where it belonged. A caller
/// falls back to this only when the working directory resolves to nothing;
/// a directory that resolves to a real project always wins.
pub fn last_project_of_session(db: &Path, session_id: &str) -> Option<String> {
    newest_project_of_session(&read_eval_debt_state(db), session_id).map(str::to_string)
}

/// The sessions that have worked in `project` since `since_unix` (unix
/// seconds), from the evaluation sidecar's per-session clocks. Empty when the
/// sidecar has no such project.
pub fn sessions_of_project_since(db: &Path, project: &str, since_unix: i64) -> std::collections::BTreeSet<String> {
    read_eval_debt_state(db)
        .get(project)
        .map(|state| {
            state
                .sessions
                .iter()
                .filter(|(_, s)| s.last_event_unix.is_some_and(|t| t >= since_unix))
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// `last_project_of_session` on a sidecar already read: the project whose
/// entry for `session_id` has the newest `last_event_unix`.
pub(crate) fn newest_project_of_session<'a>(all: &'a EvalDebtState, session_id: &str) -> Option<&'a str> {
    all.iter()
        .filter(|(key, _)| !key.is_empty())
        .filter_map(|(key, state)| state.sessions.get(session_id).map(|s| (key.as_str(), s.last_event_unix.unwrap_or(i64::MIN))))
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(key, _)| key)
}

/// Every id of a live Report, scoped to EXACTLY `project` (not
/// `project::applies_to`'s "or global" rule: a report filed for one project
/// must never silence a different project's own debt), carrying the
/// `evaluation-report` tag - the membership `known_report_ids` records.
fn evaluation_report_ids(store: &EventStore, project: Option<&str>) -> Vec<String> {
    crate::live::live_items(store)
        .into_iter()
        .filter(|li| li.item.kind == model::item::Kind::Report)
        .filter(|li| li.item.project.as_deref() == project)
        .filter(|li| li.item.tags.iter().any(|t| t == "evaluation-report"))
        .map(|li| li.id)
        .collect()
}

/// Refresh this project's own facts from `store` as it stands right now,
/// and write the sidecar back if anything actually changed. Called ONCE PER
/// MAIN-SESSION STOP in a project (`bin/serve.rs`'s `hook_once`,
/// unconditionally within its own `!is_subagent && stop_project.is_some()`
/// guard) - deliberately unconditioned by the enough-time-worked-here gate
/// that decides whether the obligation is actually SHOWN (the minutes-
/// worked half of `eval_debt_owed`): that is about whether to SPEAK, this
/// is about whether the RECORD stays true, and a session that is never
/// asked must still leave the tracking clock and the report sighting
/// exactly as accurate as one that was. NEVER called at all for a checkout
/// with no project (`stop_project.is_some()`, added 2026-09-16) - see this
/// file's own "evaluation debt" section doc comment, third rewrite, for
/// why: no project means no Report can ever be filed to silence this, so
/// there is nothing honest for a `""`-keyed entry to track.
///
/// NEVER CALLED BY `doctor` (`ops::health::judgement_debt_line`), which
/// reads this same state through [`project_eval_state`] but must stay
/// read-only - see that function's own doc comment.
pub fn update_eval_debt_state(store: &EventStore, db: &Path, project: Option<&str>, now_unix: i64) -> ProjectEvalState {
    // What the LOG says is worked out before the sidecar's lock is taken: it
    // reads the store and may take a while, and nothing in it depends on the
    // sidecar.
    let valid = crate::eval_filing::newest_valid_evaluation(store, project);
    let known_ids = evaluation_report_ids(store, project);
    let (_lock, state) = lock_and_read_eval_debt_state(db);
    let readable = state.is_some();
    let mut all = state.unwrap_or_default();
    let key = project_key(project).to_string();
    let before = all.get(&key).cloned().unwrap_or_default();
    let mut entry = before.clone();

    // `tracking_since`: set on the FIRST main-session Stop this project was
    // ever seen at (`get_or_insert` never overwrites a `Some`), and left
    // untouched on every Stop after that, forever. No longer read by
    // anything that decides whether the debt fires (`eval_debt_owed`, since
    // 2026-09-16's fourth rewrite - see this section's own doc comment) but
    // still written, unchanged: a project's own "how long has THOR known
    // about it" is still honest, still cheap to keep true, and an old
    // sidecar already carries it under either name (see the `serde(alias)`
    // above).
    entry.tracking_since.get_or_insert(now_unix);

    // `last_evaluation_seen`/`last_evaluation_report_id` COME FROM THE LOG
    // ONLY (step 16, Z10): the newest VALID validator record of this project
    // whose report is still live and whose machine block still has the
    // digest the validator recorded (`eval_filing::newest_valid_evaluation`),
    // with the time its filing call's result was written in the transcript.
    // Overwritten at every Stop: a hand-edited sidecar - a `last_evaluation_
    // seen` set to "now" with no report behind it - is put back to what the
    // log says before anything reads it. A report that is only ON FILE (an
    // older binary, a repair tool, a side door) is never one: it has no valid
    // record. A NEWLY VALID report also silences the ask counter
    // (2026-09-16, fourth rewrite): it answers every unanswered ask since the
    // last one, so `asked_count`/`first_asked_since_report` reset with it
    // (see `record_eval_debt_asked` below for the other half).
    let seen = valid.as_ref().and_then(|v| v.filed_at.as_deref()).and_then(crate::eval_filing::unix_of_timestamp);
    let report_id = valid.as_ref().filter(|_| seen.is_some()).map(|v| v.report.clone());
    if report_id.is_some() && report_id != before.last_evaluation_report_id {
        entry.asked_count = 0;
        entry.first_asked_since_report = None;
    }
    entry.last_evaluation_seen = seen;
    entry.last_evaluation_report_id = report_id;
    // Only what is on file NOW: nothing reads an id of a report that no longer exists, so the
    // set no longer grows with every report a project ever filed.
    entry.known_report_ids = known_ids.into_iter().collect();
    // THE ONE RESET (step 17): a valid evaluation filed after an accrual
    // began ends it - the project clock's and every session's of the
    // project. Read from the log here, never from the sidecar's own copy
    // (a hook event resets nothing). `stops` survives: it counts Stops.
    if let Some(seen) = seen {
        let fresh = |old: &SessionWorkState| SessionWorkState {
            anchor_unix: Some(now_unix),
            accrued_secs: 0,
            last_event_unix: Some(now_unix),
            edits_since_test: 0,
            compacted_since_anchor: false,
            stops: old.stops,
        };
        if entry.work.anchor_unix.is_some_and(|anchor| seen > anchor) {
            entry.work = fresh(&entry.work);
        }
        for session in entry.sessions.values_mut() {
            if session.anchor_unix.is_some_and(|anchor| seen > anchor) {
                *session = fresh(session);
            }
        }
    }

    if entry == before || !readable {
        return entry;
    }
    all.insert(key, entry.clone());
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = crate::store_dir::write(&eval_debt_state_path(db), text);
    }
    entry
}

/// Record one more Stop-hook ask for this project's evaluation debt -
/// called only when the debt actually fires and the turn is about to be
/// blocked for it (`bin/serve.rs`'s `hook_once`, right where the old
/// session-keyed `record_eval_debt_asked` used to write `eval-debt-
/// asked.json`, retired 2026-09-16 alongside the once-per-session gate - see
/// this section's own doc comment, fourth rewrite). Increments this
/// project's own `asked_count` and, if nothing is currently unanswered,
/// stamps `first_asked_since_report` with `now_unix` - `get_or_insert`,
/// exactly like `tracking_since` above, so a repeat ask never moves the
/// clock a later reader measures "how long has this gone unanswered"
/// against. Both are reset together the moment `update_eval_debt_state`
/// above next sees a new report.
///
/// UNCONDITIONAL WRITE, unlike `update_eval_debt_state` above: every call
/// here is a real state change (the count always goes up by at least one),
/// so there is no "nothing changed" case to short-circuit.
///
/// Best effort, like every sidecar here: a write that fails leaves the next
/// ask to try again, never breaks a turn.
pub fn record_eval_debt_asked(db: &Path, project: Option<&str>, now_unix: i64) {
    let (_lock, state) = lock_and_read_eval_debt_state(db);
    let Some(mut all) = state else { return };
    let key = project_key(project).to_string();
    let mut entry = all.get(&key).cloned().unwrap_or_default();
    entry.asked_count += 1;
    entry.first_asked_since_report.get_or_insert(now_unix);
    all.insert(key, entry);
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = crate::store_dir::write(&eval_debt_state_path(db), text);
    }
}

/// The impure half of `accrue_session_work`: read this (project, session)
/// pair's own accrual out of the sidecar, fold in one more hook event at
/// `now_unix`, and write the result back - UNLESS the change is small enough
/// to skip, in which case the caller still gets the correct computed value,
/// only not yet persisted. `None` for `project: None`, touching neither the
/// sidecar nor the filesystem at all - the identical stance every other
/// evaluation-debt write already takes (`update_eval_debt_state`'s own call
/// site in `bin/serve.rs`'s `hook_once`): a checkout with no project can
/// never file the Report that silences this debt, so there is nothing
/// honest for a `""`-keyed session entry to track.
///
/// CALLED ON EVERY HOOK EVENT of a session inside a project - `SessionStart`,
/// `UserPromptSubmit`, `PreToolUse` and `Stop` alike, a subagent's own
/// events included (`bin/serve.rs`'s `hook_once`, unconditioned by
/// `is_subagent`: a subagent's own work still counts as work of ITS session,
/// even though its `Stop` can never be the one that blocks - that gate is
/// applied where `evaluation_debt` decides whether to speak, never here).
/// Deliberately store-free, unlike `update_eval_debt_state`: this never
/// opens the `EventStore` at all, only the small JSON sidecar already beside
/// it, which is what keeps it cheap enough to call from `PreToolUse` on
/// every single tool call without turning that path into a store scan.
///
/// THE WRITE THROTTLE. Persists the whole sidecar back to disk when `is_stop`
/// is true (a `Stop` is rare enough, and important enough as the one event
/// that can actually block a turn, that it is never worth deferring), OR
/// when a reset just happened (`after.anchor_unix != before.anchor_unix` -
/// worth making durable immediately, though even an unwritten reset
/// self-heals on the very next event, since `session_work_reset_needed`
/// re-derives it fresh from the still-stale on-disk anchor rather than from
/// anything this call would have cached), OR when the WALL-CLOCK gap since
/// the on-disk `last_event_unix` has already reached `EVAL_WORK_WRITE_
/// THROTTLE_SECS` (or there is no on-disk value yet at all - the very first
/// event this pair has ever seen, which must always be durable or nothing
/// could ever accrue a second time). That last condition is deliberately the
/// RAW gap, not the accrued delta: a gap classified as a PAUSE adds nothing
/// to `accrued_secs`, so an accrued-delta throttle would never force a write
/// for one, leaving `last_event_unix` on disk stuck before the pause - and
/// the very next short, genuinely-worked gap would then be measured against
/// that stale pre-pause instant instead of the real previous event, merging
/// two gaps that should have been judged separately (see `accrue_session_
/// work`'s own doc comment on why `last_event_unix` always moves forward
/// even when a pause adds no work). Measuring the raw gap instead closes
/// that: any gap at least as long as the throttle - work or pause alike -
/// is always written before it can go stale enough to matter, and only a
/// run of gaps each smaller than the throttle itself is ever left to
/// telescope into the next write, which is exact by construction (the sum
/// of gaps each under a bound, none of which individually reached `EVAL_
/// PAUSE_MINUTES`, equals one merged gap that has not reached it either).
///
/// A SWITCH BACK IS WRITTEN AT ONCE TOO. `last_project_of_session` reads the
/// newest `last_event_unix` on disk, and the hard guards fall back to it
/// (`project::session_project`). Left to the throttle, a session that worked
/// in alpha, touched beta and came back to alpha within a minute still read
/// as "last in beta" on disk, so a `cd` into a folder of no project right
/// after would be judged under beta's rules instead of alpha's.
///
/// STEP 17: the same event also folds onto the PROJECT's clock
/// (`ProjectEvalState::work`), measured from the project's own previous
/// event, and nothing here resets an accrual from the sidecar's own
/// `last_evaluation_seen` any more - only `update_eval_debt_state` does, from
/// the log. The throttle also writes when the project's own gap reached it.
pub fn record_hook_event(
    db: &Path,
    project: Option<&str>,
    session_id: &str,
    is_stop: bool,
    now_unix: i64,
    event: HookEventKind,
) -> Option<SessionWorkState> {
    record_event(db, project, session_id, is_stop, false, now_unix, event)
}

/// `record_hook_event` for a MAIN session's Stop: also counts the Stop
/// (`SessionWorkState::stops`, Q10). A subagent's Stop is recorded with
/// `record_hook_event` and counts no Stop.
pub fn record_main_stop(db: &Path, project: Option<&str>, session_id: &str, now_unix: i64) -> Option<SessionWorkState> {
    record_event(db, project, session_id, true, true, now_unix, HookEventKind::Other)
}

/// The project clock of a sidecar written before step 17: its largest
/// session accrual since the last evaluation it knows of, so the upgrade
/// never restarts a project's clock at zero.
fn project_clock_from_sessions(entry: &ProjectEvalState) -> SessionWorkState {
    let since = entry.last_evaluation_seen.unwrap_or(i64::MIN);
    let current = entry.sessions.values().filter(|s| s.anchor_unix.is_some_and(|a| a >= since));
    match current.max_by_key(|s| s.accrued_secs) {
        Some(s) => SessionWorkState { stops: 0, ..s.clone() },
        None => SessionWorkState::default(),
    }
}

fn record_event(
    db: &Path,
    project: Option<&str>,
    session_id: &str,
    is_stop: bool,
    main_stop: bool,
    now_unix: i64,
    event: HookEventKind,
) -> Option<SessionWorkState> {
    project?;
    let (_lock, state) = lock_and_read_eval_debt_state(db);
    let readable = state.is_some();
    let mut all = state.unwrap_or_default();
    let key = project_key(project).to_string();
    let mut entry = all.get(&key).cloned().unwrap_or_default();
    let before = entry.sessions.get(session_id).cloned().unwrap_or_default();
    let mut after = accrue_session_work(&before, now_unix, None, event);
    if main_stop {
        after.stops = after.stops.saturating_add(1);
    }
    let project_before = match entry.work.anchor_unix {
        Some(_) => entry.work.clone(),
        None => project_clock_from_sessions(&entry),
    };
    let project_after = accrue_session_work(&project_before, now_unix, None, event);
    let project_gap_elapsed =
        !entry.work.last_event_unix.is_some_and(|t| now_unix - t < EVAL_WORK_WRITE_THROTTLE_SECS);
    entry.work = project_after;

    let reset_happened = after.anchor_unix != before.anchor_unix;
    let write_gap_elapsed = project_gap_elapsed || !before.last_event_unix.is_some_and(|t| now_unix - t < EVAL_WORK_WRITE_THROTTLE_SECS);
    // A counter change (either risk field, not merely the gap arithmetic) is
    // written immediately too, alongside `is_stop`/`reset_happened`/`write_
    // gap_elapsed` above - see this section's own "the repeat's own risk"
    // doc comment. Edits and test/build commands are far rarer than every
    // other tool call a session makes, so this never turns every `PreToolUse`
    // into a write the way dropping the time throttle entirely would; it
    // only means the ONE class of event this whole rewrite is about is never
    // the one left sitting unwritten until some later, unrelated event
    // happens to cross the plain time throttle. Losing an increment here
    // would silently understate the very risk the repeat is gated on.
    let counter_changed = after.edits_since_test != before.edits_since_test || after.compacted_since_anchor != before.compacted_since_anchor;
    let switched_here = newest_project_of_session(&all, session_id) != Some(key.as_str());
    if !readable || (!is_stop && !reset_happened && !write_gap_elapsed && !counter_changed && !switched_here) {
        return Some(after);
    }
    entry.sessions.insert(session_id.to_string(), after.clone());
    all.insert(key, entry);
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = crate::store_dir::write(&eval_debt_state_path(db), text);
    }
    Some(after)
}

/// The (session id, its own accrual) this project's sidecar last saw a hook
/// event from, by `last_event_unix` - `doctor`'s own cold-read stand-in for
/// "the current session", since it has no session of its own to ask (see
/// `ops::health::judgement_debt_line`'s own doc comment). `None` when the
/// sidecar holds no session at all for this project yet. READ-ONLY, like
/// every other reader of this sidecar `doctor` uses: never called from a
/// real hook.
pub fn most_recently_active_session(state: &ProjectEvalState) -> Option<(&str, &SessionWorkState)> {
    state.sessions.iter().map(|(k, v)| (k.as_str(), v)).max_by_key(|(_, v)| v.last_event_unix.unwrap_or(i64::MIN))
}

/// The pure resolution rule for a home folder with no `CLAUDE_CONFIG_DIR` set:
/// Claude Code's per-user commands folder is under whichever of these two
/// candidates is set, USERPROFILE tried first. Since 4.8 the rule itself lives in
/// `crate::claude_dirs` (the folder Claude Code was told to use, else
/// `<home>/.claude`), and `ops::install::eval_command_path_from` reads the very
/// same function instead of carrying a copy that could drift; this form stays
/// for the callers that name a home and nothing else. Split into a pure
/// function taking the two candidates as plain strings, rather than reading the
/// environment itself, because `std::env::set_var` is process-wide and races
/// across parallel test threads.
pub fn eval_command_path_from(userprofile: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    crate::claude_dirs::eval_command_file_from(None, userprofile.or(home).map(std::ffi::OsStr::new))
}

/// Where the owner's end-of-session evaluation routine lives right now, read
/// from this process' own environment: `<config folder>/commands/thor-eval.md`,
/// the config folder being `CLAUDE_CONFIG_DIR` when set, else `~/.claude` (4.8,
/// `crate::claude_dirs`).
pub fn default_eval_command_path() -> Option<PathBuf> {
    crate::claude_dirs::eval_command_file()
}

#[cfg(test)]
mod eval_debt_predicate_tests {
    use super::*;

    // A fixed reference instant. Unlike the retired UTC-calendar-day rule,
    // `eval_report_covers`'s rolling window does not care what time of day
    // NOW is - there is no midnight to sit near or cross - so this no longer
    // has to be pinned at noon for the tests below to be obviously correct
    // by eye; any fixed instant does.
    const NOW: i64 = 1_800_014_400;
    const HOUR: i64 = 3600;
    const DAY: i64 = 86400;

    // ---------------------------------------------------- eval_report_covers
    //
    // How long a filed report covers depends on the rhythm (`covers_hours`):
    // a week, or a day while a Max project shows rot.

    #[test]
    fn no_report_ever_seen_never_covers() {
        assert!(!eval_report_covers(None, NOW, 24));
    }

    #[test]
    fn a_report_inside_the_window_covers_and_one_at_the_edge_does_not() {
        assert!(eval_report_covers(Some(NOW - HOUR), NOW, 24), "an hour ago");
        assert!(eval_report_covers(Some(NOW), NOW, 24), "this very instant");
        assert!(eval_report_covers(Some(NOW - 24 * HOUR + 1), NOW, 24), "one second under the edge");
        assert!(!eval_report_covers(Some(NOW - 24 * HOUR), NOW, 24), "exactly the window is already too old");
    }

    #[test]
    fn a_report_seen_at_a_future_instant_does_not_cover() {
        // Clock skew or a hand-edited sidecar must not silence anything early.
        assert!(!eval_report_covers(Some(NOW + HOUR), NOW, 24));
        assert!(!eval_report_covers(Some(NOW + DAY), NOW, 7 * 24));
    }

    #[test]
    fn the_window_is_a_week_unless_a_max_project_shows_rot() {
        assert_eq!(covers_hours(EvalCadence::Weekly, true), EVAL_WEEKLY_DAYS * 24, "a small plan has no daily mode");
        assert_eq!(covers_hours(EvalCadence::WeeklyUnlessRot, false), EVAL_WEEKLY_DAYS * 24);
        assert_eq!(covers_hours(EvalCadence::WeeklyUnlessRot, true), EVAL_ROT_RECHECK_HOURS);
    }

    // --------------------------------------------------------- eval_debt_owed
    //
    // THE RHYTHM (part G): ONE evaluation per week per project. A small plan
    // is strictly weekly (`EvalCadence::Weekly`); Max is weekly too but goes
    // daily while rot is found (`EvalCadence::WeeklyUnlessRot`) and falls back
    // to weekly the moment a counting evaluation finds none.

    const WEEK: i64 = 7 * DAY;

    #[test]
    fn fifty_nine_minutes_worked_is_silent_sixty_one_fires_on_both_plans() {
        for cadence in [EvalCadence::Weekly, EvalCadence::WeeklyUnlessRot] {
            assert!(!eval_debt_owed(cadence, 59, None, NOW, false), "59 minutes must not yet be enough ({cadence:?})");
            assert!(eval_debt_owed(cadence, 61, None, NOW, false), "61 minutes must be enough ({cadence:?})");
            assert!(eval_debt_owed(cadence, EVAL_FIRST_WORK_MINUTES, None, NOW, false), "'at least', not 'more than' ({cadence:?})");
        }
    }

    #[test]
    fn a_small_plan_asks_strictly_once_a_week() {
        let work = 600;
        assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - HOUR), NOW, false), "an hour after a report");
        assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - 3 * HOUR), NOW, false), "no three-hour re-ask");
        assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - 2 * DAY), NOW, false), "two days after");
        assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - WEEK + 1), NOW, false), "one second short of a week");
        assert!(eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - WEEK), NOW, false), "exactly a week is due");
        assert!(eval_debt_owed(EvalCadence::Weekly, work, None, NOW, false), "never evaluated is due");
    }

    #[test]
    fn a_small_plan_never_switches_to_daily_whatever_rot_is_found() {
        for age in [HOUR, 17 * HOUR, DAY, 25 * HOUR, 3 * DAY, WEEK - 1] {
            assert!(!eval_debt_owed(EvalCadence::Weekly, 600, Some(NOW - age), NOW, true), "rot at {age}s must not shorten a small plan's week");
        }
    }

    #[test]
    fn max_is_weekly_while_the_project_is_clean() {
        assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 2 * DAY), NOW, false));
        assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - WEEK + 1), NOW, false));
        assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - WEEK), NOW, false));
    }

    #[test]
    fn max_goes_daily_while_rot_is_found_and_not_before_a_day_has_passed() {
        assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 23 * HOUR), NOW, true), "23 hours is not yet a day");
        assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - EVAL_ROT_RECHECK_HOURS * HOUR), NOW, true), "a day with rot is due");
        assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 3 * DAY), NOW, true));
        assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, EVAL_FIRST_WORK_MINUTES, None, NOW, true));
        assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 59, Some(NOW - 3 * DAY), NOW, true), "rot never skips the work floor");
    }

    #[test]
    fn max_returns_to_weekly_once_the_rot_is_gone() {
        // The same project, the same report two days back: rot says due, clean says wait.
        let two_days_ago = Some(NOW - 2 * DAY);
        assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, two_days_ago, NOW, true));
        assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, two_days_ago, NOW, false));
    }

    #[test]
    fn the_cadence_follows_the_plan() {
        assert_eq!(cadence_for(crate::plan::Plan::Max), EvalCadence::WeeklyUnlessRot);
        assert_eq!(cadence_for(crate::plan::Plan::Small), EvalCadence::Weekly);
    }

    #[test]
    fn a_switched_off_weekly_check_asks_nothing_and_says_so() {
        assert!(!eval_debt_owed(EvalCadence::Off, 600, None, NOW, true), "off is off, even with rot and no report ever");
        assert!(cadence_clause(EvalCadence::Off).contains("off"));
        assert!(mode_line(EvalCadence::Off, true).contains("switched off"));
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        std::fs::write(&db, b"").unwrap();
        assert_eq!(cadence_in(&db), EvalCadence::Weekly, "no plan on record: the cheap weekly rhythm");
        crate::plan::set_weekly_check(&db, false).unwrap();
        assert_eq!(cadence_in(&db), EvalCadence::Off);
        crate::plan::set_weekly_check(&db, true).unwrap();
        crate::plan::write(&db, crate::plan::Plan::Max, crate::plan::PlanSource::Asked).unwrap();
        assert_eq!(cadence_in(&db), EvalCadence::WeeklyUnlessRot);
    }

    #[test]
    fn the_cadence_clause_names_the_mode_and_the_plan() {
        let small = cadence_clause(EvalCadence::Weekly);
        assert!(small.contains("once a week") && small.contains("never daily"), "{small}");
        let max = cadence_clause(EvalCadence::WeeklyUnlessRot);
        assert!(max.contains("once a week") && max.contains("daily while"), "{max}");
    }

    #[test]
    fn the_ask_says_which_mode_applies_in_one_line() {
        let small = mode_line(EvalCadence::Weekly, false);
        assert!(small.contains("smaller one") && small.contains("once a week"), "{small}");
        let clean = mode_line(EvalCadence::WeeklyUnlessRot, false);
        assert!(clean.contains("Max") && clean.contains("once a week"), "{clean}");
        let rot = mode_line(EvalCadence::WeeklyUnlessRot, true);
        assert!(rot.contains("Max") && rot.contains("daily") && rot.contains("something is wrong"), "{rot}");
        let why = mode_line_why(EvalCadence::WeeklyUnlessRot, Some("3 item(s) owe a verdict"));
        assert!(why.contains("daily until a counting evaluation finds nothing; the reason now: 3 item(s) owe a verdict."), "{why}");
        assert_eq!(mode_line_why(EvalCadence::WeeklyUnlessRot, None), clean);
        assert_eq!(mode_line_why(EvalCadence::Weekly, Some("anything")), small, "a small plan is never daily, so no reason");
        for line in [small, clean, rot, why] {
            assert!(!line.contains('\n'), "one line: {line}");
        }
    }


    #[test]
    fn days_ago_floors_and_never_goes_negative() {
        assert_eq!(days_ago(NOW, NOW - 3 * DAY), 3);
        assert_eq!(days_ago(NOW, NOW - 3 * DAY - 1), 3, "not yet a fourth full day");
        assert_eq!(days_ago(NOW, NOW + HOUR), 0, "a future timestamp reads as 0, never negative");
    }

    #[test]
    fn minutes_ago_floors_and_never_goes_negative() {
        assert_eq!(minutes_ago(NOW, NOW - 3 * 60), 3);
        assert_eq!(minutes_ago(NOW, NOW - 3 * 60 - 1), 3, "not yet a fourth full minute");
        assert_eq!(minutes_ago(NOW, NOW + 60), 0, "a future timestamp reads as 0, never negative");
    }
}

/// `accrue_session_work`/`session_work_reset_needed` (the pure gap/pause/
/// reset rule) and `record_hook_event`/`most_recently_active_session` (its
/// I/O wrapper and doctor's own cold read) - see `usefulness`'s own
/// "evaluation debt" section, fifth rewrite, for the whole story.
#[cfg(test)]
mod session_work_tests {
    use super::*;

    // The identical fixed noon-UTC instant `eval_debt_predicate_tests` uses,
    // for the identical reason: anything within 12 hours either side stays
    // on the same UTC calendar day by eye.
    const NOW: i64 = 1_800_014_400;
    const MIN: i64 = 60;

    // --------------------------------------------- accrue_session_work: gaps

    /// Case named in the build brief: gaps under 30 minutes accrue.
    #[test]
    fn a_gap_under_the_pause_threshold_accrues_in_full() {
        let session = SessionWorkState { anchor_unix: Some(NOW - 10 * MIN), accrued_secs: 5 * MIN, last_event_unix: Some(NOW - 10 * MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.accrued_secs, 5 * MIN + 10 * MIN, "the whole 10-minute gap must be added");
        assert_eq!(after.anchor_unix, session.anchor_unix, "no reset: the anchor must not move");
        assert_eq!(after.last_event_unix, Some(NOW));
    }

    /// Case named in the build brief: a 30-minute gap adds nothing.
    #[test]
    fn a_gap_at_the_pause_threshold_adds_nothing() {
        let session = SessionWorkState {
            anchor_unix: Some(NOW - 40 * MIN),
            accrued_secs: 5 * MIN,
            last_event_unix: Some(NOW - EVAL_PAUSE_MINUTES * MIN),
            ..Default::default()
        };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.accrued_secs, 5 * MIN, "exactly 30 minutes is already a pause, not work");
        assert_eq!(after.last_event_unix, Some(NOW), "the clock still moves forward, even though nothing accrued");
    }

    #[test]
    fn a_gap_just_under_the_pause_threshold_still_accrues_in_full() {
        let session = SessionWorkState {
            anchor_unix: Some(NOW - 40 * MIN),
            accrued_secs: 0,
            last_event_unix: Some(NOW - (EVAL_PAUSE_MINUTES * 60 - 1)),
            ..Default::default()
        };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.accrued_secs, EVAL_PAUSE_MINUTES * 60 - 1, "one second under the threshold must still count in full");
    }

    #[test]
    fn a_negative_gap_from_clock_skew_never_subtracts() {
        let session = SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 100, last_event_unix: Some(NOW + MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.accrued_secs, 100, "a clock that appears to have gone backwards must add zero, never go negative");
    }

    // ---------------------------------------- session_work_reset_needed / resets

    #[test]
    fn the_very_first_event_ever_is_a_reset_to_zero() {
        let after = accrue_session_work(&SessionWorkState::default(), NOW, None, HookEventKind::Other);
        assert_eq!(after, SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 0, last_event_unix: Some(NOW), ..Default::default() });
    }

    /// INVERTED 2026-09-17 (seventh rewrite, this file's own "evaluation
    /// debt" section) from `a_new_utc_day_resets_the_anchor_and_the_work`,
    /// which used to assert the opposite of what this now proves:
    /// `session_work_reset_needed` dropped its own UTC-day clause the same
    /// day `eval_report_covers` replaced the calendar day with a rolling
    /// window, so a session working right through midnight now keeps its
    /// accrued total exactly as it would at any other minute - only "no
    /// anchor yet" or "a newer report was seen" reset it any more.
    #[test]
    fn crossing_a_utc_midnight_no_longer_resets_the_accrual_on_its_own() {
        // One second before today's midnight and one second after it - a
        // real UTC-day crossing, the exact shape the retired clause used to
        // reset on.
        let midnight = NOW - NOW.rem_euclid(86400);
        let session = SessionWorkState { anchor_unix: Some(midnight - 1), accrued_secs: 9_000, last_event_unix: Some(midnight - 1), ..Default::default() };
        let after = accrue_session_work(&session, midnight + 1, None, HookEventKind::Other);
        assert_eq!(after.accrued_secs, 9_000 + 2, "crossing midnight must not drop what was already accrued");
        assert_eq!(after.anchor_unix, session.anchor_unix, "and must not restart the anchor either");
    }

    #[test]
    fn an_ordinary_short_gap_never_resets_the_accrual() {
        let session = SessionWorkState { anchor_unix: Some(NOW - 5 * MIN), accrued_secs: 100, last_event_unix: Some(NOW - MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.anchor_unix, session.anchor_unix, "a short gap with no newer report must never reset on its own");
    }

    /// Case named in the build brief: a new report resets the anchor and the
    /// work.
    #[test]
    fn a_report_seen_after_the_anchor_resets_the_anchor_and_the_work() {
        let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 3_000, last_event_unix: Some(NOW - MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, Some(NOW - 30 * MIN), HookEventKind::Other);
        assert_eq!(after.accrued_secs, 0, "a report seen since this accrual period began must drop the total");
        assert_eq!(after.anchor_unix, Some(NOW));
    }

    #[test]
    fn a_report_seen_before_the_anchor_never_resets_it_again() {
        // Already accounted for by an earlier reset - a report seen BEFORE
        // this accrual period began must not keep re-triggering one forever.
        let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 100, last_event_unix: Some(NOW - MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, Some(NOW - 90 * MIN), HookEventKind::Other);
        assert_eq!(after.anchor_unix, session.anchor_unix, "a report older than the anchor is old news, not a new reset");
        assert_eq!(after.accrued_secs, 100 + MIN, "the ordinary one-minute gap must still accrue normally");
    }

    #[test]
    fn a_report_seen_at_exactly_the_anchor_instant_never_resets_it_again() {
        // Strictly later, per `session_work_reset_needed`'s own doc comment:
        // a report seen at the exact instant the anchor was set is the
        // report that CAUSED this reset, not a new one on top of it.
        let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 0, last_event_unix: Some(NOW - 60 * MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, Some(NOW - 60 * MIN), HookEventKind::Other);
        assert_eq!(after.anchor_unix, session.anchor_unix);
    }

    // ------------------------------------ accrue_session_work: the two risks
    //
    // `HookEventKind`'s own effect on `edits_since_test`/`compacted_since_
    // anchor` - see this file's own "the repeat's own risk" doc comment.

    #[test]
    fn an_untested_edit_adds_one_to_the_edit_count() {
        let session = SessionWorkState { anchor_unix: Some(NOW - MIN), last_event_unix: Some(NOW - MIN), edits_since_test: 2, ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::UntestedEdit);
        assert_eq!(after.edits_since_test, 3);
    }

    /// Case named in the build brief: a test command resets the edit count.
    #[test]
    fn a_test_run_resets_the_edit_count_to_zero() {
        let session = SessionWorkState { anchor_unix: Some(NOW - MIN), last_event_unix: Some(NOW - MIN), edits_since_test: 5, ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::TestRun);
        assert_eq!(after.edits_since_test, 0);
    }

    /// Case named in the build brief: a .md edit does not count - proven
    /// here at the accrual level too (`classify_hook_event_tests` already
    /// proves the classification itself never produces `UntestedEdit` for
    /// one): an `Other`-classified event must leave the edit count exactly
    /// as it was.
    #[test]
    fn an_other_event_never_moves_the_edit_count() {
        let session = SessionWorkState { anchor_unix: Some(NOW - MIN), last_event_unix: Some(NOW - MIN), edits_since_test: 2, ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::Other);
        assert_eq!(after.edits_since_test, 2);
    }

    #[test]
    fn a_compact_start_sets_the_summary_flag_and_it_stays_sticky() {
        let session = SessionWorkState { anchor_unix: Some(NOW - MIN), last_event_unix: Some(NOW - MIN), ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::CompactStart);
        assert!(after.compacted_since_anchor);
        // Sticky: a LATER ordinary event must not clear it again.
        let later = accrue_session_work(&after, NOW + MIN, None, HookEventKind::Other);
        assert!(later.compacted_since_anchor, "a compaction earlier in the same anchor period is still a real risk");
    }

    /// INVERTED 2026-09-17 (seventh rewrite, this file's own "evaluation
    /// debt" section) from `a_new_utc_day_resets_the_edit_count_and_the_
    /// summary_flag_too` - see `crossing_a_utc_midnight_no_longer_resets_
    /// the_accrual_on_its_own`'s own doc comment for why crossing midnight
    /// is no longer a reset trigger at all: neither is the edit count or the
    /// summary flag, which reset only alongside `accrued_secs`, by the same
    /// `session_work_reset_needed` call.
    #[test]
    fn crossing_a_utc_midnight_no_longer_resets_the_edit_count_or_the_summary_flag() {
        let midnight = NOW - NOW.rem_euclid(86400);
        let session = SessionWorkState {
            anchor_unix: Some(midnight - 1),
            last_event_unix: Some(midnight - 1),
            edits_since_test: 5,
            compacted_since_anchor: true,
            ..Default::default()
        };
        let after = accrue_session_work(&session, midnight + 1, None, HookEventKind::Other);
        assert_eq!(after.edits_since_test, 5, "crossing midnight must not drop the untested-edit count");
        assert!(after.compacted_since_anchor, "or the summary flag");
    }

    /// Case named in the build brief: a new report resets both.
    #[test]
    fn a_report_seen_after_the_anchor_resets_the_edit_count_and_the_summary_flag_too() {
        let session = SessionWorkState {
            anchor_unix: Some(NOW - 60 * MIN),
            last_event_unix: Some(NOW - MIN),
            edits_since_test: 4,
            compacted_since_anchor: true,
            ..Default::default()
        };
        let after = accrue_session_work(&session, NOW, Some(NOW - 30 * MIN), HookEventKind::Other);
        assert_eq!(after.edits_since_test, 0);
        assert!(!after.compacted_since_anchor);
    }

    /// A reset that coincides with the very event that would otherwise have
    /// counted still seeds the fresh period with it - the new period's own
    /// first edit still counts as one, it is only what came BEFORE the reset
    /// that is discarded. Triggered here by `anchor_unix: None` (no event
    /// ever seen for this pair, `session_work_reset_needed`'s own first
    /// case) rather than a UTC-day crossing - see `crossing_a_utc_midnight_
    /// no_longer_resets_the_accrual_on_its_own`'s own doc comment for why
    /// that is no longer a reset trigger at all (seventh rewrite,
    /// 2026-09-17).
    #[test]
    fn a_reset_still_counts_its_own_triggering_event() {
        let session = SessionWorkState { anchor_unix: None, edits_since_test: 5, ..Default::default() };
        let after = accrue_session_work(&session, NOW, None, HookEventKind::UntestedEdit);
        assert_eq!(after.edits_since_test, 1, "the old count is discarded, but this event's own edit still seeds the new period");
    }

    // ----------------------------------------------------- record_hook_event

    fn read_sidecar_session(db: &Path, project: Option<&str>, session_id: &str) -> SessionWorkState {
        project_eval_state(db, project).sessions.get(session_id).cloned().unwrap_or_default()
    }

    #[test]
    fn a_no_project_checkout_is_never_recorded_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        assert_eq!(record_hook_event(&db, None, "s1", false, NOW, HookEventKind::Other), None);
        assert!(!eval_debt_state_path(&db).exists(), "a no-project event must never even create the sidecar");
    }

    #[test]
    fn the_very_first_event_is_always_written_even_though_it_adds_no_accrued_time() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let result = record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).expect("a real project must record");
        assert_eq!(result, SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 0, last_event_unix: Some(NOW), ..Default::default() });
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1"), result, "must be durable on disk immediately");
    }

    /// Case named in the build brief: the write throttle holds (no write on
    /// a PreToolUse that adds under 60 seconds).
    #[test]
    fn a_small_gap_on_a_non_stop_event_is_computed_but_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        let sidecar = eval_debt_state_path(&db);
        let before = std::fs::read_to_string(&sidecar).unwrap();

        let result = record_hook_event(&db, Some("thor"), "s1", false, NOW + 5, HookEventKind::Other).expect("still a real project");
        assert_eq!(result.accrued_secs, 5, "the small gap must still be reflected in the value handed back");

        let after = std::fs::read_to_string(&sidecar).unwrap();
        assert_eq!(before, after, "a 5-second gap on a non-Stop event must never be written to disk");
    }

    #[test]
    fn a_gap_reaching_the_write_throttle_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        record_hook_event(&db, Some("thor"), "s1", false, NOW + EVAL_WORK_WRITE_THROTTLE_SECS, HookEventKind::Other).unwrap();
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").accrued_secs, EVAL_WORK_WRITE_THROTTLE_SECS);
    }

    #[test]
    fn a_stop_event_always_writes_even_for_a_tiny_gap() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        let result = record_hook_event(&db, Some("thor"), "s1", true, NOW + 2, HookEventKind::Other).unwrap();
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1"), result, "a Stop must always be durable immediately");
    }

    /// The hard guards fall back to the session's last project in a folder of
    /// none (`project::session_project`), so a switch back must be on disk at
    /// once: alpha, beta ten seconds later, alpha again ten seconds after
    /// that - all inside the write throttle - and the session's last project
    /// is alpha, not beta.
    #[test]
    fn a_switch_back_to_a_project_is_written_inside_the_throttle() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("alpha"), "s1", false, NOW, HookEventKind::Other).unwrap();
        record_hook_event(&db, Some("beta"), "s1", false, NOW + 10, HookEventKind::Other).unwrap();
        assert_eq!(last_project_of_session(&db, "s1").as_deref(), Some("beta"));
        let back = record_hook_event(&db, Some("alpha"), "s1", false, NOW + 20, HookEventKind::Other).unwrap();
        assert_eq!(last_project_of_session(&db, "s1").as_deref(), Some("alpha"), "the switch back must be on disk");
        assert_eq!(read_sidecar_session(&db, Some("alpha"), "s1"), back);

        // Staying put inside the throttle is still not written.
        let sidecar = std::fs::read_to_string(eval_debt_state_path(&db)).unwrap();
        record_hook_event(&db, Some("alpha"), "s1", false, NOW + 25, HookEventKind::Other).unwrap();
        assert_eq!(std::fs::read_to_string(eval_debt_state_path(&db)).unwrap(), sidecar, "no switch, no write");
    }

    /// Proves the correctness argument in `record_hook_event`'s own doc
    /// comment on the write throttle: a pause must be written immediately
    /// even though it adds no accrued work, or the NEXT short gap would be
    /// measured against a stale pre-pause instant and wrongly read as
    /// another pause.
    #[test]
    fn a_pause_boundary_is_always_written_so_the_next_short_gap_is_not_merged_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        let after_pause = NOW + (EVAL_PAUSE_MINUTES + 5) * 60;
        let result = record_hook_event(&db, Some("thor"), "s1", false, after_pause, HookEventKind::Other).unwrap();
        assert_eq!(result.accrued_secs, 0, "fixture sanity: the pause itself must add nothing");
        assert_eq!(
            read_sidecar_session(&db, Some("thor"), "s1").last_event_unix,
            Some(after_pause),
            "the pause boundary must be written so a later short gap is measured from here, not from before the pause"
        );

        let resumed = after_pause + 30;
        let result = record_hook_event(&db, Some("thor"), "s1", true, resumed, HookEventKind::Other).unwrap();
        assert_eq!(result.accrued_secs, 30, "must be measured from the pause boundary, not telescoped with the pause itself");
    }

    #[test]
    fn two_sessions_in_the_same_project_accrue_independently() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        record_hook_event(&db, Some("thor"), "s2", false, NOW, HookEventKind::Other).unwrap();
        record_hook_event(&db, Some("thor"), "s1", true, NOW + 10 * MIN, HookEventKind::Other).unwrap();
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").accrued_secs, 10 * MIN);
        assert_eq!(
            read_sidecar_session(&db, Some("thor"), "s2").accrued_secs,
            0,
            "a different session in the same project must never see the other one's accrual"
        );
    }

    /// Case named in the build brief: old sidecars parse.
    #[test]
    fn a_sidecar_written_before_sessions_existed_still_parses_and_is_still_usable() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let text = r#"{"thor":{"tracking_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null,"asked_count":0,"first_asked_since_report":null}}"#;
        std::fs::write(eval_debt_state_path(&db), text).unwrap();
        let state = project_eval_state(&db, Some("thor"));
        assert_eq!(state.tracking_since, Some(1234), "fixture sanity: the rest of the entry still reads back");
        assert!(state.sessions.is_empty(), "a sessions field that never existed must default to an empty map");

        assert!(
            record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).is_some(),
            "must still be usable, not choke on the old shape"
        );
    }

    /// Case named in the build brief: old sidecars parse - the narrower
    /// claim, for a sidecar written after `sessions` existed but before the
    /// two risk fields did.
    #[test]
    fn a_sidecar_session_written_before_the_risk_fields_existed_still_parses() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let text = r#"{"thor":{"tracking_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null,"asked_count":0,"first_asked_since_report":null,"sessions":{"s1":{"anchor_unix":1000,"accrued_secs":60,"last_event_unix":1000}}}}"#;
        std::fs::write(eval_debt_state_path(&db), text).unwrap();
        let session = read_sidecar_session(&db, Some("thor"), "s1");
        assert_eq!(session.accrued_secs, 60, "fixture sanity: the rest of the session entry still reads back");
        assert_eq!(session.edits_since_test, 0, "a session written before this field existed must default to zero");
        assert!(!session.compacted_since_anchor, "and the summary flag must default to false");
    }

    /// Case named in the build brief: a counter change is written
    /// immediately - unlike a plain time-only gap under the write throttle
    /// (`a_small_gap_on_a_non_stop_event_is_computed_but_not_written` above),
    /// an untested edit must never wait for the throttle to catch up.
    #[test]
    fn an_untested_edit_is_written_immediately_even_under_the_write_throttle() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::Other).unwrap();
        let sidecar = eval_debt_state_path(&db);
        let before = std::fs::read_to_string(&sidecar).unwrap();

        record_hook_event(&db, Some("thor"), "s1", false, NOW + 5, HookEventKind::UntestedEdit).unwrap();
        let after = std::fs::read_to_string(&sidecar).unwrap();
        assert_ne!(before, after, "an edit that changes the untested-edit counter must be written immediately, even under the time throttle");
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").edits_since_test, 1);
    }

    /// The identical proof for a test/build run resetting the counter back
    /// to zero - also a counter change, also written immediately.
    #[test]
    fn a_test_run_reset_is_written_immediately_even_under_the_write_throttle() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_hook_event(&db, Some("thor"), "s1", false, NOW, HookEventKind::UntestedEdit).unwrap();
        record_hook_event(&db, Some("thor"), "s1", false, NOW + 1, HookEventKind::UntestedEdit).unwrap();
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").edits_since_test, 2, "fixture sanity");
        let sidecar = eval_debt_state_path(&db);
        let before = std::fs::read_to_string(&sidecar).unwrap();

        record_hook_event(&db, Some("thor"), "s1", false, NOW + 3, HookEventKind::TestRun).unwrap();
        let after = std::fs::read_to_string(&sidecar).unwrap();
        assert_ne!(before, after, "a test/build run resetting the counter must be written immediately too");
        assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").edits_since_test, 0);
    }

    // ------------------------------------------- most_recently_active_session

    #[test]
    fn most_recently_active_session_is_none_for_an_empty_project() {
        assert_eq!(most_recently_active_session(&ProjectEvalState::default()), None);
    }

    #[test]
    fn most_recently_active_session_picks_the_latest_last_event() {
        let mut state = ProjectEvalState::default();
        state.sessions.insert(
            "older".to_string(),
            SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 500, last_event_unix: Some(NOW), ..Default::default() },
        );
        state.sessions.insert(
            "newer".to_string(),
            SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 10, last_event_unix: Some(NOW + MIN), ..Default::default() },
        );
        let (id, work) = most_recently_active_session(&state).expect("must find one");
        assert_eq!(id, "newer");
        assert_eq!(work.accrued_secs, 10);
    }
}

#[cfg(test)]
mod eval_debt_state_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};

    fn declare(store: &mut EventStore, id: &str, project: Option<&str>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("something worth knowing about {id}"),
            bindings: vec![Binding::Moment(intent::Action::Commit)],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    /// Served under `ASSISTANT_DELIVERY_ACTOR` (2026-09-19), same reason as
    /// `judgement_debt_counting_tests`'s own `serve_n`: `owe` below claims to
    /// build a real judgement-debt backlog, and only an assistant-attributed
    /// firing counts as one any more.
    fn serve_n(store: &mut EventStore, id: &str, times: usize) {
        for i in 0..times {
            crate::deliver::record_delivery(store, &crate::deliver::nth_session("s", i), "s", ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
        }
    }

    /// A live evaluation-report Report, correctly tagged and scoped - ground
    /// 21 (`model::gate`) refuses a Report with no project at all except one
    /// exempt id, so every fixture Report here needs a real project.
    fn declare_report(store: &mut EventStore, id: &str, project: &str, tags: &[&str]) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: format!("fixture evaluation report {id}"),
            bindings: vec![],
            severity: None,
            project: Some(project.to_string()),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        if model::gate::is_evaluation_report(&item) {
            // An evaluation report is filed only through a THOR tool call
            // (step 15) and counts only once the Stop validated it (step
            // 16): the shared fixture files it for a quiet evaluation of the
            // project, the way Claude Code files one, and validates it.
            let transcripts = tempfile::tempdir().unwrap();
            let session = crate::attest::fixture::SESSION;
            crate::eval_filing::fixture::valid_filing(store, transcripts.path(), session, &item, &format!("toolu_{id}"));
        } else {
            model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
        }
    }

    fn owe(store: &mut EventStore, n: usize, project: Option<&str>) {
        for i in 0..n {
            let id = format!("owed-{}-{i}", project.unwrap_or("global"));
            declare(store, &id, project);
            serve_n(store, &id, JUDGEMENT_DEBT_AFTER);
        }
    }

    // ----------------------------------------------------------- round trip

    #[test]
    fn a_missing_sidecar_reads_as_the_all_default_state() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        assert_eq!(project_eval_state(&db, Some("thor")), ProjectEvalState::default());
    }

    #[test]
    fn ten_hooks_updating_the_sidecar_at_once_lose_no_update_and_leave_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(10));
        let handles: Vec<_> = (0..10)
            .map(|n| {
                let (db, barrier) = (db.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    record_eval_debt_asked(&db, Some("thor"), 1_800_000_000 + n);
                    record_main_stop(&db, Some("thor"), &format!("session-{n}"), 1_800_000_000 + n);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let text = std::fs::read_to_string(eval_debt_state_path(&db)).unwrap();
        let all: EvalDebtState = serde_json::from_str(&text).expect("the sidecar is whole JSON");
        let entry = &all["thor"];
        assert_eq!(entry.asked_count, 10, "every ask is counted");
        assert_eq!(entry.sessions.len(), 10, "every session is there");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert!(!leftovers.iter().any(|n| n.ends_with(".tmp") || n.ends_with(".lock")), "{leftovers:?}");
    }

    /// A sidecar that does not parse will never parse again, so keeping it froze the work clock
    /// for good (the weekly check then never came). It is set aside for a look and the clock
    /// starts again from nothing.
    #[test]
    fn a_sidecar_that_cannot_be_parsed_is_set_aside_and_the_clock_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        std::fs::write(eval_debt_state_path(&db), "{ this is not json").unwrap();
        record_eval_debt_asked(&db, Some("thor"), 1_800_000_000);
        record_main_stop(&db, Some("thor"), "s1", 1_800_000_000);
        let aside = eval_debt_state_path(&db).with_file_name("eval-debt-state.json.corrupt");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ this is not json", "the broken file is kept beside it");
        let all: EvalDebtState = serde_json::from_str(&std::fs::read_to_string(eval_debt_state_path(&db)).unwrap()).unwrap();
        assert!(all["thor"].sessions.contains_key("s1"), "and the updates are written again");
    }

    #[test]
    fn a_corrupt_sidecar_reads_as_the_all_default_state_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        std::fs::write(eval_debt_state_path(&db), "{ this is not json").unwrap();
        assert_eq!(project_eval_state(&db, Some("thor")), ProjectEvalState::default());
    }

    #[test]
    fn a_written_state_reads_back_identical() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        let written = update_eval_debt_state(&store, &db, None, 1_800_000_000);
        let read_back = project_eval_state(&db, None);
        assert_eq!(written, read_back);
        assert_eq!(read_back.tracking_since, Some(1_800_000_000));
    }

    /// UNLIKE THE OLD CEILING-GATED WRITE: `tracking_since` is set the very
    /// first time this function ever runs for a project, regardless of how
    /// large - or how small, even zero - its backlog is, so the sidecar is
    /// written on this very first call rather than held back until some
    /// later crossing.
    #[test]
    fn the_first_call_for_a_project_always_writes_the_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        update_eval_debt_state(&store, &db, None, 1_000);
        assert!(eval_debt_state_path(&db).exists(), "tracking_since is set on the very first call, so the sidecar must exist");
    }

    #[test]
    fn a_second_call_with_nothing_new_never_rewrites_the_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        update_eval_debt_state(&store, &db, None, 1_000);
        let path = eval_debt_state_path(&db);
        let written_once = std::fs::read_to_string(&path).unwrap();
        update_eval_debt_state(&store, &db, None, 2_000);
        let written_twice = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            written_once, written_twice,
            "nothing changed (tracking_since stays, no new report), so the file must stay byte-identical"
        );
    }

    #[test]
    fn two_projects_keep_separate_entries_in_one_sidecar_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        update_eval_debt_state(&store, &db, Some("thor"), 1_000);
        update_eval_debt_state(&store, &db, Some("acme"), 2_000);
        assert_eq!(project_eval_state(&db, Some("thor")).tracking_since, Some(1_000));
        assert_eq!(
            project_eval_state(&db, Some("acme")).tracking_since,
            Some(2_000),
            "each project's own tracking clock starts at its own first Stop, independent of the other"
        );
    }

    // ------------------------------------------------------- tracking_since

    #[test]
    fn tracking_since_is_set_on_the_first_stop_and_never_moves_after() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        let first = update_eval_debt_state(&store, &db, None, 1_000);
        assert_eq!(first.tracking_since, Some(1_000));
        let second = update_eval_debt_state(&store, &db, None, 50_000);
        assert_eq!(second.tracking_since, Some(1_000), "the clock must not restart on a later Stop in the same project");
    }

    /// Case named in the build brief: a low debt never clears the clock -
    /// the defect the old ceiling-gated version had by design (falling back
    /// under the ceiling cleared `over_ceiling_since` outright). `owe` below
    /// crosses what used to be the ceiling, and a verdict then drops the
    /// count back to zero; `tracking_since` must not move either time.
    #[test]
    fn a_low_or_falling_debt_never_clears_tracking_since() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        let first = update_eval_debt_state(&store, &db, None, 1_000);
        assert_eq!(first.tracking_since, Some(1_000), "fixture sanity: tracking started");
        owe(&mut store, 20, None);
        let with_backlog = update_eval_debt_state(&store, &db, None, 2_000);
        assert_eq!(with_backlog.tracking_since, Some(1_000), "a real backlog appearing must not move the clock either");
        crate::mark::record_useful(&mut store, "s", "s", "t", "2026-09-08T00:00:00Z", "owed-global-0", None).unwrap();
        let dropped = update_eval_debt_state(&store, &db, None, 3_000);
        assert_eq!(dropped.tracking_since, Some(1_000), "a verdict that drops the backlog back down must not clear the clock");
    }

    /// Case named in the build brief: an old sidecar carries over as the
    /// clock. A sidecar written before 2026-09-16, carrying the field under
    /// its old name, must still supply the same instant as `tracking_since`
    /// - the whole point of the `serde(alias)` on that field: the clock the
    ///   owner's machine already started keeps running under the new name
    ///   instead of silently resetting to `None` on the first read after the
    ///   upgrade.
    ///
    /// ALSO PROVES the same for `asked_count`/`first_asked_since_report`
    /// (added by the fourth rewrite, this file's own "evaluation debt"
    /// section) the OTHER direction: a sidecar entry written before those
    /// two fields existed at all - this exact JSON shape, with neither key
    /// present - must still parse, reading them as their all-default
    /// "nothing asked yet" values rather than a parse failure.
    #[test]
    fn an_old_sidecar_field_name_carries_over_as_tracking_since() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let text = r#"{"thor":{"over_ceiling_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null}}"#;
        std::fs::write(eval_debt_state_path(&db), text).unwrap();
        let state = project_eval_state(&db, Some("thor"));
        assert_eq!(state.tracking_since, Some(1234), "the old field name must still populate tracking_since");
        assert_eq!(state.asked_count, 0, "a sidecar written before asked_count existed must default it to zero");
        assert_eq!(
            state.first_asked_since_report, None,
            "a sidecar written before first_asked_since_report existed must default it to None"
        );
    }

    // --------------------------------------------------- evaluation reports

    /// When the valid report's filing call's result was written, read from
    /// the validator's record.
    fn filed_at_of(store: &EventStore, id: &str) -> i64 {
        let record = crate::eval_filing::current_validation(store, id).expect("validated");
        record.filed_at.as_deref().and_then(crate::eval_filing::unix_of_timestamp).expect("a filing time")
    }

    /// Step 16: a VALID evaluation report sets `last_evaluation_seen` to the
    /// time its filing call's result was written (from the validator's
    /// record, never the Stop's own clock) and names its id.
    #[test]
    fn a_valid_evaluation_report_sets_last_evaluation_seen_from_its_filing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
        let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        assert_eq!(state.last_evaluation_seen, Some(filed_at_of(&store, "eval-thor-2026-09-01")));
        assert_eq!(state.last_evaluation_report_id.as_deref(), Some("eval-thor-2026-09-01"));
        assert!(state.known_report_ids.contains("eval-thor-2026-09-01"));
    }

    #[test]
    fn the_same_report_seen_again_never_restamps_last_evaluation_seen() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
        let first = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        let again = update_eval_debt_state(&store, &db, Some("thor"), 9_000);
        assert_eq!(again.last_evaluation_seen, first.last_evaluation_seen, "the same report never restamps the clock");
    }

    /// Z10, Z11 at the unit level: a report that is only ON FILE - written
    /// past the tool server's gate, the way an older binary leaves one - sets
    /// nothing; and a hand-edited sidecar is put back to what the log says at
    /// the next Stop.
    #[test]
    fn only_a_valid_report_sets_the_facts_and_an_edited_sidecar_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        let old = Item {
            id: "eval-thor-2026-09-01".to_string(),
            kind: Kind::Report,
            text: "TLDR: filed by an older binary.".to_string(),
            bindings: vec![],
            severity: None,
            project: Some("thor".to_string()),
            tags: vec!["evaluation-report".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let body = model::store::canonical_body(&old).unwrap();
        store.append_event("mcp", "mcp", "mcp", thor_core::event_store::EventKind::FactCreated, &old.id, None, &body).unwrap();
        crate::eval_filing::validate_new_reports(&mut store, Some(dir.path()), crate::attest::fixture::SESSION);
        let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id.as_deref()), (None, None));
        assert!(state.known_report_ids.contains("eval-thor-2026-09-01"), "on file, recorded as such, silencing nothing");

        let mut all = read_eval_debt_state(&db);
        let entry = all.get_mut("thor").unwrap();
        entry.last_evaluation_seen = Some(9_999);
        entry.last_evaluation_report_id = Some("eval-thor-2026-09-01".to_string());
        std::fs::write(eval_debt_state_path(&db), serde_json::to_string(&all).unwrap()).unwrap();
        assert_eq!(project_eval_state(&db, Some("thor")).last_evaluation_seen, Some(9_999), "fixture sanity: edited");
        let state = update_eval_debt_state(&store, &db, Some("thor"), 10_000);
        assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id.as_deref()), (None, None), "put back from the log");
        assert_eq!(project_eval_state(&db, Some("thor")).last_evaluation_seen, None, "and written back");
    }

    /// The set of known report ids followed every report a project ever filed and never shrank.
    /// It now holds only the reports on file.
    #[test]
    fn a_retracted_report_leaves_the_known_report_ids() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["evaluation-report"]);
        declare_report(&mut store, "eval-thor-2026-09-02", "thor", &["evaluation-report"]);
        let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        assert_eq!(state.known_report_ids.len(), 2);
        let head = store
            .get_events_by_entity("eval-thor-2026-09-01")
            .unwrap()
            .iter()
            .rev()
            .find(|e| e.kind == thor_core::event_store::EventKind::FactCreated)
            .unwrap()
            .this_hash
            .clone();
        store
            .append_mutate_checked("s", "l", "t", thor_core::event_store::EventKind::FactRetracted, "eval-thor-2026-09-01", Some(&head), "[retracted: gone]")
            .unwrap();
        let state = update_eval_debt_state(&store, &db, Some("thor"), 6_000);
        assert_eq!(state.known_report_ids.iter().map(String::as_str).collect::<Vec<_>>(), ["eval-thor-2026-09-02"]);
        assert_eq!(read_eval_debt_state(&db).get("thor").unwrap().known_report_ids.len(), 1, "and the sidecar says so");
    }

    #[test]
    fn a_report_missing_the_tag_is_never_counted() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-thor-2026-09-01", "thor", &["some-other-tag"]);
        let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        assert_eq!(state.last_evaluation_seen, None);
    }

    #[test]
    fn a_report_filed_for_a_different_project_never_silences_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-acme-2026-09-01", "acme", &["evaluation-report"]);
        let state = update_eval_debt_state(&store, &db, Some("thor"), 5_000);
        assert_eq!(state.last_evaluation_seen, None, "acme's own report must not silence thor's debt");
    }

    // ------------------------------------------------------- the ask counter
    //
    // `record_eval_debt_asked` (called only when the Stop hook actually
    // fires, never on every Stop the way `update_eval_debt_state` above is)
    // and its own reset, added 2026-09-16 (fourth rewrite, this file's own
    // "evaluation debt" section) to replace the retired once-per-session
    // sidecar. Case named in the build brief: "the ask counter increments
    // per blocked turn and resets when a report is seen".

    #[test]
    fn record_eval_debt_asked_increments_the_count_every_call() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_eval_debt_asked(&db, Some("thor"), 1_000);
        assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 1);
        record_eval_debt_asked(&db, Some("thor"), 2_000);
        assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 2);
        record_eval_debt_asked(&db, Some("thor"), 3_000);
        assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 3, "every call is a real, new ask");
    }

    #[test]
    fn record_eval_debt_asked_stamps_first_asked_since_report_only_on_the_first_call() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_eval_debt_asked(&db, Some("thor"), 1_000);
        assert_eq!(project_eval_state(&db, Some("thor")).first_asked_since_report, Some(1_000));
        record_eval_debt_asked(&db, Some("thor"), 9_000);
        assert_eq!(
            project_eval_state(&db, Some("thor")).first_asked_since_report,
            Some(1_000),
            "a later ask must never move the first-asked clock"
        );
    }

    #[test]
    fn two_projects_keep_separate_ask_counts() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_eval_debt_asked(&db, Some("thor"), 1_000);
        record_eval_debt_asked(&db, Some("thor"), 2_000);
        record_eval_debt_asked(&db, Some("acme"), 5_000);
        assert_eq!(project_eval_state(&db, Some("thor")).asked_count, 2);
        assert_eq!(project_eval_state(&db, Some("acme")).asked_count, 1, "a different project's own count is independent");
    }

    /// THE RESET: a new evaluation report silences not only `last_
    /// evaluation_seen` (already proven above) but also this project's own
    /// ask counter and first-asked clock, in the exact same Stop that first
    /// sees it - the moment a report answers every unanswered ask since the
    /// last one.
    #[test]
    fn a_new_live_evaluation_report_resets_the_ask_counter_and_first_asked_clock() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        record_eval_debt_asked(&db, Some("thor"), 1_000);
        record_eval_debt_asked(&db, Some("thor"), 2_000);
        record_eval_debt_asked(&db, Some("thor"), 3_000);
        let before = project_eval_state(&db, Some("thor"));
        assert_eq!(before.asked_count, 3, "fixture sanity: three unanswered asks so far");
        assert_eq!(before.first_asked_since_report, Some(1_000), "fixture sanity");

        let mut store = EventStore::new(&db).unwrap();
        declare_report(&mut store, "eval-thor-2026-09-16", "thor", &["evaluation-report"]);
        let after = update_eval_debt_state(&store, &db, Some("thor"), 9_000);
        assert_eq!(after.asked_count, 0, "a newly seen report must reset the ask counter to zero");
        assert_eq!(after.first_asked_since_report, None, "and clear the first-asked clock, nothing is unanswered any more");
    }

    /// A second Stop that sees NOTHING new (no new report) must leave an
    /// already-nonzero ask counter exactly as it was - `update_eval_debt_
    /// state` only ever resets it as a SIDE EFFECT of a new report, never on
    /// its own as a general "nothing changed" cleanup.
    #[test]
    fn a_stop_with_no_new_report_never_resets_an_existing_ask_count() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        record_eval_debt_asked(&db, Some("thor"), 1_000);
        record_eval_debt_asked(&db, Some("thor"), 2_000);
        update_eval_debt_state(&store, &db, Some("thor"), 3_000);
        let state = project_eval_state(&db, Some("thor"));
        assert_eq!(state.asked_count, 2, "no new report was seen, so the count must stay exactly as it was");
        assert_eq!(state.first_asked_since_report, Some(1_000));
    }
}

#[cfg(test)]
mod clock_tests;

#[cfg(test)]
mod eval_command_path_tests {
    use super::*;

    #[test]
    fn userprofile_wins_when_both_are_set() {
        assert_eq!(
            eval_command_path_from(Some("C:\\Users\\fixture"), Some("/home/fixture")),
            Some(PathBuf::from("C:\\Users\\fixture").join(".claude").join("commands").join("thor-eval.md"))
        );
    }

    #[test]
    fn home_is_the_fallback_when_userprofile_is_absent() {
        assert_eq!(
            eval_command_path_from(None, Some("/home/fixture")),
            Some(PathBuf::from("/home/fixture").join(".claude").join("commands").join("thor-eval.md"))
        );
    }

    #[test]
    fn neither_set_resolves_to_nothing() {
        assert_eq!(eval_command_path_from(None, None), None);
    }
}
