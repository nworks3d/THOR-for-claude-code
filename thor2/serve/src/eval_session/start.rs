use super::*;

/// The open evaluation `session_id` runs for `project`, read from the log -
/// with where each judgement item fired filled in at read time when the start
/// record carries none (`with_fired`).
pub fn open_evaluation(store: &EventStore, session_id: &str, project: &str) -> Option<EvaluationStart> {
    model::store::open_evaluation_start(store, session_id, project).map(|start| {
        let mut start = with_fired(store, start);
        fill_prompt_excerpts(store, &mut start);
        start
    })
}

/// READ-TIME FALLBACK FOR WHERE IT FIRED: a
/// start record written by a build carries no frozen places
/// (`Frozen::fired`), and its note said "where it fired was not recorded" for
/// every item although the log held each firing. Such a start gets the places
/// computed now, from the log, exactly as a start freezes them: the evaluating
/// session's firings at or before N, one place per item for a long list. A
/// start that froze its places, or holds no judgement list, is returned as it
/// is. Nothing is written. A log that cannot be read leaves the places
/// out: the start note then says where it fired was not recorded, and every list that decides
/// something is read with a `Result`.
pub fn with_fired(store: &EventStore, start: EvaluationStart) -> EvaluationStart {
    if !start.frozen.fired.is_empty() || start.frozen.judgement.is_empty() {
        return start;
    }
    let mut start = start;
    let mut fired =
        model::store::session_firings(store, &start.frozen.session, &start.frozen.judgement, start.frozen.started_seq)
            .unwrap_or_default();
    if start.frozen.judgement.len() > model::store::FIRED_FULL_LIST_MAX {
        fired.values_mut().for_each(|f| f.triggers.truncate(1));
    }
    start.frozen.fired = fired;
    start
}

/// Whether `start` is still the evaluation running: not older than
/// `model::store::EVALUATION_OPEN_HOURS`, and its own report - one filed for
/// its project by its own session after it started - not on the log yet.
pub fn still_open(store: &EventStore, start: &EvaluationStart) -> bool {
    model::store::evaluation_still_open(store, start, crate::time::now_unix())
}

/// What `start` gave back: the evaluation running now, and whether this call
/// wrote its start record (`fresh`) or found it already open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub start: EvaluationStart,
    pub fresh: bool,
}

/// How long THOR's machine pass may run inside one hook call, in seconds.
/// Claude Code kills a command hook at its timeout (600 s), with nothing the
/// hook would have said arriving, so the pass stops itself well before that and
/// leaves what it did not reach for the next start.
pub const MACHINE_PASS_BOX_SECS: u64 = 20;

/// THE HARD LIMIT of one evaluation start, in seconds: from the call to its answer, the said window,
/// the start record, the machine pass and the sweep together. A Stop or a tool call that starts an
/// evaluation must not hold the reply longer than this. What did not fit is left for the next Stop
/// or call: the start record stays on the log with no batch (`resume` goes on from there), and the
/// note says THOR is still deciding.
pub const START_BOX_SECS: u64 = 15;

/// The environment variable that sets `START_BOX_SECS`, in whole seconds between 1 and
/// `START_BOX_MAX_SECS`.
pub const START_BOX_ENV: &str = "THOR_START_BOX_SECS";

/// The most `START_BOX_ENV` can set the hard limit of one start to.
pub const START_BOX_MAX_SECS: u64 = 100;

/// What the sweep may keep of the start box: the rule pass stops this many seconds before the
/// hard limit, so the sweep has a share (it only ever continues where an earlier one stopped).
pub(crate) const SWEEP_RESERVE_SECS: u64 = 3;

