use super::*;

/// THE EVALUATION OWED INSIDE AN ALREADY-HELD TURN.
/// `None`: this session owes no evaluation report now. Otherwise:
/// - its evaluation is open and its report not filed: hold again, saying to
///   file it now (the writes of this turn were just checked at this Stop),
///   with what is still owed;
/// - its newest evaluation of a project was closed as VOID and none is open:
///   the fresh evaluation the void promised starts now when the project is
///   still due here - or one line says which session runs it, or that none is
///   due;
/// - and never a hold when nothing was done since the last one, or after
///   `REHOLD_MAX` holds in this turn: then one line says it is still owed.
pub(crate) fn evaluation_after_a_hold(db_path: &Path, session_id: &str, payload: &Value) -> Option<Rehold> {
    let store = serve::store_dir::open_existing(db_path).ok()?;
    let now = time::now_unix();
    let mut newest: std::collections::BTreeMap<String, model::store::EvaluationStart> = std::collections::BTreeMap::new();
    for start in model::store::evaluation_starts_of_session(&store, session_id) {
        newest.insert(start.frozen.project.clone(), start);
    }
    let open: Vec<&model::store::EvaluationStart> =
        newest.values().filter(|s| model::store::evaluation_still_open(&store, s, now)).collect();
    let void: Vec<&model::store::EvaluationStart> = newest
        .values()
        .filter(|s| s.frozen.is_void() && now - s.frozen.started_unix <= model::store::EVALUATION_OPEN_HOURS * 3600)
        .collect();
    if open.is_empty() && void.is_empty() {
        return None;
    }
    // A transcript THOR cannot read can never carry a filing that counts.
    if serve::eval_filing::session_drifted(db_path, serve::claude_dirs::projects_dir().as_deref(), session_id) {
        return None;
    }
    // No mark: this turn's first Stop was never seen (a session that started
    // before this build). Nothing proves the session did anything since the
    // hold, so this Stop says so and does not hold; the next turn's first
    // Stop records a mark.
    let mark = read_turn_marks(db_path).remove(session_id);
    let tip = store.log_tip().ok()?;
    let progressed = mark.as_ref().is_some_and(|m| session_did_something_since(&store, session_id, m.at_seq));
    let holds = mark.as_ref().map_or(0, |m| m.holds);
    let may_hold = progressed && holds < REHOLD_MAX;
    let announced = mark.as_ref().map(|m| m.announced.clone()).unwrap_or_default();
    // `announce`: the start whose void notice this answer carries, so no later
    // Stop of the session shows it again.
    let remember = |announce: Option<&str>, holds: u32| {
        let mut announced = announced.clone();
        announced.extend(announce.map(str::to_string));
        let skip = announced.len().saturating_sub(ANNOUNCED_KEEP);
        write_turn_mark(db_path, session_id, TurnMark { at_seq: tip, holds, announced: announced.split_off(skip) });
    };
    let held = |reason: String, announce: Option<&str>| {
        remember(announce, holds + 1);
        Rehold::Hold(reason)
    };
    let quiet = |line: String, announce: Option<&str>| {
        remember(announce, holds);
        Rehold::Say(line)
    };
    if let Some(start) = open.first() {
        let project = &start.frozen.project;
        // A session whose tool server is older than the installed one cannot
        // file a report that counts: no hold for it. Said
        // once per session, like the same line at the first-pass Stop: it used
        // to ride along on every Stop of every held turn.
        if let Some(line) = stale_tool_server_line(session_id, db_path) {
            let key = said_key(&line);
            if announced.contains(&key) {
                return None;
            }
            return Some(quiet(line, Some(&key)));
        }
        if !may_hold {
            return Some(quiet(format!(
                "[THOR] The evaluation of '{project}' ('{}') is still open and its report is not filed. This Stop does not \
                 hold the turn again ({}), so the next turn's first Stop asks for it again - file the report then, with \
                 the THOR tool itself.",
                start.id,
                match (&mark, progressed) {
                    (None, _) => "this turn's first Stop was not seen by this build",
                    (Some(_), true) => "this turn was held for it often enough",
                    (Some(_), false) => "nothing was done since the last hold",
                }
            ), None));
        }
        if !start.frozen.decided() {
            return Some(held(serve::eval_session::resumed_note(&serve::eval_session::with_fired(&store, (*start).clone())), None));
        }
        let owed = (|| -> anyhow::Result<String> {
            let judgement = model::store::evaluation_judgement_owed(&store, start, &[])?;
            let teeth = model::store::evaluation_frozen_batch_owed(&store, start)?;
            let crowded = match model::store::evaluation_outranked_owed(&store, start)?.len() {
                0 => String::new(),
                n => format!(", {n} crowded place(s) still holding more facts than a block shows"),
            };
            let foreign = match model::store::frozen_writes_in_window(&store, start, None)?.foreign_pending.len() {
                0 => String::new(),
                n => format!(", {n} write(s) by another session not checked yet"),
            };
            Ok(format!(
                "{} judgement item(s) without a verdict or a not-judgeable tag, {} rule(s) of the batch and the A4 list{crowded}{foreign}",
                judgement.owed.len(),
                teeth.len()
            ))
        })()
        .unwrap_or_else(|error| format!("what is owed could not be checked: the log cannot be read ({error})"));
        let reread = routine_changed_lines(session_id);
        let report_id = serve::eval_session::free_report_id_now(&store, &start.frozen);
        return Some(held(format!(
            "{reread}[THOR] The evaluation of '{project}' ('{}') is still open and its report is not filed, so this turn is held \
             again. Every verdict and write of this turn was checked at this Stop: file the report NOW, in this turn, \
             with the THOR tool itself - mcp__thor__remember with kind report, project '{project}', tags \
             [\"evaluation-report\"], id {report_id} and your own plain summary as its text. If anything is still \
             owed, the filing names it, one by one; do that and file again. Owed right now: {owed}. Do not tell the owner \
             'next turn': file in this one.",
            start.id
        ), None));
    }
    // The newest evaluation is void: the fresh one its refusal promised.
    let start = void.first()?;
    let shown = announced.contains(&start.id);
    let project = start.frozen.project.clone();
    let why = start.frozen.void.as_ref().map(|v| format!("'{}' was changed at log seq {} ({})", v.id, v.seq, v.door)).unwrap_or_default();
    if !may_hold {
        if shown {
            return None;
        }
        return Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}). This Stop does not hold the turn again, \
             so the next turn's first Stop starts a fresh one when it is still due.",
            start.id
        ), Some(&start.id)));
    }
    let stop_root: Option<PathBuf> =
        payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).or_else(|| std::env::current_dir().ok());
    let stop_project = serve::project::session_project(db_path, session_id, stop_root.as_deref());
    drop(store);
    match stop_eval_decision(db_path, session_id, stop_root.as_deref(), stop_project.as_deref(), true, false) {
        EvalStop::Ask(text) => Some(held(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}), so its report could not count. The \
             fresh evaluation it promised starts now - its start note is below.\n\n{text}",
            start.id
        ), Some(&start.id))),
        _ if shown => None,
        EvalStop::Elsewhere(line) => Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}).\n\n{line}",
            start.id
        ), Some(&start.id))),
        EvalStop::Quiet => Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}), and no fresh evaluation is due here \
             now - no report is owed by this session for it.",
            start.id
        ), Some(&start.id))),
    }
}

