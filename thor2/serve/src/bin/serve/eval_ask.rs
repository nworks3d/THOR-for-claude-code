use super::*;

/// What a `Skill` (or `SlashCommand`) call opening the evaluation routine
/// is told, and whether it starts an evaluation. In order:
/// - an evaluation of `project` already open in THIS session: named again,
///   "continue it", with its start note - nothing new is written;
/// - the evaluation is due now (`evaluation_debt` would ask for it at this
///   session's Stop): it starts here, one start record in the log, and the
///   answer is its start note. Never for a subagent: the Stop never asks one;
/// - an evaluation of `project` open in ANOTHER session: where, and since
///   when - nothing starts;
/// - otherwise: none is due - nothing starts.
///
/// A hook run that records nothing (`no_record`) starts nothing either.
pub(crate) fn skill_call_answer(
    store: &mut EventStore,
    db_path: &Path,
    session_id: &str,
    project: &str,
    work: Option<&usefulness::SessionWorkState>,
    payload: &Value,
    no_record: bool,
) -> String {
    if let Some(line) = stale_tool_server_line(session_id, db_path) {
        return not_started_in_a_stale_session(&line);
    }
    if let Some(open) = serve::eval_session::open_evaluation(store, session_id, project) {
        // An open evaluation whose machine pass was cut off is finished here
        // (`start` keeps the open one and only writes its batch record).
        let open = match (open.frozen.decided(), no_record) {
            (false, false) => {
                serve::eval_session::start(db_path, store, session_id, project, "skill").map_or(open, |started| started.start)
            }
            _ => open,
        };
        return serve::eval_session::continue_note(&open, true);
    }
    // Due as the Stop would ask THIS session (the project's clock,
    // ten minutes of the session's own work, no evaluation running
    // elsewhere) - except that opening the routine is the session's own
    // choice, so its first Stop not having come yet does not hold it back.
    let due = !payload_is_from_a_subagent(payload)
        && work.is_some()
        && {
            let now = time::now_unix();
            let state = usefulness::update_eval_debt_state(store, db_path, Some(project), now);
            let timeline = serve::claude_dirs::projects_dir()
                .map(|root| serve::attest::session_timeline(&root, session_id))
                .unwrap_or_default();
            matches!(
                usefulness::stop_decision(store, &state, project, session_id, &usefulness::StopFacts { timeline: &timeline, stop_here: false, first_stop_is_free: false, now_unix: now, cadence: usefulness::cadence_in(db_path) }),
                usefulness::StopDecision::Ask(_)
            )
        };
    if due && !no_record {
        match serve::eval_session::try_start(db_path, store, session_id, project, "skill") {
            Ok(started) => {
                return match started.fresh {
                    true => serve::thor_changes::with_start_note_part(serve::eval_session::start_note(&started.start), store, db_path, project),
                    false => serve::eval_session::continue_note(&started.start, true),
                };
            }
            Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                return serve::eval_session::running_elsewhere_note(&start, idle_minutes);
            }
            Err(serve::eval_session::StartRefused::Store | serve::eval_session::StartRefused::SaidPending) => {}
        }
    }
    let now = time::now_unix();
    if let Some((open, idle)) = usefulness::evaluation_running_elsewhere(store, project, session_id, now) {
        return serve::eval_session::running_elsewhere_note(&open, idle);
    }
    let elsewhere = model::store::open_evaluation_starts_of_project(store, project, now);
    match elsewhere.iter().rev().find(|s| s.frozen.session != session_id) {
        Some(open) => serve::eval_session::continue_note(open, false),
        None => serve::eval_session::not_due_note(project),
    }
}

