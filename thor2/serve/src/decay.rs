//! Serving history, and the hypothesis it falsified.
//!
//! THE HYPOTHESIS - "decay by silence". An item served repeatedly and never
//! once marked useful (`crate::mark::record_useful`) stops reaching an
//! injection surface. Never deleted, never hidden from `lookup::search`; only
//! the three injection paths stop showing it. A single mark cancels it
//! permanently. The reasoning was that an item nobody ever engages with
//! should not linger, and the threshold was documented from the start as NOT
//! MEASURED, with "revisit once real serving numbers exist".
//!
//! THE MEASUREMENT, on the first real day of use. Real numbers
//! now exist, and they falsify it outright:
//!
//! - Marks of usefulness recorded in a full day of real work: ZERO. Not few.
//!   None. Nothing in any surface asks for one, and an agent with work to do
//!   does not stop to press a button. So "never marked useful" is not a
//!   signal about the item - it is a constant.
//! - With that constant, the rule degenerates into an unconditional timer:
//!   every item that fires often enough disappears, whatever it says.
//! - It therefore retires the MOST relevant items first, because firing often
//!   is what relevance looks like. Backwards by construction.
//! - Observed after ONE day: four rules had already gone silent. All four
//!   bound to the `prod_data` moment, three of severity `costly`, one
//!   `irreversible`. Rules about not testing a write path against the real
//!   store, and about not running a reseed inside the live container. The
//!   mechanism's first act in production was to remove the owner's data-loss
//!   protection, silently, on the day he started using it.
//!
//! WHAT CHANGED. Silence no longer removes anything from an injection
//! surface. The counters stay, and `status`/`doctor` report "served N times,
//! never marked" as something a person can look at - observability without a
//! silent delete (CONTRACT R3 asks for delivery to be observable; it never
//! asked for unobserved usefulness to mean removal).
//!
//! WHY NOT JUST RAISE THE THRESHOLD, OR ADD A NUDGE. Both are compensating
//! mechanisms for a modelling error, which CONTRACT R9 says must be reported
//! rather than quietly added. A higher threshold delays the same silent
//! deletion; a nudge asking agents to mark things is exactly the kind of
//! behaviour-dependent convention R7 forbids relying on, and the one
//! comparable measurement anyone has (0 of 20 model compliance on a similar
//! ask) says it would not work either.
//!
//! WHAT REPLACED IT, the same day. An explicit NEGATIVE signal - the reader
//! saying "this did not belong here" - is a real observation, where the
//! absence of a positive one is not. And the owner had already produced 182
//! of them: 1.0 kept a `noise` ledger, which the migration left behind, and
//! 455 fireable 2.0 items descend from a fact he had explicitly called noise,
//! one of them nine times. So decay now reads THAT, and only that.
//!
//! WHAT DECAY IS NOW. An item called noise at least `NOISE_MARKS_BEFORE_STALE`
//! times SINCE the last time anyone called it useful stops reaching an
//! injection surface. Never deleted, never hidden from `lookup::search`, and
//! a mark of usefulness still clears every noise mark recorded before it. A
//! serving count decides nothing.
//!
//! TWO LIMITS ADDED LATER (found on a live rule). A noise mark
//! judged the version served when it was given, so a revision that changes the
//! rule's text, check or bindings clears the marks before it
//! (`usefulness::noise_since_last_change`). And a rule whose check can refuse
//! (`sweep::can_refuse`) is never retired from showing: the write guard
//! refuses with it regardless, and a refusal must not come from a rule the
//! user is never shown.
//!
//! WHY A MARK DOES NOT MAKE AN ITEM IMMORTAL.
//! One mark of usefulness must not make an item immortal (`is_stale` returning
//! false forever after it): no operation anywhere undoes a
//! verdict. The judgement debt asks first about the items served most often -
//! the ones already winning every place they can - so the only maintenance
//! loop in the system was quietly freezing exactly the items that dominate,
//! and the cheap one-call answer was the one that did it. Retiring still
//! takes two noise marks, so one stray verdict still decides nothing; what a
//! useful mark no longer does is outrank a reader who changes their mind
//! later, about an item that has since drifted.
//! `status`/`doctor` still report "served N times, never marked" as something
//! to look at, never as a filter.

use crate::input::ServeInput;
use crate::rank::RankedItem;
use crate::usefulness::NoiseTally;
use model::item::{Binding, Item};
use std::collections::{HashMap, HashSet};
use thor_core::event_store::EventStore;

/// Kept for `status`/`doctor`'s "served this many times and never marked
/// useful" line, which is a number to LOOK AT. It decides nothing: see this
/// module's own doc comment for the day that rule was falsified in
/// production.
pub const STALE_AFTER_SERVINGS: usize = 5;