/// THE ROUTINE CHANGED SINCE IT WAS READ: one line
/// per routine file the session read before and that changed since
/// (`serve::attest::routine_reread_lines`), each followed by a blank line -
/// empty when there is none, no routine is installed, or no transcript of the
/// session is found.
pub(crate) fn routine_changed_lines(session_id: &str) -> String {
    let Some(command) = serve::claude_dirs::eval_command_file().filter(|p| p.is_file()) else { return String::new() };
    let root = serve::claude_dirs::projects_dir();
    let Some(transcript) = serve::attest::main_transcript_of(None, root.as_deref(), session_id) else { return String::new() };
    serve::attest::routine_reread_lines(&command, &transcript).into_iter().map(|line| format!("{line}\n\n")).collect()
}

/// A Stop that cannot hold again (`stop_hook_active`) frees the session's lease
/// once the evaluation it was claimed for is no longer open: filed, voided or
/// timed out (the evaluation is the only debt that
/// claims one). Reads only: nothing is released while an evaluation of that
/// project is still open in this session.
pub(crate) fn release_lease_when_paid(db_path: &Path, session_id: &str) {
    let leases = serve::holder::leases(db_path);
    let mine: Vec<&String> = leases.iter().filter(|(_, l)| l.session == session_id).map(|(project, _)| project).collect();
    if mine.is_empty() {
        return;
    }
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return };
    let now = time::now_unix();
    if mine.iter().all(|project| model::store::open_evaluation_start_at(&store, session_id, project, now).is_none()) {
        serve::holder::release(db_path, session_id);
    }
}