/// Ask for the WHOLE end-of-session evaluation, or nothing - BLOCKS THE
/// FIRST STOP OF EVERY TURN while the obligation holds (fourth
/// rewrite: the owner does not want to ever have to run an evaluation
/// himself), not merely once per session. The subagent exclusion lives at
/// this function's own call site (above, in `hook_once`'s `Stop` arm); the
/// "once per TURN, not once per session" loop safety this now needs comes
/// from that same `Stop` arm's own `stop_hook_active` handling at its very
/// top, shared with every other debt in this function, never a second copy
/// of it here. This decides only WHETHER the obligation holds right now and
/// what to say, reading the sidecar `update_eval_debt_state` already
/// refreshed moments earlier at that same call site.
///
/// SCOPED TO THIS CHECKOUT AND THIS SESSION, every part of the condition -
/// but, since the fifth rewrite (`usefulness`'s own "evaluation
/// debt" section), through `work: &usefulness::SessionWorkState` handed in
/// by the call site rather than measured here: `usefulness::record_hook_
/// event` already folded this very Stop's own event into it moments
/// earlier, so this function stays a pure translation of "accrued seconds"
/// into "does the debt hold, and what does it say" - no session id, no
/// store read for "how long has this session worked here" (the retired
/// `session_first_served_in_project` is retired; that
/// question no longer has an answer this function computes at all).
/// `usefulness::project_eval_state` reads this exact project's own sidecar
/// facts, and `usefulness::eval_debt_owed` is the one shared predicate
/// `doctor` (`ops::health::judgement_debt_line`, via its time-only half
/// `eval_report_covers`) evaluates against the identical sidecar field, so
/// the two can never disagree about whether the last evaluation still
/// covers this project. `usefulness::judgement_debt_counts`'s own second
/// number is read too, but only for the message's own context - it is no
/// longer part of the condition.
///
/// TWO DIFFERENT MESSAGES, depending on `usefulness::eval_report_covers`: no
/// evaluation covering this project yet names how many times it has been
/// asked and since when, exactly as before the fifth rewrite (
/// renamed this branch's own trigger from "today" to "the last
/// `usefulness::EVAL_REPORT_COVERS_HOURS` hours" - seventh rewrite,
/// `usefulness`'s own "evaluation debt" section); one that still covers (so
/// this is necessarily a REPEAT ask - `eval_debt_owed` itself would have
/// stayed silent otherwise) instead names the hours accrued since that
/// report and the report's own id, and says the evaluation covers only what
/// happened since it plus the state of the work (`eval-command.example.md`'s
/// own new SCOPE clause). Either way
/// `usefulness::record_eval_debt_asked` still runs at the call site, so the
/// ask count `doctor` reports stays accurate even for a repeat ask whose
/// own message does not quote it.
///
/// READ-ONLY: this never writes the sidecar - see `usefulness::
/// update_eval_debt_state`'s own doc comment for why that write happens
/// once, unconditionally, at the call site, before the gate that decides
/// whether this function is even reached. The other half,
/// `usefulness::record_eval_debt_asked`, is likewise only ever called from
/// the call site, and only once this function has already returned `Some`.
///
/// NEVER SPEAKS FOR `current_project: None`, EVEN THOUGH THE CALL SITE
/// ALREADY GUARDS THIS TOO (`hook_once`'s `Stop` arm, `stop_project.is_
/// some`) - a second, independent guard on purpose, not a redundant one:
/// a checkout with no project can never file the Report that would silence
/// this (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`), so asking would
/// have no honest way out regardless of which caller reaches this function.
/// Repeating the check here means that stays true even if some future
/// caller forgets, or bypasses, the call site's own gate.
///
/// The Stop no longer calls this. It decides WHO is asked about
/// WHICH project in `eval_stop_ask` (`usefulness::stop_decision`) and words
/// the ask with `evaluation_ask`. This stays as the unit tests' door to the
/// project half: `work` is the PROJECT's clock, and this session's own
/// minutes are taken to be the same.
#[cfg(test)]
pub(crate) fn evaluation_debt(
    store: &EventStore,
    db_path: &Path,
    current_project: Option<&str>,
    work: &usefulness::SessionWorkState,
) -> Option<String> {
    let project = current_project?;
    let state = usefulness::project_eval_state(db_path, Some(project));
    let by_floor = usefulness::project_due(store, &state, project, work, time::now_unix(), usefulness::cadence_in(db_path))?;
    let clock = usefulness::EvalClock { work: work.clone(), own_minutes: work.accrued_secs / 60, by_floor };
    Some(evaluation_ask(store, db_path, project, &clock, Some(project), "test-session"))
}