/// Called noise this many times SINCE the last mark of usefulness is where
/// an item stops reaching an injection surface.
///
/// TWO, and not a number picked here: it is what 1.0 already did. Its own
/// rule was that a second noise judgement is where a fact starts costing a
/// slot, and that rule ran for months over the same memory and the same
/// reader. One stray judgement means "not here, this time" - a rule can fire
/// once in the wrong place and still be right. A second means the reader has
/// seen it fire wrongly twice, which is a pattern.
///
/// The owner's own ledger backs the shape: of his 182 noise judgements 135
/// are a single mark and 47 are two or more. A threshold of one would retire
/// nearly four times as much on a signal that has not repeated itself.
pub const NOISE_MARKS_BEFORE_STALE: usize = 2;

/// Noise marks at this many DIFFERENT places say a note is wrong in general, not
/// at one place, and silence it everywhere - today's global rule, reached by
/// places. Two marks at one place silence the note at that place only
/// (`NOISE_MARKS_BEFORE_STALE`); two marks that name no place (every mark
/// written before places existed) silence it everywhere, as they always did.
pub const NOISE_PLACES_BEFORE_GLOBAL: usize = 3;

/// THE ONE comparison with `NOISE_MARKS_BEFORE_STALE`: is this many marks enough?
/// `serve/tests/decay_is_decided_in_exactly_one_place.rs` fails if the literal
/// is ever spelled anywhere else.
fn enough_marks(n: usize) -> bool {
    n >= NOISE_MARKS_BEFORE_STALE
}

/// Could this tally silence the note somewhere? Only then is the note's own
/// history (its revisions since the marks) worth reading.
fn reaches_a_threshold(tally: &NoiseTally) -> bool {
    enough_marks(tally.placeless) || tally.places.values().any(|n| enough_marks(*n)) || tally.places.len() >= NOISE_PLACES_BEFORE_GLOBAL
}

/// The folds of `DecayContext::load` as they were last worked out, with what they were worked
/// out from: the verdicts (`EventStore::verdict_fingerprint`) and the notes
/// (`EventStore::projected_heads_fingerprint`; a note's own changes reset its verdicts).
#[derive(serde::Serialize, serde::Deserialize)]
struct KeptFolds {
    verdicts: (i64, i64),
    notes: (i64, i64),
    ever_marked_useful: Vec<String>,
    /// Per note: its marks that name no place, and its marks per place.
    noise: Vec<(String, usize, std::collections::BTreeMap<String, usize>)>,
}

/// `DecayContext::folds`, KEPT BETWEEN HOOK CALLS. Every hook call that offers notes loads this,
/// and working it out reads every verdict of the log and the whole history of each note that
/// sits at a threshold, most of the time such a call takes on a large memory. Nothing in it changes until a verdict is given or a note is written, and
/// both move a fingerprint, so the folds are kept beside the memory under those two
/// (`<memory file>.verdict-folds.json`, one of the memory's own files) and worked out again
/// only when one has moved. A store with no file, one whose projection is not current and one
/// whose kept file cannot be read are worked out again; a run that must leave the folder
/// as it is reads a kept answer and writes none (`store_dir::write`).
fn kept_folds(store: &EventStore) -> (HashSet<String>, HashMap<String, NoiseTally>) {
    let Some(db) = store.path() else { return DecayContext::folds(store) };
    let fingerprints = (|| {
        let notes = store.kept_heads_fingerprint()?;
        Some((store.verdict_fingerprint().ok()?, notes))
    })();
    let Some((verdicts, notes)) = fingerprints else { return DecayContext::folds(store) };
    let path = thor_core::sidecar::named_after(&db, ".verdict-folds.json");
    let kept: Option<KeptFolds> = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok());
    if let Some(kept) = kept.filter(|k| k.verdicts == verdicts && k.notes == notes) {
        let noise = kept.noise.into_iter().map(|(id, placeless, places)| (id, NoiseTally { placeless, places })).collect();
        return (kept.ever_marked_useful.into_iter().collect(), noise);
    }
    let (ever_marked_useful, noise) = DecayContext::folds(store);
    let mut useful: Vec<String> = ever_marked_useful.iter().cloned().collect();
    useful.sort();
    let mut tallies: Vec<(String, usize, std::collections::BTreeMap<String, usize>)> =
        noise.iter().map(|(id, tally)| (id.clone(), tally.placeless, tally.places.clone())).collect();
    tallies.sort();
    if let Ok(text) = serde_json::to_string(&KeptFolds { verdicts, notes, ever_marked_useful: useful, noise: tallies }) {
        let _ = crate::store_dir::write(&path, text);
    }
    (ever_marked_useful, noise)
}

