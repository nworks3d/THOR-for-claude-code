use super::*;

/// How many minutes of ACCRUED WORK (see `SessionWorkState`/`accrue_
/// session_work` below - gap-filtered hook events of this session, so an
/// idle pause contributes nothing) this project must see, since the last
/// reset, before the evaluation debt is willing to speak AT ALL FOR THE
/// FIRST TIME TODAY. An hour, not the half hour first tried: the owner
/// rejected half an hour as too little, because it hijacked
/// the very first question of a session before there was anything to
/// evaluate yet.
///
/// RENAMED FROM `EVAL_MIN_SESSION_MINUTES` (the fifth rewrite -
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
pub(crate) const EVAL_WORK_WRITE_THROTTLE_SECS: i64 = 60;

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

/// THE WHOLE PURE PREDICATE (part G). The 16-hour rolling window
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

// Cadence and clock
//
// THE PER-PROJECT WORK CLOCK (B8). the evaluation was asked of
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
// local process can write (N3), and a hand-set value must not reset a
// session's accrual on its next tool call .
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
pub(crate) fn is_write_kind(kind: EventKind) -> bool {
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
    if model::store::unverified_disputes(store, project, frozen.prev_report_seq, &[]).map_or(true, |disputes| !disputes.is_empty()) {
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

/// THE RUNNING EVALUATION ELSEWHERE, from the log only:
/// another session holds an open evaluation of `project` - not void, not
/// superseded, its report not filed - and that session showed activity on
/// the log within `model::store::EVALUATION_IDLE_MINUTES`. Activity is any
/// event of that session (`session_idle_minutes`), never the start's age:
/// a 60-minute cap on the start's age let a second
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