/// The hard limit of one start.
pub fn start_box() -> Duration {
    let secs = std::env::var(START_BOX_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(START_BOX_SECS, |s| s.clamp(1, START_BOX_MAX_SECS));
    Duration::from_secs(secs)
}

thread_local! {
    /// Where the start this thread runs must be finished, when it has a hard limit.
    pub(crate) static HARD_END: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// Set by the caller of a bounded pass when it stopped waiting (`decide_by`): `true` means
    /// nobody shows this pass's start note any more, so its batch record is not written.
    pub(crate) static GIVEN_UP: std::cell::RefCell<Option<std::sync::Arc<std::sync::Mutex<bool>>>> = const { std::cell::RefCell::new(None) };
}

/// A test's hold on the pass thread of `decide_by`: the thread waits for the first channel before
/// it starts, and sends on the second when it has finished, so a test settles what the thread did
/// without sleeping and without racing it.
#[cfg(test)]
pub(crate) type PassGate = (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>);

#[cfg(test)]
thread_local! {
    /// The gate the next `decide_by` of this thread hands to its pass thread (it takes it).
    pub(crate) static PASS_GATE: std::cell::RefCell<Option<PassGate>> = const { std::cell::RefCell::new(None) };
}

/// The most the time box can be set to: one third of the measured hook
/// timeout (600 s).
pub const MACHINE_PASS_BOX_MAX_SECS: u64 = 200;

/// The environment variable that sets the time box, in whole seconds, between
/// 1 and `MACHINE_PASS_BOX_MAX_SECS`. A smaller box only moves rules to a
/// later start; it never settles or waives one.
pub const MACHINE_PASS_BOX_ENV: &str = "THOR_MACHINE_PASS_SECS";

/// The time box of one machine pass: `MACHINE_PASS_BOX_ENV` when it holds a
/// whole number of seconds (clamped to 1..=`MACHINE_PASS_BOX_MAX_SECS`), else
/// `MACHINE_PASS_BOX_SECS`.
pub fn pass_box() -> Duration {
    let secs = std::env::var(MACHINE_PASS_BOX_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(MACHINE_PASS_BOX_SECS, |s| s.clamp(1, MACHINE_PASS_BOX_MAX_SECS));
    Duration::from_secs(secs)
}

pub(crate) fn eval_machine() -> SystemActor {
    SystemActor::new(model::store::EVAL_MACHINE_ACTOR)
}

pub(crate) fn teeth_eval() -> SystemActor {
    SystemActor::new(model::store::TEETH_EVAL_ACTOR)
}

/// Start an evaluation of `project` for `session_id` - or, when one is
/// already open, keep that one untouched: a second start signal never moves
/// the start and never grows its lists.
///
/// A fresh start is two writes (see this module's doc comment): the start
/// record, then - after THOR's machine pass, inside `pass_box()` - the batch
/// record. An open evaluation whose batch record is still missing (the hook
/// that started it was cut off) gets its pass finished here first. `None`
/// only when the log cannot be read or written (a hook run that holds the
/// store read-only included).
pub fn start(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Option<Started> {
    try_start(db, store, session_id, project, started_by).ok()
}

/// Why a start signal started nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartRefused {
    /// ONE EVALUATION PER PROJECT: another session runs this project's
    /// evaluation and showed activity on the log within
    /// `model::store::EVALUATION_IDLE_MINUTES` - its start, and how many
    /// minutes it has been quiet.
    RunningElsewhere { start: Box<EvaluationStart>, idle_minutes: i64 },
    /// The log could not be read or written (a hook run that holds the store
    /// read-only included).
    Store,
    /// Reading the owner's messages for the evaluation took longer than one
    /// Stop may spend; the progress is saved and nothing was started or
    /// changed. The next start goes on from there.
    SaidPending,
}

/// `start`, saying why it started nothing (`StartRefused`).
pub fn try_start(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Result<Started, StartRefused> {
    let end = Instant::now() + start_box();
    let began = try_begin_until(db, store, session_id, project, started_by, crate::claude_dirs::projects_dir().as_deref(), Some(end))?;
    crate::trace::point("start: the start record is on the log");
    let decided = decide_by(store, began.start, end);
    crate::trace::point("start: the decide pass answered");
    Ok(Started { start: with_fired(store, decided), fresh: began.fresh })
}

/// The FIRST of a start's two writes: the start record, with the judgement
/// list and the open points and no batch - or the evaluation already open,
/// untouched. `start` is `begin` followed by `decide`.
pub fn begin(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Option<Started> {
    try_begin(db, store, session_id, project, started_by).ok()
}

/// What the session is told when its start signal met another session's
/// evaluation of the same project (`StartRefused::RunningElsewhere`).
pub fn running_elsewhere_note(start: &EvaluationStart, idle_minutes: i64) -> String {
    format!(
        "[THOR] the evaluation of {} is running in session {}, {idle_minutes} minute(s) since its last activity (started \
         {}, THOR's record '{}') - one project runs one evaluation at a time, so nothing was started here and this \
         session owes no report for it. If that session stays quiet for {} minutes, the next ask here takes the \
         evaluation over.",
        start.frozen.project,
        start.frozen.session,
        crate::time::iso8601_from_unix(start.frozen.started_unix),
        start.id,
        model::store::EVALUATION_IDLE_MINUTES
    )
}

/// `begin`, saying why it started nothing. ONE EVALUATION PER PROJECT: another session's open evaluation of `project` refuses the start
/// while that session showed activity within
/// `model::store::EVALUATION_IDLE_MINUTES`, and is closed as SUPERSEDED once
/// it has been quiet longer - never voided: its verdicts and edits stay.
pub fn try_begin(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Result<Started, StartRefused> {
    try_begin_in(db, store, session_id, project, started_by, crate::claude_dirs::projects_dir().as_deref())
}

/// `try_begin`, reading the owner's messages (`crate::said`) from the session
/// transcripts under `transcripts` instead of the real folder.
pub fn try_begin_in(
    db: &Path,
    store: &mut EventStore,
    session_id: &str,
    project: &str,
    started_by: &str,
    transcripts: Option<&Path>,
) -> Result<Started, StartRefused> {
    try_begin_until(db, store, session_id, project, started_by, transcripts, None)
}

/// `try_begin_in`, finished by `end` when one is given: the owner's messages are read for no
/// longer than what is left of it.
pub fn try_begin_until(
    db: &Path,
    store: &mut EventStore,
    session_id: &str,
    project: &str,
    started_by: &str,
    transcripts: Option<&Path>,
    end: Option<Instant>,
) -> Result<Started, StartRefused> {
    retire_handover_sidecar(db);
    // The start record is filed under the spelling the memory already has for
    // this project (case, spaces and hyphens do not make a second one), the
    // same resolution the tool server uses - judged from the items an
    // assistant can move, so THOR's own records never keep a second spelling
    // alive. A caller that took its name from an older sidecar gets it here.
    let respelled = model::checkout::existing_scope_for(&model::store::movable_scope_counts(store), project);
    let asked = project;
    let project = respelled.as_deref().unwrap_or(project);
    // An evaluation this session already opened under the name as asked is
    // still its own.
    if let Some(open) = open_evaluation(store, session_id, project).or_else(|| open_evaluation(store, session_id, asked)) {
        return Ok(Started { start: open, fresh: false });
    }
    let now = crate::time::now_unix();
    let others: Vec<EvaluationStart> = model::store::open_evaluation_starts_of_project(store, project, now)
        .into_iter()
        .filter(|s| s.frozen.session != session_id)
        .collect();
    for other in &others {
        let idle = crate::usefulness::session_idle_minutes(store, &other.frozen.session, now, model::store::EVALUATION_IDLE_MINUTES);
        if let Some(idle_minutes) = idle {
            return Err(StartRefused::RunningElsewhere { start: Box::new(other.clone()), idle_minutes });
        }
    }
    // The owner's messages are read before anything is written, under a time
    // box: when it runs out nothing is superseded or started, and the next
    // start goes on from the saved progress.
    let said = match end {
        Some(end) => crate::said::freeze_within(db, transcripts, project, now, end.saturating_duration_since(Instant::now())),
        None => crate::said::freeze(db, transcripts, project, now),
    }
    .map_err(|_| StartRefused::SaidPending)?;
    crate::trace::point("start: the owner's messages were frozen");
    for other in &others {
        let idle_minutes = crate::usefulness::session_idle_minutes(
            store,
            &other.frozen.session,
            now,
            model::store::EVALUATION_OPEN_HOURS * 60,
        );
        let at_seq = store.log_tip().map_err(|_| StartRefused::Store)?;
        let superseded = model::store::FrozenSuperseded { by_session: session_id.to_string(), at_seq, idle_minutes };
        // A record that cannot be written leaves the other one open: no fresh
        // start beside it.
        if model::store::record_evaluation_superseded(store, eval_machine(), other, &superseded).is_err() {
            return Err(StartRefused::Store);
        }
    }
    let mut frozen = model::store::frozen_now(store, session_id, project, started_by, now).ok_or(StartRefused::Store)?;
    crate::trace::point("start: the lists were frozen");
    frozen.report_id = model::store::free_evaluation_report_id(store, project, &start_date(&frozen));
    frozen.said = said;
    let id = model::store::evaluation_start_id(project, frozen.started_seq);
    let item = Item {
        id: id.clone(),
        kind: Kind::Report,
        text: render_start_note(&id, &frozen),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    match model::store::record_evaluation_start(store, eval_machine(), &item, &frozen) {
        Ok(mut start) => {
            fill_prompt_excerpts(store, &mut start);
            Ok(Started { start, fresh: true })
        }
        // Raced by another start for the same position: read the one that
        // landed.
        Err(_) => open_evaluation(store, session_id, project).map(|start| Started { start, fresh: false }).ok_or(StartRefused::Store),
    }
}

/// The SECOND of a start's two writes: run THOR's machine pass for `start`
/// inside `time_box`, then write the batch record. A start that already
/// holds its batch is returned as it is. When the batch record cannot be
/// written (another hook run wrote it meanwhile, or the store is read-only)
/// the record on the log is read back; failing that, `start` comes back
/// undecided and the next Stop tries again.
pub fn decide(store: &mut EventStore, start: EvaluationStart, time_box: Duration) -> EvaluationStart {
    let deadline = Instant::now() + time_box;
    decide_until(store, start, time_box.as_secs(), &mut |_| Instant::now() >= deadline)
}

/// `decide`, finished by `end` whatever a single rule costs. The rules are tried until
/// `SWEEP_RESERVE_SECS` before `end` (and never past the pass's own time box), the sweep gets what
/// is left, and the whole pass runs on a thread of its own with a connection of its own: when `end`
/// comes first the start comes back as it was (no batch), the thread is left to the end of the
/// process, and the next Stop or call goes on from the saved verdicts (`resume`). Every verdict is
/// one write, so nothing is half done.
pub fn decide_by(store: &mut EventStore, start: EvaluationStart, end: Instant) -> EvaluationStart {
    #[cfg(test)]
    let pass_gate = PASS_GATE.with(|g| g.borrow_mut().take());
    let Some(db) = store.path().filter(|_| !start.frozen.decided()) else { return start };
    let (session, project) = (start.frozen.session.clone(), start.frozen.project.clone());
    // A worker is already deciding this evaluation: repeating the pass here would only cost the
    // Stop its box again. The start is as it was; the Stop after the worker finished shows it.
    if crate::eval_worker::alive(&db, &session, &project) {
        return open_evaluation(store, &session, &project).filter(|s| s.frozen.decided()).unwrap_or(start);
    }
    let kept = start.clone();
    let given_up = std::sync::Arc::new(std::sync::Mutex::new(false));
    let gate = given_up.clone();
    let work = move |own: &mut EventStore, start: EvaluationStart| {
        #[cfg(test)]
        if let Some((release, _)) = &pass_gate {
            let _ = release.recv();
        }
        GIVEN_UP.with(|g| *g.borrow_mut() = Some(gate));
        let decided = decide_until_end(own, start, end);
        #[cfg(test)]
        if let Some((_, finished)) = &pass_gate {
            let _ = finished.send(());
        }
        decided
    };
    match run_bounded(&db, start, end, work) {
        // The thread wrote through its own connection: read the record back on this one.
        Some(decided) => open_evaluation(store, &session, &project).filter(|s| s.frozen.decided()).unwrap_or(decided),
        // A pass that finishes after this point would write a batch record whose note nobody is
        // shown (the session would be held on "still deciding" and never see the
        // decided lists). It writes nothing, and the next Stop finishes it from the saved
        // verdicts and shows the note. A record that landed before the flag was set is read back.
        None => {
            *given_up.lock().unwrap_or_else(|e| e.into_inner()) = true;
            // The thread dies with this program, so what it did not finish goes to a program
            // that outlives the Stop.
            crate::eval_worker::hand_over(&db, &session, &project);
            open_evaluation(store, &session, &project).filter(|s| s.frozen.decided()).unwrap_or(kept)
        }
    }
}

/// `decide`, with the rule loop and the sweep held to `end`.
pub(crate) fn decide_until_end(store: &mut EventStore, start: EvaluationStart, end: Instant) -> EvaluationStart {
    decide_until_end_within(store, start, end, pass_box())
}

/// `decide_until_end`, with the rule loop kept to `loop_box` (and to the sweep reserve before
/// `end`): a Stop uses the pass box, the worker that finishes a pass a Stop gave up
/// (`eval_worker`) a longer one.
pub(crate) fn decide_until_end_within(store: &mut EventStore, start: EvaluationStart, end: Instant, loop_box: Duration) -> EvaluationStart {
    HARD_END.with(|c| c.set(Some(end)));
    let loop_end = end.checked_sub(Duration::from_secs(SWEEP_RESERVE_SECS)).unwrap_or(end);
    let pass_end = loop_end.min(Instant::now() + loop_box);
    let decided = decide_until(store, start, loop_box.as_secs(), &mut |_| Instant::now() >= pass_end);
    HARD_END.with(|c| c.set(None));
    decided
}

/// Run `work` on a thread of its own with a connection of its own to `db`, waiting until `end`.
/// `None` when it did not answer in time, or the connection could not be opened.
pub(crate) fn run_bounded<F>(db: &Path, start: EvaluationStart, end: Instant, work: F) -> Option<EvaluationStart>
where
    F: FnOnce(&mut EventStore, EvaluationStart) -> EvaluationStart + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    let path = db.to_path_buf();
    std::thread::spawn(move || {
        let Ok(mut own) = EventStore::open_existing(&path) else { return };
        let _ = tx.send(work(&mut own, start));
    });
    rx.recv_timeout(end.saturating_duration_since(Instant::now())).ok()
}

/// `decide`, with the point where the pass stops given as a question: `stop`
/// is asked before each old rule, with the number of rules tried so far in
/// this pass, and the pass ends at the first `true`. `decide` asks the clock;
/// a test asks a count, which the clock cannot give it.
pub fn decide_until(
    store: &mut EventStore,
    start: EvaluationStart,
    box_secs: u64,
    stop: &mut dyn FnMut(usize) -> bool,
) -> EvaluationStart {
    if start.frozen.decided() {
        return start;
    }
    let project = start.frozen.project.clone();
    let passed = match machine_pass_until(store, &project, &start, box_secs, stop) {
        Ok(passed) => passed,
        // The log cannot be read: the start stays undecided, so a filing is refused as "still deciding"
        // and the next Stop runs the pass again.
        Err(error) => {
            crate::trace::point(&format!("pass: the log cannot be read ({error})"));
            return start;
        }
    };
    let mut frozen = start.frozen.clone();
    // The text stored on the log never carries the owner's words.
    frozen.fired.values_mut().for_each(|f| f.excerpts.clear());
    frozen.batch = Some(passed.batch.clone());
    frozen.batch_later = passed.batch_later;
    frozen.a4_list = Some(passed.a4_list.clone());
    frozen.machine = Some(passed.machine.clone());
    let text = render_start_note(&start.id, &frozen);
    // Held across the write, so the caller of a bounded pass either reads this record back or
    // stops it before it is written (`decide_by`).
    let gate = GIVEN_UP.with(|g| g.borrow().clone());
    let given_up = gate.as_ref().map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
    if given_up.as_ref().is_some_and(|flag| **flag) {
        return start;
    }
    match model::store::record_evaluation_batch(
        store,
        eval_machine(),
        &start,
        &text,
        passed.batch,
        passed.batch_later,
        passed.a4_list,
        passed.machine,
    ) {
        Ok(mut decided) => {
            fill_prompt_excerpts(store, &mut decided);
            decided
        }
        Err(_) => open_evaluation(store, &start.frozen.session, &project).unwrap_or(start),
    }
}

/// Finish the machine pass of every evaluation `session_id` has open whose
/// batch record is still missing - the hook that started it was killed
/// between its two writes. Called at the session's Stop before anything
/// else. Returns the evaluations it decided now.
pub fn resume(store: &mut EventStore, session_id: &str) -> Vec<EvaluationStart> {
    let now = crate::time::now_unix();
    let mut newest: HashMap<String, EvaluationStart> = HashMap::new();
    for start in model::store::evaluation_starts_of_session(store, session_id) {
        newest.insert(start.frozen.project.clone(), start);
    }
    let mut pending: Vec<EvaluationStart> = newest
        .into_values()
        .filter(|s| !s.frozen.decided() && model::store::evaluation_still_open(store, s, now))
        .collect();
    pending.sort_by_key(|s| s.seq);
    let decided: Vec<EvaluationStart> =
        pending.into_iter().map(|start| decide_by(store, start, Instant::now() + start_box())).filter(|s| s.frozen.decided()).collect();
    decided.into_iter().map(|s| with_fired(store, s)).collect()
}

/// What the session is told when its Stop finished a machine pass that an
/// earlier hook run was cut off in: the start note, now with its lists.
/// A start this Stop could not finish either gets the same note, saying so.
pub fn resumed_note(start: &EvaluationStart) -> String {
    let project = &start.frozen.project;
    let line = match start.frozen.decided() {
        true => format!(
            "[THOR] THOR finished deciding the old rules of '{project}' - the hook that started this evaluation was cut \
             off before it could. What is yours to do is listed now.\n\n"
        ),
        false => format!(
            "[THOR] THOR is still deciding the old rules of '{project}' - this Stop ran out of time too, and what it \
             decided so far is saved. Do what the note below already lists, then end this turn once more: the next \
             Stop lists the rest.\n\n"
        ),
    };
    format!("{line}{}", start_note_after(start, line.len()))
}