/// Everything decay needs about the store, loaded once per call so a serving
/// path folds the log a single time rather than once per candidate.
pub struct DecayContext {
    ever_marked_useful: HashSet<String>,
    noise: HashMap<String, NoiseTally>,
    /// The projects that said no to the changelog flow (`changelog_flow`): its
    /// notes are hidden there, and only there.
    flow_off: HashSet<String>,
}

impl DecayContext {
    /// Load what a decay decision needs, once, from the real store: one pass over the verdict events.
    pub fn load(store: &EventStore) -> Self {
        let (ever_marked_useful, noise) = kept_folds(store);
        let flow_off = store.path().map(|db| crate::changelog_flow::off_keys(&db)).unwrap_or_default();
        DecayContext { ever_marked_useful, noise, flow_off }
    }

    /// What `load` works out from the log, with nothing kept: the verdicts in one pass, and
    /// for a note at a threshold its verdicts since it last changed.
    fn folds(store: &EventStore) -> (HashSet<String>, HashMap<String, NoiseTally>) {
        // Deliberately does NOT fold the serving history any more: a serving
        // count decides nothing here, so loading it on every hook call would
        // be work done to reach a number nobody reads.
        // One pass over the verdict events only (an index on kind answers it
        // without reading the firings), not two folds over the whole log.
        let (ever_marked_useful, mut noise) = crate::usefulness::mark_folds(store);
        // A verdict judged the version it was given on. Only an id that
        // already sits at a threshold can change the answer, so only those
        // pay for a look at their own revisions.
        for (id, tally) in noise.iter_mut() {
            if !reaches_a_threshold(tally) {
                continue;
            }
            *tally = crate::usefulness::tally_since_last_change(store, id);
        }
        (ever_marked_useful, noise)
    }

    /// Was this item ever marked useful? Exposed so `status` can report the
    /// look-at number without folding the log a second time, and without
    /// re-deriving the answer itself.
    pub fn was_ever_marked_useful(&self, id: &str) -> bool {
        self.ever_marked_useful.contains(id)
    }

    /// A context with no serving history at all: nothing is stale. The right
    /// default for any caller (and this module's own tests) that has no
    /// event log to fold at all yet.
    pub fn empty() -> Self {
        DecayContext { ever_marked_useful: HashSet::new(), noise: HashMap::new(), flow_off: HashSet::new() }
    }

    /// Whether this item is NEVER hidden, whatever was said about it: pinned,
    /// or a rule whose check can refuse.
    ///
    /// An `Always`-bound item is NEVER stale, and that is not a tuning knob -
    /// it is what `Always` means. Every other binding says "fire when this
    /// file or this action turns up"; `Always` says the owner elevated this
    /// to standing, which is the strongest mark of usefulness there is. A pin
    /// is already a mark, so retiring one for never having been marked
    /// retires it for the wrong reason. Taking a standing rule down is an
    /// unpin, and that is the owner's own act (the evaluation re-reads a pinned
    /// note and has it confirmed or rewritten, never unpinned).
    ///
    /// MEASURED, ON THE FIRST REAL DAY, so this is not a
    /// precaution: the owner runs several Claude Code sessions at once, and
    /// every one of them fires SessionStart. His first restart on 2.0 opened
    /// four sessions inside ten seconds, so all thirteen of his standing
    /// rules spent four of their five allowed servings in one go and decayed
    /// out of the injection surfaces before he had used the tool once.
    /// Raising the threshold would only have moved that failure a restart or
    /// two out (CONTRACT.md R9: a compensating knob is a reported design
    /// failure, not a fix). The modelling error was treating a pin as
    /// something that still has to earn its place.
    ///
    /// A rule whose check can refuse is never hidden either. The write guard
    /// refuses with it whether or not decay shows it, so hiding it would
    /// mean a refusal from a rule the user is never shown.
    fn is_exempt(item: &Item) -> bool {
        item.bindings.iter().any(|b| matches!(b, Binding::Always)) || crate::sweep::can_refuse(item)
    }

    /// Whether this item is currently stale EVERYWHERE: called noise at least
    /// `NOISE_MARKS_BEFORE_STALE` times with no place named, or at
    /// `NOISE_PLACES_BEFORE_GLOBAL` different places, SINCE the last time anyone
    /// called it useful (never "and never once marked useful" - see below). The
    /// one place this module decides it - see `serve/tests/
    /// decay_is_decided_in_exactly_one_place.rs`, which fails if the literal
    /// comparison is ever duplicated elsewhere in this crate.
    ///
    /// A SERVING COUNT DECIDES NOTHING HERE, and that is the whole lesson of
    /// this module's own doc comment: firing often is what relevance looks
    /// like, so retiring on it is backwards. Nor is it "was it ever marked
    /// useful": that form made one verdict permanent and let the maintenance
    /// loop freeze exactly the items that already dominate - see
    /// `usefulness::noise_since_last_useful`. A useful mark still protects: it
    /// clears the marks before it.
    pub fn is_stale(&self, item: &Item) -> bool {
        if Self::is_exempt(item) {
            return false;
        }
        self.noise
            .get(&item.id)
            .is_some_and(|tally| enough_marks(tally.placeless) || tally.places.len() >= NOISE_PLACES_BEFORE_GLOBAL)
    }

