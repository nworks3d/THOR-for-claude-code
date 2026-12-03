use super::*;

/// One session's own running account of ACCRUED WORK inside one project -
/// the clock behind the weekly check's "enough work here" test.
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
    /// How many main-session Stops of this session were seen in this project
    /// Survives every reset: it counts Stops, not work. Always 0 in the
    /// project clock (`ProjectEvalState::work`). A sidecar copy any local
    /// process can write, so the Stop also asks the session's transcript
    /// whether an earlier turn ended in the project (`attest::earlier_turn_in`).
    #[serde(default)]
    pub stops: u32,
}

/// Whether `session`'s own accrual must restart rather than fold one more
/// gap onto what it already carries. Two cases, both "start over": no event has ever been seen
/// for this (project, session) pair (`anchor_unix` is `None`); or a newer
/// evaluation report has been seen for the project than this accrual period
/// ever accounted for (`last_evaluation_seen` strictly later than
/// `anchor_unix` - a report seen BEFORE this period began was already the
/// reason for the reset that started it, most recently).
///
/// It takes no `now_unix` and never resets on a calendar-day crossing: the rolling window of
/// `eval_report_covers` has no midnight to cross, so only the two cases above restart the
/// accrual, and a test needs no fixture pinned away from UTC midnight.
pub(crate) fn session_work_reset_needed(session: &SessionWorkState, last_evaluation_seen: Option<i64>) -> bool {
    match session.anchor_unix {
        None => true,
        Some(anchor) => last_evaluation_seen.is_some_and(|seen| seen > anchor),
    }
}

/// One hook event's worth of work, folded onto `session`'s own running
/// total - the pure heart of the accrual. A reset (`session_work_reset_needed` above)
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
pub fn accrue_session_work(session: &SessionWorkState, now_unix: i64, last_evaluation_seen: Option<i64>) -> SessionWorkState {
    if session_work_reset_needed(session, last_evaluation_seen) {
        return SessionWorkState {
            anchor_unix: Some(now_unix),
            accrued_secs: 0,
            last_event_unix: Some(now_unix),
            stops: session.stops,
        };
    }
    let gap = now_unix - session.last_event_unix.unwrap_or(now_unix);
    let add = if (0..EVAL_PAUSE_MINUTES * 60).contains(&gap) { gap } else { 0 };
    SessionWorkState {
        anchor_unix: session.anchor_unix,
        accrued_secs: session.accrued_secs + add,
        last_event_unix: Some(now_unix),
        stops: session.stops,
    }
}
