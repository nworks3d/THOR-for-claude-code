use super::*;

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

/// Noise judgements recorded SINCE each item's most recent mark of
/// usefulness, rather than over its whole life: the LATEST verdict counts.
/// A useful mark protects, and one stray noise decides nothing, because
/// retiring needs two. It is the plain whole-log fold the decay context's
/// verdict-only reading is checked against, so only tests call it.
#[cfg(test)]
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
/// change of text, check or bindings, split by PLACE.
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
pub(crate) fn place_in_body(body: &str) -> Option<String> {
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
// The evaluation debt
//
// The Stop hook asks a session to run the WHOLE end-of-session evaluation (the routine
// `ops::install::seed_eval_command` writes) once its project has gone long enough without one.
// `bin/serve/eval_stop.rs` and `bin/serve/eval_ask.rs` are the Stop-hook wiring; this module is
// the pure half, shared with `doctor` (`ops::health::judgement_debt_line`), so the hook and
// `doctor` read the same numbers from the same sidecar and never drift apart.
//
// - THE RHYTHM follows the plan (`eval_cadence`: `cadence_for`, `eval_debt_owed`): one evaluation
//   per week per project, daily on Max while the project shows rot.
// - THE CLOCK IS ACCRUED WORK, not wall time: every hook event adds the gap since the previous
//   event of the same project when that gap is under `EVAL_PAUSE_MINUTES`, so an idle session
//   accrues nothing. The project's clock (`ProjectEvalState::work`) counts parallel sessions
//   once, and a newer valid report resets it (`session_work_reset_needed`).
// - "STILL COVERED" IS A ROLLING WINDOW from `last_evaluation_seen`, never a calendar day: a
//   night worker's day ends when they sleep, and a report filed at 01:30 must not be asked for
//   again at 02:09 because the UTC date changed in between.
// - NEVER FOR A CHECKOUT WITH NO PROJECT: the report that would settle the debt cannot be filed
//   there (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`), so asking would hold the turn with no
//   honest way out. `update_eval_debt_state` is skipped for it as well, and a sidecar entry
//   keyed `""` is inert.
// - THE ASK HOLDS THE FIRST STOP OF EVERY TURN while the debt stands. The only guard against
//   holding a retry of the same turn is Claude Code's own `stop_hook_active`, handled at the top
//   of the `Stop` arm in `bin/serve/hook_stop.rs`; the debt adds no second copy of it.
// - HOW OFTEN IT WAS ASKED is counted on the project's sidecar entry (`asked_count`,
//   `first_asked_since_report`), not on a session: both reset when `update_eval_debt_state`
//   next sees a new report.