/// What the Stop decided about the evaluation.
pub(crate) enum EvalStop {
    /// Hold the turn: the ask, with the start note of the evaluation it
    /// starts.
    Ask(String),
    /// Another session runs the evaluation: one line that rides with the
    /// rest of this Stop, no hold.
    Elsewhere(String),
    Quiet,
}

/// THE STOP'S EVALUATION DECISION. Reads this session's own
/// transcript once (`attest::session_timeline`, bounded to each file's
/// tail), then walks every project the session worked in
/// (`usefulness::projects_of_session`: the folder's own project first),
/// refreshing each project's facts from the log (`update_eval_debt_state`,
/// the one place a valid evaluation resets a clock) and asking
/// `usefulness::stop_decision` whether THIS session is the one to ask. The
/// first project that says so is asked about - one ask per turn - and its
/// evaluation starts in the log; a project whose evaluation runs in another
/// session gives the one line instead. `may_ask` is false while the
/// session's transcript is in a shape THOR cannot read: the facts are
/// still refreshed, nothing is asked.
/// Where a Stop stands: the project it was counted in (the folder's, else
/// the session's last - `project::session_project`) and the folder's own
/// project, if any.
pub(crate) struct EvalStopAt<'a> {
    pub(crate) project: Option<&'a str>,
    pub(crate) folder: Option<&'a str>,
}

/// The Stop's evaluation decision for a main session (`eval_stop_ask`), with
/// the store opened here: `stop_root` is the Stop's folder, `stop_project`
/// the project it was counted in. Asked from two places - the Response
/// Guard's block, which the ask rides with, and the Stop's own
/// turn when the guard had no block - and never twice in one Stop.
pub(crate) fn stop_eval_decision(
    db_path: &Path,
    session_id: &str,
    stop_root: Option<&Path>,
    stop_project: Option<&str>,
    may_ask: bool,
    no_record: bool,
) -> EvalStop {
    // A read-only copy cannot start an evaluation on its own log or file one
    // there. In a session that has the replica connector's tools, its weekly
    // check goes through the connector's queue and the main machine counts it
    // from the copy's attestation, which travels through the same tool
    // (`serve::copy_eval`); in any other session the weekly check stays on the
    // main machine and nothing is held here.
    if serve::store_dir::is_copy(db_path) {
        return copy_eval_stop(db_path, session_id, stop_project, may_ask);
    }
    let Ok(mut store) = serve::store_dir::open_existing(db_path) else { return EvalStop::Quiet };
    // The folder's own answer, for the words only: when the ask is about
    // another project, it says where the session stands.
    let folder_own = stop_root.and_then(project::resolve_project);
    let at = EvalStopAt { project: stop_project, folder: folder_own.as_deref() };
    eval_stop_ask(&mut store, db_path, session_id, at, time::now_unix(), may_ask, no_record)
}

/// The weekly check of a read-only copy at a Stop (`serve::copy_eval::copy_stop`)
/// as the Stop's evaluation decision: an ask holds the turn, a line rides along
/// without holding, and a session with no sign of the connector holds nothing.
pub(crate) fn copy_eval_stop(db_path: &Path, session_id: &str, stop_project: Option<&str>, may_ask: bool) -> EvalStop {
    let root = serve::claude_dirs::projects_dir();
    let stop = serve::copy_eval::copy_stop(
        db_path,
        session_id,
        stop_project,
        root.as_deref(),
        time::now_unix(),
        may_ask,
    );
    match stop {
        serve::copy_eval::CopyStop::Ask(text) => EvalStop::Ask(text),
        serve::copy_eval::CopyStop::Say(line) => EvalStop::Elsewhere(line),
        serve::copy_eval::CopyStop::Quiet => EvalStop::Quiet,
    }
}

