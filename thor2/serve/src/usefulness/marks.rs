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
/// usefulness, rather than over its whole life.
///
/// WHY THE "EVER" FORM WAS WRONG. `ever_marked_useful` made a single useful
/// verdict permanent: no amount of later evidence could ever retire that
/// item again, and there is no operation anywhere in this system that undoes
/// one. Two independent reviews found the same consequence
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
// The evaluation debt (trigger rewritten twice):
// `bin/serve.rs`'s Stop hook, once per session, asks the owner to run the
// WHOLE end-of-session evaluation (`ops::install::seed_eval_command`'s
// routine) rather than judging one more item, once this project has gone
// long enough without one. See `bin/serve/eval_ask.rs`'s own `evaluation_debt` for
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
// owner. A count of items owed was never actually the thing he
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
// way out. `bin/serve/eval_ask.rs`'s `evaluation_debt` and its own call site both
// gate on this independently (see that function's own doc comment);
// `update_eval_debt_state` below is skipped at the same call site too, so a
// no-project checkout's sidecar entry (keyed `""`, see `project_key`)
// never grows a `tracking_since` clock nothing could ever act on. A `""`
// entry already sitting in a sidecar written before this existed - the
// owner's own live sidecar held exactly one, started 21:56,
// from before this gate existed - is left exactly as it is: inert, never
// read for a no-project checkout any more, never deleted either.
//
// A FOURTH REWRITE, THE SAME DAY (owner's he does not
// want to ever have to run an evaluation himself, so a debt that could still
// be waited out - once per session, or once every 24 rolling hours from
// whichever of `tracking_since`/`last_evaluation_seen` was later - was not
// enough). The rule is now "once a day, per project, and it does not let
// go": once this session has worked here for `EVAL_MIN_SESSION_MINUTES`,
// the obligation holds for as long as no evaluation report for this project
// has been FIRST SEEN on the current UTC CALENDAR DAY (`eval_done_today`,
// `crate::time::same_utc_day`) - a report seen yesterday no longer buys
// today's silence, as a report seen 23 hours ago does not.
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
// (`bin/serve/hook_entry.rs`'s `hook_once`, the `already_fired` branch at the very top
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
// A FIFTH REWRITE ("after three hours of work a new evaluation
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
// PART G SUPERSEDES THE ROLLING 16 HOURS AND THE 3-HOUR RE-ASK
// BELOW. The owner's end state was always ONE evaluation per WEEK per project
// as a rot check ("Doel was 1x per week"), and the preconditions are met (the
// write gate tries every rule, teeth rot is zero, fresh-agent blind tests
// pass). The rhythm now follows the plan (`serve::plan`): a small plan is
// strictly weekly; Max is weekly and daily while rot is found. The history
// below is kept because the reasons for the work clock (gap-filtered accrual,
// no UTC day, no tracking_since) still hold: only the window length and the
// repeat changed.
//
// A SEVENTH REWRITE drops the UTC CALENDAR DAY itself, the one
// piece every rewrite above kept: "today" becomes a rolling
// `EVAL_REPORT_COVERS_HOURS` (16) hours from `last_evaluation_seen`
// (`eval_report_covers`, replacing `eval_done_today`/`crate::time::
// same_utc_day`), and `session_work_reset_needed` drops its own UTC-day
// clause to match - the accrual now restarts only when there is no anchor
// yet or a newer report has been seen, never on a midnight crossing.
//
// THE DAY THIS WAS MEASURED (acme-shop eval 2). The report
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
