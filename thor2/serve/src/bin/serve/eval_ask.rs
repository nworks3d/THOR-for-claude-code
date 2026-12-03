use super::*;
use serve::eval_session::{ASK_BEFORE_FINISH, ASK_TURN_CANNOT_END};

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
    // THE RHYTHM: one evaluation per week per project, daily on Max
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
    // THE ASK FOLLOWS THE WORK: named when the folder is elsewhere.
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
    // The project's own clock, when it says more than this session's:
    // every session of the project together, parallel minutes counted once.
    let together = match accrued_minutes > own_minutes {
        true => format!(" (the project, every session together: {accrued_minutes} minute(s) since its last evaluation)"),
        false => String::new(),
    };
    // THE WEEKLY FLOOR: said plainly when it alone made this due.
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
         Run the THOR evaluation {ASK_BEFORE_FINISH}{ask} \
         {ASK_TURN_CANNOT_END} until the evaluation report for this project is filed. After that it is quiet for {quiet_days} day(s).",
        usefulness::days_ago_words(now, first_asked)
    )
}