    /// Whether this item is stale at the places `input` reaches it through:
    /// stale everywhere (`is_stale`), or called noise at least
    /// `NOISE_MARKS_BEFORE_STALE` times at one of those very places. At any
    /// other place it is still served.
    pub fn is_stale_at(&self, item: &Item, input: &ServeInput) -> bool {
        if self.is_stale(item) {
            return true;
        }
        // A project that said no to the changelog flow never sees its notes.
        if !self.flow_off.is_empty()
            && crate::changelog_flow::is_flow_note(&item.id)
            && input.project.as_deref().is_some_and(|p| self.flow_off.contains(&crate::changelog_flow::key_of(p)))
        {
            return true;
        }
        if Self::is_exempt(item) {
            return false;
        }
        let Some(tally) = self.noise.get(&item.id) else { return false };
        if !tally.places.values().any(|n| enough_marks(*n)) {
            return false;
        }
        crate::rank::matched_places(item, input).iter().any(|place| self.is_stale_at_place(item, place))
    }

    /// Whether this item is silenced at one place (a label of `rank::
    /// matched_places`): stale everywhere, or called noise often enough at
    /// that very place. THE one definition of "silenced at this place": the
    /// serving paths and the judgement debt both ask it.
    pub fn is_stale_at_place(&self, item: &Item, place: &str) -> bool {
        if self.is_stale(item) {
            return true;
        }
        if Self::is_exempt(item) {
            return false;
        }
        self.noise.get(&item.id).is_some_and(|tally| enough_marks(tally.at(place)))
    }

    /// Where the noise marks of `id` stand, for the mark tool's reply.
    pub fn tally_of(&self, id: &str) -> NoiseTally {
        self.noise.get(id).cloned().unwrap_or_default()
    }
}

/// The one place every injection surface calls to drop a stale item AFTER
/// `rank::select`/`session_start::select` has already decided kind/binding
/// eligibility. Order-preserving (a plain filter, never a re-sort): decay
/// never touches ranking, only removes what should not reach a gate at all.
/// Drops what the reader has twice said did not belong, and nothing else.
///
/// THE WRITE GUARD IS DELIBERATELY NOT ONE OF THESE CALLERS. "Every
/// injection surface" above means exactly the three that only ever SHOW
/// something - session start, the per-prompt/per-action render, and their
/// `why`/`check` previews. `serve::absent_guard` (wired into
/// `serve::guard_verdict`'s `file_write`/`command`/`requires`, which the
/// hook runs) is not a fourth one: it decides whether a write is
/// REFUSED outright, and it must never route its own candidate pool through
/// this function. Investigated against another memory server's
/// own rule ("an agent cannot write its own success story"): `mark::
/// record_noise` is callable by the very agent a block just refused, and
/// `NOISE_MARKS_BEFORE_STALE` calls to it is all `is_stale` above needs. Had
/// the guard's candidate pool ever been taken through `retain_live`, two
/// `mark noise` calls plus the write a rule exists to stop would have been
/// enough to get it through - an agent judging the very rule that judges it.
/// It is not wired that way, and `absent_guard.rs` itself names none of this
/// module at all - see `serve/tests/decay_is_decided_in_exactly_one_place.rs`'s
/// own `the_write_guard_never_applies_decay_to_its_candidate_pool` (fails the
/// build the day that source-level claim stops being true) and `serve/tests/
/// decay_never_disarms_the_write_guard.rs` for the end-to-end proof through
/// the real compiled binary. A proof-backed rule comes down only by
/// `retract` (with its reason, logged) or by the owner revising it - never by
/// an agent's own noise verdict on the refusal it just received.
pub fn retain_live(items: Vec<RankedItem>, decay: &DecayContext) -> Vec<RankedItem> {
    items.into_iter().filter(|r| !decay.is_stale(&r.item)).collect()
}

/// `retain_live` for a surface that knows what is happening (a file, a command,
/// a tool, a prompt): an item called noise twice AT the place `input` reaches
/// it through is dropped here too, and still served at every other place.
/// Order-preserving, exactly like `retain_live`.
pub fn retain_live_at(items: Vec<RankedItem>, decay: &DecayContext, input: &ServeInput) -> Vec<RankedItem> {
    items.into_iter().filter(|r| !decay.is_stale_at(&r.item, input)).collect()
}

#[cfg(test)]
mod tests;
