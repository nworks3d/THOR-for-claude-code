use super::*;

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
    // at every Stop). It is read only when it can change the answer: with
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

/// What the Stop knows when it asks `stop_decision`: the session's transcript timeline, whether
/// the Stop just counted was in this project, whether a first Stop is free, the time and the
/// cadence.
#[derive(Clone, Copy)]
pub struct StopFacts<'a> {
    pub timeline: &'a [crate::attest::TimedLine],
    pub stop_here: bool,
    pub first_stop_is_free: bool,
    pub now_unix: i64,
    pub cadence: EvalCadence,
}

/// What a main session's Stop decides about one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopDecision {
    /// Hold the turn with the evaluation ask.
    Ask(EvalClock),
    /// Due, but another session runs its evaluation (D12): one line, no hold.
    /// With how many minutes that session has been quiet on the log.
    Elsewhere(Box<model::store::EvaluationStart>, i64),
    /// Not this session's ask, and why.
    Quiet(&'static str),
}

/// WHO IS ASKED, for one project `session` worked in: the project
/// is due (`project_due`); the session has at least `EVAL_OWN_WORK_MINUTES`
/// of its own work there since the project's newest valid evaluation - the
/// larger of the sidecar's number and its transcript's (`timeline`, the
/// tamper check); with `first_stop_is_free`, this is not its first Stop in
/// the project (Q10: neither the sidecar's Stop count nor the transcript
/// shows an earlier turn there); and no other session runs the evaluation
/// right now (D12). `stop_here` says the Stop just counted was in this
/// project. `state` is as `update_eval_debt_state` left it.
pub fn stop_decision(store: &EventStore, state: &ProjectEvalState, project: &str, session: &str, facts: &StopFacts) -> StopDecision {
    let StopFacts { timeline, stop_here, first_stop_is_free, now_unix, cadence } = *facts;
    let own_minutes = own_minutes_in(state, project, session, timeline);
    let mut work = state.work.clone();
    work.accrued_secs = work.accrued_secs.max(own_minutes * 60);
    // THIS SESSION'S OWN OPEN EVALUATION FIRST: it was started for
    // this session, so it is owed here until its report is filed - whatever
    // the clock, the gates, or another session's start say. Measured
    // A session with an open evaluation was told "running in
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
        return StopDecision::Elsewhere(Box::new(start), idle);
    }
    StopDecision::Ask(EvalClock { work, own_minutes, by_floor })
}

pub(crate) const SHORT_SESSION: &str = "this session has less than ten minutes of its own work here";

pub(crate) const FIRST_STOP: &str = "this is the session's first Stop here";

pub(crate) const NEW_MEMORY: &str = "the project is new and there is nothing to judge yet";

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

/// Whole minutes between `then_unix` and `now_unix`, floored, never
/// negative - `days_ago`'s own rule in a different unit. It is not the
/// evaluation debt's own "how long has this session worked here" clock;
/// retired from that role (fifth rewrite, this section's own doc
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
pub(crate) fn project_key(project: Option<&str>) -> &str {
    project.unwrap_or("")
}

// --------------------------------------------------- the repeat's own risk
//
// THE SIXTH REWRITE: a REPEAT ask (a report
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
