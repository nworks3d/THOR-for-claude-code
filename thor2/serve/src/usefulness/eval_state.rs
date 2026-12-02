use super::*;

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
    /// still the name a sidecar written carries - see the
    /// `serde(alias)` below for why that value carries over unchanged), a
    /// quiet day, or the judgement debt dropping to zero, no longer resets
    /// anything: the question this field answers is no longer "how long has
    /// a backlog sat over some line" but simply "how long has THOR been
    /// tracking this project at all".
    #[serde(alias = "over_ceiling_since", default)]
    pub tracking_since: Option<i64>,
    /// Every id of a live Report of this project carrying the `evaluation-report`
    /// tag, as of the most recent Stop that looked (a retracted report drops out
    /// at the next one). A record of what is on file, nothing more: a
    /// report on file silences nothing until THOR's validator says it counts
    /// (`last_evaluation_seen` below reads that from the log).
    #[serde(default)]
    pub known_report_ids: std::collections::BTreeSet<String>,
    /// When this project's evaluation was filed: the transcript timestamp of
    /// the filing call's result of the newest VALID evaluation report of the
    /// project (`eval_filing::newest_valid_evaluation`) - `None` when it has
    /// none. it comes from the log only and is overwritten from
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
    /// evaluation debt since the last report was seen -
    /// to replace the old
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
    /// by session id - (fifth rewrite, this section's own
    /// doc comment) alongside `accrue_session_work`/`record_hook_event`.
    /// `#[serde(default)]` so a sidecar written before this field existed
    /// parses with an empty map, exactly the "no work accrued yet" state a
    /// session this old sidecar never heard of would read as anyway.
    #[serde(default)]
    pub sessions: std::collections::BTreeMap<String, SessionWorkState>,
    /// THE PROJECT'S OWN WORK CLOCK: every hook event of every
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
/// watermark.json`, the last kept by `bin/serve/crowding.rs`).
pub fn eval_debt_state_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "eval-debt-state.json")
}

/// Read the whole sidecar. FAIL-OPEN, the same stance every sidecar on this
/// boundary already takes (`capture::read_markers`, `bin/serve/crowding.rs`'s own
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
pub(crate) fn lock_and_read_eval_debt_state(db: &Path) -> (crate::store_dir::FileLock, Option<EvalDebtState>) {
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
/// Why: Every debt resolved "which project"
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
pub(crate) fn evaluation_report_ids(store: &EventStore, project: Option<&str>) -> Vec<String> {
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
/// MAIN-SESSION STOP in a project (`bin/serve/hook_entry.rs`'s `hook_once`,
/// unconditionally within its own `!is_subagent && stop_project.is_some()`
/// guard) - deliberately unconditioned by the enough-time-worked-here gate
/// that decides whether the obligation is actually SHOWN (the minutes-
/// worked half of `eval_debt_owed`): that is about whether to SPEAK, this
/// is about whether the RECORD stays true, and a session that is never
/// asked must still leave the tracking clock and the report sighting
/// exactly as accurate as one that was. NEVER called at all for a checkout
/// with no project (`stop_project.is_some()`) - see this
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
    // 's fourth rewrite - see this section's own doc comment) but
    // still written, unchanged: a project's own "how long has THOR known
    // about it" is still honest, still cheap to keep true, and an old
    // sidecar already carries it under either name (see the `serde(alias)`
    // above).
    entry.tracking_since.get_or_insert(now_unix);

    // `last_evaluation_seen`/`last_evaluation_report_id` COME FROM THE LOG
    // ONLY: the newest VALID validator record of this project
    // whose report is still live and whose machine block still has the
    // digest the validator recorded (`eval_filing::newest_valid_evaluation`),
    // with the time its filing call's result was written in the transcript.
    // Overwritten at every Stop: a hand-edited sidecar - a `last_evaluation_
    // seen` set to "now" with no report behind it - is put back to what the
    // log says before anything reads it. A report that is only ON FILE (an
    // older binary, a repair tool, a side door) is never one: it has no valid
    // record. A NEWLY VALID report also silences the ask counter
    // It answers every unanswered ask since the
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
    // set does not grow with every report a project ever filed.
    entry.known_report_ids = known_ids.into_iter().collect();
    // THE ONE RESET: a valid evaluation filed after an accrual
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
/// blocked for it (`bin/serve/hook_entry.rs`'s `hook_once`, right where the old
/// session-keyed `record_eval_debt_asked` writes `eval-debt-
/// asked.json`, alongside the once-per-session gate - see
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
/// site in `bin/serve/hook_entry.rs`'s `hook_once`): a checkout with no project can
/// never file the Report that silences this debt, so there is nothing
/// honest for a `""`-keyed session entry to track.
///
/// CALLED ON EVERY HOOK EVENT of a session inside a project - `SessionStart`,
/// `UserPromptSubmit`, `PreToolUse` and `Stop` alike, a subagent's own
/// events included (`bin/serve/hook_entry.rs`'s `hook_once`, unconditioned by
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
/// The same event also folds onto the PROJECT's clock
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

/// The project clock of a sidecar written by an older build: its largest
/// session accrual since the last evaluation it knows of, so the upgrade
/// never restarts a project's clock at zero.
pub(crate) fn project_clock_from_sessions(entry: &ProjectEvalState) -> SessionWorkState {
    let since = entry.last_evaluation_seen.unwrap_or(i64::MIN);
    let current = entry.sessions.values().filter(|s| s.anchor_unix.is_some_and(|a| a >= since));
    match current.max_by_key(|s| s.accrued_secs) {
        Some(s) => SessionWorkState { stops: 0, ..s.clone() },
        None => SessionWorkState::default(),
    }
}

pub(crate) fn record_event(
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