pub(crate) fn eval_stop_ask(
    store: &mut EventStore,
    db_path: &Path,
    session_id: &str,
    at: EvalStopAt,
    now: i64,
    may_ask: bool,
    no_record: bool,
) -> EvalStop {
    let folder_project = at.project;
    let debt = usefulness::read_eval_debt_state(db_path);
    // Only work after the oldest evaluation of these projects is counted, so a helper's file
    // that was finished before it is not opened (`attest::session_timeline_since`).
    let since = usefulness::timeline_floor(&debt, session_id, folder_project);
    let timeline = serve::claude_dirs::projects_dir()
        .map(|root| serve::attest::session_timeline_since(&root, session_id, since))
        .unwrap_or_default();
    let candidates = usefulness::projects_of_session(&debt, session_id, folder_project, &serve::attest::projects_in(&timeline));
    serve::trace::point("ask: timeline and candidates");
    let mut elsewhere: Option<String> = None;
    for project in candidates {
        let state = usefulness::update_eval_debt_state(store, db_path, Some(&project), now);
        serve::trace::point("ask: debt state updated");
        if !may_ask {
            continue;
        }
        let stop_here = folder_project == Some(project.as_str());
        match usefulness::stop_decision(store, &state, &project, session_id, &usefulness::StopFacts { timeline: &timeline, stop_here, first_stop_is_free: true, now_unix: now, cadence: usefulness::cadence_in(db_path) }) {
            usefulness::StopDecision::Ask(clock) => {
                serve::trace::point("ask: decided due");
                // A NEW ASK WAITS WHILE THE FIRST TURN ONLY READS: a session that typed one
                // prompt and has done nothing but read files is still taking in what it was
                // handed, often a long routine. The ask comes at the next Stop. An evaluation
                // this session already opened is never deferred.
                let open = model::store::open_evaluation_start_at(store, session_id, &project, now).is_some();
                if !open && serve::claude_dirs::projects_dir().is_some_and(|root| serve::attest::first_turn_only_read(&root, session_id)) {
                    continue;
                }
                // A REPORT THIS SESSION FILED WAS REFUSED AS VERSION SKEW and the session has not
                // been restarted since: its tool server is still the old build, so a fresh
                // evaluation would end in a second dead report and the hold would leave no other
                // way out. One plain line, no hold. The same for a session that started before
                // the installed tool server was replaced: no dead report is needed first, and no
                // ask is made.
                // Said once per report (or install) and session, then quiet
                // until the line changes.
                if let Some(line) = stale_tool_server_line(session_id, db_path) {
                    elsewhere = elsewhere.or_else(|| said_once(db_path, session_id, line));
                    continue;
                }
                let root = serve::claude_dirs::projects_dir();
                if let Some(line) = serve::eval_filing::skew_awaiting_restart(store, &project, session_id, root.as_deref()) {
                    elsewhere = elsewhere.or_else(|| said_once(db_path, session_id, line));
                    continue;
                }
                // ONE HOLDER PER PROJECT: a session that is not the
                // project's holder is not asked while the holder is active -
                // one line names it instead.
                if let serve::holder::Holder::Other { session, idle_minutes, why } =
                    serve::holder::holder_of(store, db_path, &project, session_id, now)
                {
                    elsewhere.get_or_insert_with(|| serve::holder::holder_line(&project, &session, idle_minutes, why));
                    continue;
                }
                // THE START IS NOT THIS STOP'S WORK. The ask's readings, the start record and the pass over
                // the old rules cost seconds (over thirty on a cold log), and a Stop holds the reply
                // while it works. A due evaluation that is not open yet is handed whole to a program of
                // its own (`serve::eval_worker`); this Stop holds the turn with one line and the next
                // one shows the finished note. A probe starts nothing, so it keeps the old path.
                if !open && !no_record && !diagnose_run() {
                    match serve::eval_worker::prepare_for_ask(db_path, session_id, &project) {
                        serve::eval_worker::Handover::Preparing(line) => return EvalStop::Ask(line),
                        serve::eval_worker::Handover::Elsewhere(line) => {
                            elsewhere.get_or_insert(line);
                            continue;
                        }
                        serve::eval_worker::Handover::Inline => {}
                    }
                }
                let tip_before_ask = store.cache_fingerprint().ok();
                serve::trace::point("ask: before the ask text");
                let reason = evaluation_ask(store, db_path, &project, &clock, at.folder, session_id);
                serve::trace::point("ask: the ask text was built");
                usefulness::record_eval_debt_asked(db_path, Some(&project), now);
                // The ask is where this evaluation starts: one start record
                // in the log freezes the three lists its report is held to,
                // and the note naming them rides with the ask
                // (`serve::eval_session`). A later turn's ask finds it open
                // and keeps it.
                let started = match no_record {
                    true => None,
                    false => match serve::eval_session::try_start(db_path, store, session_id, &project, "stop-ask") {
                        Ok(started) => {
                            // NOTHING ON ANY LIST: THOR settles it itself, no
                            // ask and no held turn - one plain line instead.
                            if serve::eval_filing::settle_empty_evaluation(store, &started.start).is_some() {
                                usefulness::update_eval_debt_state(store, db_path, Some(&project), now);
                                elsewhere.get_or_insert_with(|| {
                                    format!(
                                        "[THOR] The evaluation of '{project}' had nothing on any list, so THOR filed its report itself. \
                                         Nothing is needed from you."
                                    )
                                });
                                continue;
                            }
                            Some(started)
                        }
                        // Another session started it between the decision and
                        // this start: one line, no hold.
                        Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                            elsewhere.get_or_insert_with(|| serve::eval_session::running_elsewhere_note(&start, idle_minutes));
                            continue;
                        }
                        // Reading what the owner said is not finished: no
                        // start and no hold at this Stop; the next goes on.
                        Err(serve::eval_session::StartRefused::SaidPending) => {
                            elsewhere.get_or_insert_with(|| {
                                format!(
                                    "[THOR] The evaluation of '{project}' is still reading what you typed; it goes on at the next \
                                     turn end and then starts. Nothing is needed from you."
                                )
                            });
                            continue;
                        }
                        Err(serve::eval_session::StartRefused::Store) => None,
                    },
                };
                // The start wrote its own records: the ask's slow readings stay valid for the
                // next Stop of this held turn (`serve::ask_cache`).
                if let Some(started) = &started {
                    serve::ask_cache::carry_over(db_path, &project, session_id, now, tip_before_ask, &started.start.id);
                }
                if !no_record {
                    serve::holder::claim(db_path, &project, session_id, now);
                }
                // FROM THE SECOND HOLD OF THE SAME OPEN EVALUATION ON, a short form: the whole ask
                // (5 to 6 kB) was repeated at every turn until a report counted. The turn is held
                // all the same; the short text says what is still owed and how to print the rest.
                if let Some(open) = started.as_ref().filter(|s| !s.fresh && state.asked_count >= 1) {
                    let command = serve::eval_session::EVAL_COMMAND_NAME;
                    let since = usefulness::days_ago_words(now, state.first_asked_since_report.unwrap_or(now));
                    return EvalStop::Ask(serve::eval_session::short_ask(store, &open.start, state.asked_count + 1, &since, command));
                }
                // An older BUILD whose reports still count: said once, as information, with the ask.
                // It is looked up only here: `said_once` records the line as said, so a Stop that
                // returns earlier (a hold on the worker, a short ask) must not have consumed it.
                let build_info = tool_server_info_line(session_id, db_path)
                    .and_then(|line| said_once(db_path, session_id, line))
                    .map(|line| format!("{line}\n\n"))
                    .unwrap_or_default();
                let reason = format!("{build_info}{}{reason}", routine_changed_lines(session_id));
                return EvalStop::Ask(match started {
                    Some(started) => {
                        serve::trace::point("ask: before the start note");
                        let ask = serve::eval_session::ask_with_note(&reason, &started.start);
                        serve::trace::point("ask: the start note was rendered");
                        serve::thor_changes::with_start_note_part(ask, store, db_path, &project)
                    }
                    None => reason,
                });
            }
            usefulness::StopDecision::Elsewhere(start, idle_minutes) => {
                elsewhere.get_or_insert_with(|| serve::eval_session::running_elsewhere_note(&start, idle_minutes));
            }
            usefulness::StopDecision::Quiet(_) => {}
        }
    }
    elsewhere.map_or(EvalStop::Quiet, EvalStop::Elsewhere)
}