/// The text of a main session's Stop held by `reason`, with the evaluation
/// ask riding along (steps 20 and 21): the drift line and the "running
/// elsewhere" line first, then `reason`, then the ask with the start note of
/// the evaluation it starts - when this session owes it now. Every block that
/// holds a first-pass Stop before the ask's own turn (the Response Guard,
/// setup, the capture check, the crowding question) goes through here, so
/// none of them starves the ask, and each Stop asks at most once.
pub(crate) fn with_eval_ask(
    db_path: &Path,
    session_id: &str,
    stop_root: Option<&Path>,
    stop_project: Option<&str>,
    drift_note: Option<&str>,
    no_record: bool,
    reason: String,
) -> String {
    let mut parts: Vec<String> = drift_note.map(str::to_string).into_iter().collect();
    let mut ask: Option<String> = None;
    match stop_eval_decision(db_path, session_id, stop_root, stop_project, drift_note.is_none(), no_record) {
        EvalStop::Ask(text) => ask = Some(text),
        EvalStop::Elsewhere(line) => parts.push(line),
        EvalStop::Quiet => {}
    }
    parts.push(reason);
    parts.extend(ask);
    parts.join("\n\n")
}

/// The reports of `project` on file that do not count, for the top of the
/// ask: the newest first with its reason, then each older
/// dead one, then which report is the last that COUNTS, so a dead report is
/// never taken for a counted one. Empty when every report on file counts.
pub(crate) fn not_counted_words(store: &EventStore, project: &str) -> String {
    const LISTED: usize = 4;
    let (counting, dead) = serve::eval_filing::reports_not_counted(store, project);
    let Some((newest, why)) = dead.first() else { return String::new() };
    let mut out = format!("[THOR] The report '{newest}' is on file but does not count as this project's evaluation: {why}.");
    if dead.len() > 1 {
        let older: Vec<String> =
            dead.iter().skip(1).take(LISTED - 1).map(|(id, why)| format!("'{id}' (on file, did not count: {why})")).collect();
        out.push_str(&format!(" Older ones that do not count either: {}", older.join("; ")));
        match dead.len().saturating_sub(LISTED) {
            0 => out.push('.'),
            more => out.push_str(&format!("; and {more} more.")),
        }
    }
    match counting {
        Some(id) => out.push_str(&format!(" The last report that counts: '{id}'.")),
        None => out.push_str(" No report of this project counts yet."),
    }
    out.push_str(" The evaluation is still owed.\n\n");
    out
}

/// The words of the evaluation ask for `project`, from `clock` (the
/// project's work clock and this session's own minutes). `folder_project` is
/// where the session stands now: when the ask is about ANOTHER project (the
/// ask follows the work, D11), it opens by saying so.
pub(crate) fn evaluation_ask(
    store: &EventStore,
    db_path: &Path,
    project: &str,
    clock: &usefulness::EvalClock,
    folder_project: Option<&str>,
    session_id: &str,
) -> String {
    let current_project = Some(project);
    let work = &clock.work;
    let now = time::now_unix();
    let accrued_minutes = work.accrued_secs / 60;
    let own_minutes = clock.own_minutes;
    let state = usefulness::project_eval_state(db_path, current_project);
    // THE RHYTHM (part G): one evaluation per week per project, daily on Max
    // while rot is found. The ask says which applies, in one plain line.
    let cadence = usefulness::cadence_in(db_path);
    // The two slow readings (what the verdict list will hold, and why the rhythm is daily) are
    // kept while the log has not moved, so a turn held again at the next Stop does not pay for
    // them again (`serve::ask_cache`).
    let open_start = model::store::open_evaluation_start_at(store, session_id, project, now).map(|s| s.id);
    let (owed_words, rot_reason) = serve::ask_cache::readings(
        db_path,
        store,
        project,
        session_id,
        now,
        open_start.as_deref(),
        cadence == usefulness::EvalCadence::WeeklyUnlessRot,
        || verdict_list_words(store, project, session_id),
        || serve::eval_filing::project_rot(store, project),
    );
    serve::trace::point("ask: readings done");
    // THE ASK FOLLOWS THE WORK (D11): named when the folder is elsewhere.
    let elsewhere = match folder_project {
        Some(folder) if folder == project => String::new(),
        Some(folder) => format!(
            "[THOR] This session worked in project '{project}' since its last evaluation; this folder belongs to '{folder}'. \
             The ask below is about '{project}' - moving to another folder does not move it.\n\n"
        ),
        None => format!(
            "[THOR] This session worked in project '{project}' since its last evaluation; this folder belongs to no \
             project. The ask below is about '{project}'.\n\n"
        ),
    };
    // A REPORT ON FILE THAT DOES NOT COUNT: named first, with the
    // validator's reason, so a session that filed one - through an older
    // binary, a script, or a call its transcript does not hold - learns why
    // it is still asked.
    let not_counted = not_counted_words(store, project);
    // Named when the file is actually there to read - the same location
    // `ops::install::seed_eval_command` writes to, resolved the same way
    // (`claude_dirs::eval_command_file`, the one rule). Otherwise this never claims a file exists that does not: the
    // owner may keep his own routine at a path this cannot guess, or may
    // simply not have run `install` since this feature shipped.
    let path = serve::claude_dirs::eval_command_file();
    let ask = match path {
        Some(p) if p.exists() => {
            format!("read '{}' and do what it says. The owner can type /thor-eval to run it.", p.display())
        }
        // The command names this very store (`--db`, F7), so running it never
        // sets up a second, default memory beside the one this hook reads.
        _ => format!(
            "no evaluation routine is installed at `~/.claude/commands/thor-eval.md` - `{}` writes one there (usable as /thor-eval), or the owner runs their own routine.",
            model::store::install_command_for(Some(db_path))
        ),
    };
    // The project's own clock, when it says more than this session's (B8):
    // every session of the project together, parallel minutes counted once.
    let together = match accrued_minutes > own_minutes {
        true => format!(" (the project, every session together: {accrued_minutes} minute(s) since its last evaluation)"),
        false => String::new(),
    };
    // THE WEEKLY FLOOR (D13): said plainly when it alone made this due.
    let floor = match clock.by_floor {
        true => format!(
            " It was active in the last {days} days and has had no valid evaluation in {days} days, so it is due whatever the \
             work clock says (the weekly floor).",
            days = usefulness::EVAL_FLOOR_DAYS
        ),
        false => String::new(),
    };

    let rot = rot_reason.is_some();
    let mode = usefulness::mode_line_why(cadence, rot_reason.as_deref());
    let quiet_days = usefulness::covers_hours(cadence, rot) / 24;
    // How many times this project has already been asked since its last
    // report, and since when - the count and clock this very ask is about to
    // add one more to (`usefulness::record_eval_debt_asked`, called at the
    // call site once this function returns).
    let first_asked = state.first_asked_since_report.unwrap_or(now);
    let asked_count = state.asked_count + 1;
    let since = match state.last_evaluation_report_id.as_deref() {
        Some(report_id) if state.last_evaluation_seen.is_some() => format!(
            "The last evaluation report ('{report_id}') was filed {}.",
            usefulness::days_ago_words(now, state.last_evaluation_seen.unwrap_or(now))
        ),
        _ if state.last_evaluation_seen.is_none() => format!("This project has not had an evaluation yet (project '{project}')."),
        _ => format!("This project has had no evaluation in the last {quiet_days} day(s) (project '{project}')."),
    };
    format!(
        "{elsewhere}{not_counted}[THOR] {since} {mode}{floor} \
         This session has worked here for {own_minutes} minute(s){together}; \
         {owed_words} It has been asked {asked_count} time(s) - the first \
         {} - with no report filed yet. \
         Run the THOR evaluation before you finish: {ask} \
         A turn cannot end until the evaluation report for this project is filed. After that it is quiet for {quiet_days} day(s).",
        usefulness::days_ago_words(now, first_asked)
    )
}
