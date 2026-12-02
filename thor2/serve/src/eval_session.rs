//! Where an evaluation starts: in the log, with the lists its report is held
//! to frozen inside the start record,
//! and with THOR deciding the project's old rules itself before anything is
//! asked of the session.
//!
//! WHY THE LOG AND NOT A SIDECAR. the hook handed the start
//! over to the tool server in a small file beside the store
//! (`evaluation-sessions.json`). Any local process could write that file:
//! editing it moved the start, emptied the list, or tied a filing to a
//! session that never ran the evaluation. Now the start is ONE event on the
//! log, written by THOR's own `eval-machine` (a reserved actor, on a reserved
//! id - `model::store::record_evaluation_start`), and every reader - the
//! filing gate in the tool server, the hook's own messages - reads it back
//! from the log (`model::store::open_evaluation_start`). The old sidecar is
//! deleted on the first Stop of this build and never read again.
//!
//! WHAT STARTS ONE. Three signals, all in the hook (`bin/serve.rs`):
//! - the Stop hook asking for the evaluation;
//! - the owner typing the routine's command as the first word of a prompt
//!   (`/t-eval` or `/thor-eval`, or a name listed in `extra_names_path`) -
//!   always, whether or not the evaluation is due yet, and never from a
//!   prompt a subagent receives;
//! - a `Skill` (or `SlashCommand`) call naming the routine, but ONLY while
//!   the evaluation is actually due (the Stop hook would ask for it now).
//!   Otherwise that call starts nothing and gets one of two plain answers
//!   (`not_due_note`, `continue_note`).
//!
//! An evaluation stays open until its own report is on the log (or it grows
//! older than `model::store::EVALUATION_OPEN_HOURS`), so a second signal - an
//! ask on a later turn, the command typed again - never moves the start and
//! never grows the lists: it gets the open one back.
//!
//! THE MACHINE DECIDES THE OLD RULES AT THE START. `start` writes
//! the start record FIRST (the judgement list and the open points), then
//! runs `machine_pass` under a time box, then writes ONE more event on the
//! same record - the batch record - with what is left for the session: the
//! frozen batch (rules that need a fix only the agent can make, at most 8),
//! the A4 list (rules whose check bites and whose text only has to name its
//! literal, at most 16) and the machine's own decisions. Two writes, in that
//! order, because the hook runs under Claude Code's hook timeout: a hook
//! killed in between leaves a start record without a batch, which is the
//! marker `resume` reads at the session's next Stop, and the filing gate
//! refuses until the batch is there.
//!
//! WHAT THE PASS DOES (`machine_pass`): THOR's own retest (`teeth::retest`,
//! the root from the registration only, never `git log -S`) on every old rule
//! of the project with no current verdict, on every note that keeps a
//! pending check, and on every rule-track `contains` check whose literal was
//! uncommitted or whose file changed. A rule or a note it can decide it
//! WRITES, as `teeth-eval` (an old contains check counted under Q24 as
//! `retest`, the only name the store takes that mark from). A rule held by
//! something only the owner can lift
//! - no registered working copy, a working tree that is mid-change - goes to
//!   THOR's own open point for that subject, written and closed by
//!   `eval-machine`. Only what needs the agent is handed to the session.

use crate::legit::Corpus;
use crate::project;
use crate::teeth::{self, ApplyError, Change, Maintenance};
use model::item::{Check, Item, Kind};
use model::store::{
    Blocker, EvaluationStart, Frozen, MachineBlocker, MachineItem, MachineOutcome, MachinePass, MachinePoint, Settled,
    Settlement, SystemActor,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thor_core::event_store::{EventKind, EventStore};

/// The evaluation routine's command name as `install` seeds it
/// (`~/.claude/commands/thor-eval.md`).
pub const EVAL_COMMAND_NAME: &str = "thor-eval";

/// Every built-in name of the routine: the seeded one, and the name the
/// owner's own routine uses (`/t-eval`). Typing either one, or opening either
/// as a skill, is the same signal (F16).
pub const EVAL_COMMAND_NAMES: &[&str] = &[EVAL_COMMAND_NAME, "t-eval"];

/// Where an owner who keeps the routine under yet another name lists that
/// name, one per line (a leading `/` is fine), beside the store - so opening
/// it under that name starts an evaluation too. Optional.
pub fn extra_names_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "eval-command-names.txt")
}

/// Every name that opens the evaluation routine on this machine:
/// `EVAL_COMMAND_NAMES`, plus whatever `extra_names_path` lists.
pub fn command_names(db: &Path) -> Vec<String> {
    let extra = std::fs::read_to_string(extra_names_path(db)).unwrap_or_default();
    let mut names: Vec<String> = EVAL_COMMAND_NAMES.iter().map(|n| n.to_string()).collect();
    for name in extra.lines().map(|l| l.trim().trim_start_matches('/').to_string()).filter(|l| !l.is_empty()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The retired handover sidecar (see this module's doc comment). Named only
/// so it can be deleted.
pub fn retired_handover_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "evaluation-sessions.json")
}

/// Delete the retired handover sidecar when it is still there. Called at
/// every Stop; never reads it. A failure is ignored: nothing reads the file
/// any more, so a copy that survives changes nothing.
pub fn retire_handover_sidecar(db: &Path) {
    let path = retired_handover_path(db);
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
}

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
/// is. Nothing is written.
pub fn with_fired(store: &EventStore, start: EvaluationStart) -> EvaluationStart {
    if !start.frozen.fired.is_empty() || start.frozen.judgement.is_empty() {
        return start;
    }
    let mut start = start;
    let mut fired =
        model::store::session_firings(store, &start.frozen.session, &start.frozen.judgement, start.frozen.started_seq);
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

/// How long THOR's machine pass may run inside one hook call, in seconds
/// (Q32). Claude Code kills a command hook at its timeout - measured in step
/// 1 of the build at 600 s, with nothing the hook would have said arriving -
/// so the pass stops itself well before that and leaves what it did not
/// reach for the next start.
pub const MACHINE_PASS_BOX_SECS: u64 = 20;

/// THE HARD LIMIT of one evaluation start, in seconds: from the call to its answer, the said window,
/// the start record, the machine pass and the sweep together. A Stop or a tool call that starts an
/// evaluation must not hold the reply longer than this. What did not fit is left for the next Stop
/// or call: the start record stays on the log with no batch (`resume` goes on from there), and the
/// note says THOR is still deciding.
pub const START_BOX_SECS: u64 = 15;

/// The environment variable that sets `START_BOX_SECS`, in whole seconds between 1 and 100.
pub const START_BOX_ENV: &str = "THOR_START_BOX_SECS";

/// What the sweep may keep of the start box: the rule pass stops this many seconds before the
/// hard limit, so the sweep has a share (it only ever continues where an earlier one stopped).
const SWEEP_RESERVE_SECS: u64 = 3;

/// The hard limit of one start.
pub fn start_box() -> Duration {
    let secs = std::env::var(START_BOX_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(START_BOX_SECS, |s| s.clamp(1, 100));
    Duration::from_secs(secs)
}

thread_local! {
    /// Where the start this thread runs must be finished, when it has a hard limit.
    static HARD_END: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// Set by the caller of a bounded pass when it stopped waiting (`decide_by`): `true` means
    /// nobody shows this pass's start note any more, so its batch record is not written.
    static GIVEN_UP: std::cell::RefCell<Option<std::sync::Arc<std::sync::Mutex<bool>>>> = const { std::cell::RefCell::new(None) };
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

fn eval_machine() -> SystemActor {
    SystemActor::new(model::store::EVAL_MACHINE_ACTOR)
}

fn teeth_eval() -> SystemActor {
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

/// `begin`, saying why it started nothing. ONE EVALUATION PER PROJECT (step
/// 24): another session's open evaluation of `project` refuses the start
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
        let at_seq = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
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
    decide_by_gated(store, start, end, None)
}

/// A test's hold on the pass thread of `decide_by_gated`: the thread waits for the first channel
/// before it starts, and sends on the second when it has finished, so a test settles what the
/// thread did without sleeping and without racing it.
pub(crate) type PassGate = (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>);

/// `decide_by`, with the pass thread held by `pass_gate` (tests only; `None` runs it freely).
pub(crate) fn decide_by_gated(store: &mut EventStore, start: EvaluationStart, end: Instant, pass_gate: Option<PassGate>) -> EvaluationStart {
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
        if let Some((release, _)) = &pass_gate {
            let _ = release.recv();
        }
        GIVEN_UP.with(|g| *g.borrow_mut() = Some(gate));
        let decided = decide_until_end(own, start, end);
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
fn decide_until_end(store: &mut EventStore, start: EvaluationStart, end: Instant) -> EvaluationStart {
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
fn run_bounded<F>(db: &Path, start: EvaluationStart, end: Instant, work: F) -> Option<EvaluationStart>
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
    let passed = machine_pass_until(store, &project, &start, box_secs, stop);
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

// ----------------------------------------------------------- the machine pass

/// What one machine pass hands back for the batch record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passed {
    /// The frozen batch: the first `EVALUATION_TEETH_BATCH` rules that need
    /// the agent for anything but the A4 naming.
    pub batch: Vec<String>,
    /// How many more need the agent the same way and wait for a later start.
    pub batch_later: usize,
    /// The A4 list: the first `EVALUATION_A4_LIST` rules whose check bites
    /// and whose text only has to name the literal.
    pub a4_list: Vec<String>,
    pub machine: MachinePass,
}

/// One old rule the pass will try.
struct Candidate {
    id: String,
    /// A note that keeps a pending check (K20).
    pending: bool,
    /// A rule-track contains check tried again (K9): its verdict stands
    /// unless this pass finds otherwise.
    retry: bool,
    /// The rule's verdict was decided by an older matcher revision (or one
    /// that recorded none): this build tries it again, and writes only what
    /// is not a demotion.
    matcher: bool,
    /// The rule belongs to no project (it applies to every one).
    projectless: bool,
}

/// The seq of the last write of `id` (create, revise, resolve, move).
fn last_write(store: &EventStore, id: &str) -> i64 {
    let writes = [EventKind::FactCreated, EventKind::FactRevised, EventKind::FactResolved, EventKind::FactReprojected];
    store
        .get_events_by_entity(id)
        .ok()
        .and_then(|events| events.iter().filter(|e| writes.contains(&e.kind)).map(|e| e.seq).max())
        .unwrap_or(i64::MAX)
}

/// Every old rule this pass tries, in the order it tries them: what the
/// previous start did not reach first (in the order it left them), then the
/// rules with no verdict that fired since the previous report, then the notes
/// that keep a pending check, then the rest - rules with no verdict that did
/// not fire, rules a blocker holds, and rule-track contains checks that have
/// to be tried again - each group oldest write first.
fn candidates(store: &EventStore, project: &str, start: &EvaluationStart, compared: &HashSet<String>) -> Vec<Candidate> {
    let live: Vec<crate::live::LiveItem> = crate::live::live_items(store)
        .into_iter()
        .filter(|li| li.item.kind.can_fire() && project::applies_to(li.item.project.as_deref(), Some(project)))
        // The tidy step's own pinned note is held and settled by its own Stop
        // hold (`order_debt`); the write gate refuses the machine's trial
        // write on it until then, so it never belongs on an evaluation's
        // batch, and never holds an evaluation report.
        .filter(|li| li.id != model::store::ORDER_NOTE_ID)
        .collect();
    let fired: HashSet<String> = store
        .events_of_kinds(&[EventKind::ItemServed], start.frozen.prev_report_seq)
        .map(|events| events.into_iter().filter(|e| e.seq <= start.frozen.started_seq).map(|e| e.entity_id).collect())
        .unwrap_or_default();
    // The current blob of every file a contains check of this project reads,
    // from one git call - what tells a changed file from an untouched one.
    let root = project::registered_checkout(store, Some(project)).ok();
    let own = |item: &Item| model::normalize::normalize_project(item.project.as_deref()).as_deref() == Some(project);
    let mut paths: Vec<String> = live
        .iter()
        .filter(|li| own(&li.item))
        .filter_map(|li| match &li.item.check {
            Some(Check::Contains { path, .. }) => Some(path.clone()),
            _ => None,
        })
        .collect();
    paths.sort();
    paths.dedup();
    let blobs = root.as_ref().map(|root| teeth::blob_hashes(root, &paths)).unwrap_or_default();

    // (group, last write, candidate)
    let mut found: Vec<(u8, i64, Candidate)> = Vec::new();
    for li in live {
        let (group, pending, retry, matcher) = match model::store::settlement(store, &li.id, None) {
            Settlement::Owed { .. } => (if fired.contains(&li.id) { 0 } else { 2 }, false, false, false),
            Settlement::Settled(Settled::Blocked(_)) => (2, false, false, false),
            Settlement::Settled(Settled::Note { pending: Some(_), .. }) => (1, true, false, false),
            Settlement::Settled(Settled::Rule { .. }) => {
                let due = own(&li.item)
                    && root.as_ref().is_some_and(|root| teeth::contains_retry_due(store, &li.id, &li.item, root, &blobs).is_some());
                let stale = teeth::decided_by_older_matcher(store, &li.id) && !compared.contains(&li.id);
                if !due && !stale {
                    continue;
                }
                (if due { 2 } else { 3 }, false, due, stale)
            }
            // A note with nothing pending, decided by an older matcher: a
            // newer one may find that a tooth bites after all.
            Settlement::Settled(Settled::Note { .. }) if teeth::decided_by_older_matcher(store, &li.id) && !compared.contains(&li.id) => {
                (3, false, false, true)
            }
            Settlement::Settled(_) => continue,
        };
        let key = last_write(store, &li.id);
        found.push((group, key, Candidate { projectless: li.item.project.is_none(), id: li.id, pending, retry, matcher }));
    }
    let left_over: Vec<String> = model::store::previous_evaluation_start(store, project, start.seq)
        .and_then(|previous| previous.frozen.machine)
        .map(|machine| machine.not_reached_ids)
        .unwrap_or_default();
    let place = |id: &str| left_over.iter().position(|left| left == id);
    found.sort_by(|a, b| {
        let (pa, pb) = (place(&a.2.id), place(&b.2.id));
        match (pa, pb) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then_with(|| a.2.id.cmp(&b.2.id)),
        }
    });
    found.into_iter().map(|(_, _, candidate)| candidate).collect()
}

/// The exact call the agent runs for a rule that needs it for anything but
/// the A4 naming: a revise carrying the change its line names, which THOR's
/// trial then tries as it is written. A bare `revise(id)` changes nothing a
/// trial reads, so it is never the call. The `because` is in the shape because
/// the gate asks for one whenever the fix narrows the text (takes a quoted
/// form out of it), moves or clears the check, lowers the severity or drops an
/// anchor.
fn agent_call(id: &str) -> String {
    format!(
        "mcp__thor__revise(id: \"{id}\", <the change its line names>, because: \"<needed when the change takes a quoted \
         form out of the text or weakens the rule: why, {}+ characters>\")",
        model::store::DISPUTE_REASON_MIN_CHARS
    )
}

/// The call for exit (b) of a DEMOTION: the revise THOR's trial accepts, which
/// rewords the text to name only the forms the check catches, narrows the
/// check to those literals, and says why. Naming the literals and a reason is
/// what makes it a change a trial reads (taking a quoted form out of the text
/// is a weakening that needs a `because`). `refused` is what the trial
/// refused; with none, or a check that is not a forbidden command check, the
/// agent's own words stand where THOR cannot know them.
fn demotion_call(id: &str, head: Option<&model::item::Item>, refused: &[String]) -> String {
    let because = format!(
        "because: \"<why the rule now names only the forms its check catches - at least {} characters>\"",
        model::store::DISPUTE_REASON_MIN_CHARS
    );
    let forbidden = matches!(head.and_then(|item| item.check.as_ref()), Some(model::item::Check::Forbidden { .. }));
    if !forbidden {
        return format!(
            "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so its check bites again - the anchor, the literals or the \
             words the text names>\", {because})"
        );
    }
    let (named, literals) = if refused.is_empty() {
        ("the forms the check really catches".to_string(), "\"<the forms the check really catches>\"".to_string())
    } else {
        (
            refused.iter().map(|l| format!("'{}'", model::gate::shown_literal(l))).collect::<Vec<_>>().join(" and "),
            refused.iter().map(|l| model::store::ascii_json(l)).collect::<Vec<_>>().join(", "),
        )
    };
    format!(
        "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names only these forms: {named}>\", check_kind: \"forbidden\", \
         check_literals: [{literals}], {because})"
    )
}

/// The exact call for a rule whose check bites and whose text only has to
/// name the check's literal (A4).
fn a4_call(store: &EventStore, id: &str) -> String {
    let unnamed = model::store::show(store, id).map(|item| model::gate::unnamed_literals(&item)).unwrap_or_default();
    let literals = unnamed.iter().map(|l| format!("'{}'", model::gate::shown_literal(l))).collect::<Vec<_>>().join(" and ");
    let naming = if literals.is_empty() { "the literal of its check".to_string() } else { literals };
    format!("mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names {naming}>\")")
}

/// THE STILL-OWED ANSWER to a write that changed nothing. A bare
/// `revise(id)` on a rule that an open evaluation owes on its batch or its A4
/// list changes nothing a trial reads, so the trial runs none and the reply
/// must not read "teeth unchanged" as if the rule were settled. This says
/// plainly that it is NOT, and prints the line the start note shows for it
/// with its exits (a demotion's two exits, a batch item's fix and call).
/// `None` when no open evaluation of the item's project owes it.
pub fn still_owed(store: &EventStore, item: &Item) -> Option<String> {
    let project = model::normalize::normalize_project(item.project.as_deref())?;
    let now = crate::time::now_unix();
    for start in model::store::open_evaluation_starts_of_project(store, &project, now) {
        if !model::store::evaluation_frozen_batch_owed(store, &start).iter().any(|(id, _)| id == &item.id) {
            continue;
        }
        let line = start.frozen.machine.as_ref().and_then(|m| m.items.iter().find(|i| i.id == item.id));
        let why = line.map(|i| i.detail.trim_end_matches('.').to_string()).unwrap_or_default();
        let call = line.and_then(|i| i.call.clone()).unwrap_or_else(|| agent_call(&item.id));
        return Some(format!(
            "NOTHING WAS SETTLED, '{id}' IS STILL OWED: this call changed nothing a trial reads, so it is still on the batch of the evaluation started at log position {n} (THOR's record '{record}'). What its line says: {why}. The call that settles it: {call}",
            id = item.id,
            n = start.frozen.started_seq,
            record = start.id
        ));
    }
    None
}

fn machine_item(id: &str, outcome: MachineOutcome, detail: String) -> MachineItem {
    MachineItem { id: id.to_string(), outcome, detail, call: None, blocker: None, seq: None }
}

/// Try one old rule and do with it what the machine can: write a rule or a
/// note as `teeth-eval`, or say who has to act.
fn try_one(store: &mut EventStore, db: Option<&Path>, candidate: &Candidate, corpus: &Corpus, compared: &mut HashSet<String>) -> MachineItem {
    let id = candidate.id.as_str();
    let needs_agent = |why: String| MachineItem { call: Some(agent_call(id)), ..machine_item(id, MachineOutcome::NeedsAgent, why) };
    // What the rule holds now, read before anything is written: a rule an
    // older matcher decided is compared with it.
    let held = candidate.matcher.then(|| (model::store::current_verdict(store, id), teeth::decided_by(store, id).flatten()));
    let tried = match teeth::retest(store, db, id, corpus) {
        Ok(tried) => tried,
        Err(why) => return needs_agent(why),
    };
    let first_line = tried.lines.first().cloned().unwrap_or_default();
    let change = held.as_ref().and_then(|(old, _)| teeth::change_of(old, &tried.outcome));
    // A DEMOTION IS NEVER APPLIED BY THE MACHINE. A rule that bit when an
    // older matcher tried it and that this build would make a note keeps its
    // tooth until the agent decides, by one of two exits that both settle it:
    // (a) accept the demotion with the retest command, (b) narrow the rule so
    // its check bites again. The agent decides - a bare `revise(id)` is
    // neither (it changes nothing a trial reads), so it is never the call.
    if let (Some(Change::Demote), Maintenance::Note { because }) = (change, &tried.outcome) {
        let then = held.and_then(|(_, rev)| rev).map_or("a build that recorded no matcher".to_string(), |rev| format!("matcher {rev}"));
        let accept = format!("{} --apply", model::store::retest_command_for(db, id));
        let detail = format!(
            "DEMOTION, nothing written: it bit when {then} tried it, and this build (matcher {}) would make it a note - {because}. \
             TWO EXITS, decide after opening the rule (mcp__thor__get) and the file or command it is about. (a) ACCEPT, only \
             when no wording or anchor can make the check bite: run {accept} (it writes the note and nothing else; your report \
             says you accepted it and why). (b) KEEP THE TOOTH: send the Call below with the text reworded to name only the \
             forms the check really catches and a reason of at least {} characters. Done when the command ran or THOR \
             accepted the Call",
            teeth::matcher_rev(),
            model::store::DISPUTE_REASON_MIN_CHARS
        );
        let head = model::store::show(store, id).ok();
    let (refused, _) = head.as_ref().map(|item| teeth::literals_by_outcome(item, &tried.attempts)).unwrap_or_default();
        let narrowing = demotion_call(id, head.as_ref(), &refused);
        return MachineItem { call: Some(narrowing), ..machine_item(id, MachineOutcome::NeedsAgent, detail) };
    }
    match &tried.outcome {
        // A note whose pending check cannot be tried yet is still a note
        // (K20): it is settled, nothing holds it, and it gets no open point -
        // its check is hung by a later start, once it can be tried and bites.
        Maintenance::Blocked(blocker) if candidate.pending => {
            machine_item(id, MachineOutcome::PendingKept, format!("its pending check still cannot be tried: {blocker}"))
        }
        Maintenance::Blocked(blocker) => MachineItem {
            blocker: Some(MachineBlocker::of(blocker)),
            ..machine_item(id, MachineOutcome::Blocked, format!("blocked: {blocker}"))
        },
        Maintenance::NeedsAgent(why) if tried.a4_only => {
            // The room the rewording has: field case five
            // appends refused for running past the limit, never retried.
            let used = model::store::show(store, id).map(|item| item.text.chars().count()).unwrap_or(0);
            let max = model::gate::MAX_TEXT_CHARS;
            let detail = format!(
                "{why} - text budget: {} of {max} characters left (the text is {used} now), so reword rather than append",
                max.saturating_sub(used)
            );
            MachineItem { call: Some(a4_call(store, id)), ..machine_item(id, MachineOutcome::A4Only, detail) }
        }
        Maintenance::NeedsAgent(why) => needs_agent(why.clone()),
        Maintenance::Rule { .. } | Maintenance::Note { .. } => {
            let note = matches!(tried.outcome, Maintenance::Note { .. });
            let detail = match &tried.outcome {
                Maintenance::Note { because } => because.clone(),
                _ => first_line,
            };
            if tried.write.is_none() {
                // A note whose pending check is still not a working tooth.
                return machine_item(id, MachineOutcome::PendingKept, detail);
            }
            // A rule tried again and found as before is left alone, not
            // rewritten. When it was tried because an older matcher decided
            // it, THIS build's revision is remembered beside the store
            // (`teeth::read_matcher_tried`) instead of in the log: a stamp
            // written to every unchanged rule would cost one `fact_revised`
            // per rule after every edit to the matcher sources.
            let stamp_only = candidate.matcher && change == Some(Change::Unchanged);
            if (candidate.retry || stamp_only) && teeth::same_as_current_record(store, &tried) {
                if stamp_only {
                    compared.insert(id.to_string());
                }
                return machine_item(id, MachineOutcome::Unchanged, detail);
            }
            // Every verdict is written as `teeth-eval`, but one: an old
            // contains check counted as a tooth although its text does not
            // name it (Q24). The owner's decision lets only THOR's retest
            // write that mark, and the store refuses it from every other
            // name - the pass runs that very retest, so it writes that one
            // verdict as `retest`.
            let written = if teeth::is_old_stock_verdict(&tried) {
                teeth::apply_as_retest(store, &tried)
            } else {
                teeth::apply(store, &tried, teeth_eval())
            };
            match written {
                Ok(event) => {
                    let outcome = match (note, candidate.pending) {
                        (true, _) => MachineOutcome::Note,
                        (false, true) => MachineOutcome::PendingHung,
                        (false, false) => MachineOutcome::Rule,
                    };
                    // Tried again by this matcher and the same kind of verdict:
                    // only its record was refreshed.
                    let outcome = if change == Some(Change::Unchanged) { MachineOutcome::Unchanged } else { outcome };
                    MachineItem { seq: Some(event.seq), ..machine_item(id, outcome, detail) }
                }
                // Changed while it was being tried: nothing was written, and
                // the next start tries it as it then stands.
                Err(ApplyError::Moved(why)) => machine_item(id, MachineOutcome::Unchanged, why),
                Err(ApplyError::NeedsAgent(why)) | Err(ApplyError::Store(why)) | Err(ApplyError::Nothing(why)) => needs_agent(why),
            }
        }
    }
}

/// Up to twenty ids in quotes, then how many more.
fn named(ids: &[String]) -> String {
    const SHOWN: usize = 20;
    let mut out = ids.iter().take(SHOWN).map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
    if ids.len() > SHOWN {
        out.push_str(&format!(" and {} more", ids.len() - SHOWN));
    }
    out
}

/// The first words of a fact's text, on one line, for a point that names it.
fn first_words(text: &str) -> String {
    cut_words(text, 70)
}

/// `text` on one line, cut to `max` characters with three dots when longer.
fn cut_words(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let head: String = one_line.chars().take(max).collect();
    if one_line.chars().count() > max { format!("{head}...") } else { head }
}

/// The text of THOR's open point for `blocker`: the rules it holds and the
/// step that clears it, with the exact command (F7).
fn point_text(
    store: &EventStore,
    project: &str,
    blocker: &Blocker,
    rules: &[String],
    reached_all: bool,
    carried_by: &[model::store::Carrier],
) -> String {
    let more = if reached_all { "" } else { " THOR's pass did not reach every rule this time, so the list can grow." };
    let text = point_text_of(store, project, blocker, rules, more);
    if carried_by.is_empty() {
        return text;
    }
    format!(
        "IN THE OWNER QUEUE - the owner decides - carried by {}: {} valid evaluation(s) were filed while this still held, \
         and no agent can lift it. {text}",
        model::store::carriers_in_words(carried_by),
        carried_by.len()
    )
}

/// `point_text` without the owner-queue opening.
fn point_text_of(store: &EventStore, project: &str, blocker: &Blocker, rules: &[String], more: &str) -> String {
    match blocker {
        Blocker::NoWorkingCopy { .. } if blocker.is_global_rules() => format!(
            "THOR's own open point, one for the whole memory (not for one project): {} rule(s) with no project carry a \
             check that reads a file by a relative path (an absolute path is tried as it is and holds nothing), and \
             a rule with no project has no working copy THOR could try that check in: \
             {}.{more} Every project's evaluation holds these rules by this one point, and none of them is that \
             evaluation's to settle. Nothing needs doing: each keeps its check and is counted apart - clearing a check \
             that is true is never the way past this. Only when a rule is really about one project: give it that \
             project (mcp__thor__revise with the rule's id, project and a because); otherwise the owner decides. This \
             point closes itself at the first evaluation start, in any project, after no rule with no project carries \
             a file check that needs a working copy (one with a relative path).",
            rules.len(),
            named(rules)
        ),
        Blocker::NoWorkingCopy { project: held } => {
            let why = match project::registered_checkout(store, Some(held)) {
                Err(problem) => problem.to_string(),
                Ok(_) => "no working copy is registered".to_string(),
            };
            format!(
                "THOR's own open point: '{held}' has no working copy THOR can use on this machine ({why}), so it cannot \
                 try the file checks of {} rule(s): {}.{more} What clears it: open that project's folder on this machine \
                 and run: {} - if the project is not on this machine, nothing needs doing: its rules stay as they are \
                 and are counted apart. This point closes itself at the first evaluation start after the folder is \
                 registered.",
                rules.len(),
                named(rules),
                model::store::register_command_for(store.path().as_deref())
            )
        }
        Blocker::WorkingTreeDiffers { path } => {
            let root = project::registered_checkout(store, Some(project)).ok();
            let literals: Vec<String> = rules
                .iter()
                .filter_map(|id| model::store::show(store, id).ok())
                .filter_map(|item| match item.check {
                    Some(Check::Contains { literal, .. }) => Some(format!("'{}'", model::gate::shown_literal(&literal))),
                    _ => None,
                })
                .collect::<BTreeSet<String>>()
                .into_iter()
                .collect();
            format!(
                "THOR's own open point: {path} in {} no longer holds {}, while the default branch still does - the \
                 checkout is mid-change; nothing to do until that change is committed or dropped. It holds {} rule(s): \
                 {}.{more} This point closes itself at the first evaluation start after the file holds the text again.",
                root.map_or_else(|| "the registered working copy".to_string(), |r| r.display().to_string().replace('\\', "/")),
                literals.join(" and "),
                rules.len(),
                named(rules)
            )
        }
        Blocker::AnchorFull { path } => {
            let anchor = model::item::Binding::Target { kind: model::item::TargetKind::Path, value: path.clone() };
            let occupants = rules
                .iter()
                .find_map(|id| model::store::show(store, id).ok())
                .and_then(|item| model::store::full_place_occupants(store, &item, &anchor))
                .unwrap_or_default();
            let shown = occupants.iter().map(|(id, text)| format!("'{id}' ({})", first_words(text))).collect::<Vec<_>>().join("; ");
            // This point exists only while no fact on the place
            // honestly gives way - every one a heavier rule whose check can
            // refuse. A place with an honest exit is the agent's (its batch
            // line names the occupants and the exits), never the owner's.
            format!(
                "THOR's own open point: {path} already holds {} live fact(s), the most a place ever shows - {shown} - and \
                 every one is a heavier rule whose check can refuse, so no fact there honestly gives way and the {} rule(s) \
                 whose check reads {path} without being anchored to it cannot be anchored there: {}.{more} Nothing needs \
                 doing from a session: each keeps its true check and is counted apart - clearing a check that is true is \
                 never the way past this. This point closes itself at the first evaluation start after {path} has room again \
                 or a fact on it no longer outweighs these rules; they are then tried again, and making room is the agent's.",
                occupants.len(),
                rules.len(),
                named(rules)
            )
        }
    }
}

/// Whether the blocker of one of THOR's open points still holds, read now -
/// for a point this pass found no rule blocked by. `None` when it holds;
/// else the derived reason the point is closed with.
fn lifted(store: &EventStore, project: &str, blocker: &Blocker) -> Option<String> {
    match blocker {
        Blocker::NoWorkingCopy { .. } if blocker.is_global_rules() => {
            // The same judgement the trial and doctor use: a rule with no
            // project and an ABSOLUTE path is tried for real and holds nothing.
            let still = crate::live::live_items(store).into_iter().any(|li| {
                li.item.kind.can_fire()
                    && model::checkout::read_time_blocker(store, &li.item).is_some_and(|b| b.is_global_rules())
            });
            (!still).then(|| "no rule with no project carries a file check that needs a working copy any more".to_string())
        }
        Blocker::NoWorkingCopy { project: held } => {
            project::registered_checkout(store, Some(held)).is_ok().then(|| "the working copy is registered now".to_string())
        }
        Blocker::WorkingTreeDiffers { path } => {
            let Ok(root) = project::registered_checkout(store, Some(project)) else {
                return Some("the working copy is no longer registered - the rules are held by that instead".to_string());
            };
            let branch = model::checkout::default_branch(&root);
            let still = crate::live::live_items(store).into_iter().any(|li| {
                let Some(check @ Check::Contains { path: p, literal }) = &li.item.check else { return false };
                li.item.kind.can_fire()
                    && p == path
                    && model::normalize::normalize_project(li.item.project.as_deref()).as_deref() == Some(project)
                    && model::check::run(check, &root) == model::check::Outcome::Fails
                    && model::checkout::in_blob(&root, &branch, p, literal)
            });
            (!still).then(|| format!("the registered working tree and the default branch agree about {path} again"))
        }
        Blocker::AnchorFull { path } => {
            let Ok(root) = project::registered_checkout(store, Some(project)) else {
                return Some("the working copy is no longer registered - the rules are held by that instead".to_string());
            };
            anchor_full_rules(store, project, path, &root)
                .is_empty()
                .then(|| format!("{path} has room again, or no rule is held by it any more"))
        }
    }
}

/// The live rules of `project` whose check reads the full place `path` without
/// being anchored to it, and that no fact there honestly gives way for (the
/// Rule): the rules THOR's open point for that place holds.
fn anchor_full_rules(store: &EventStore, project: &str, path: &str, root: &std::path::Path) -> Vec<String> {
    crate::live::live_items(store)
        .into_iter()
        .filter(|li| {
            li.item.kind.can_fire()
                && model::normalize::normalize_project(li.item.project.as_deref()).as_deref() == Some(project)
                && match &li.item.check {
                    Some(Check::PathExists { path: p }) if p == path => {
                        model::checkout::crowded_path_anchor(store, &li.item, root, path).is_some()
                    }
                    // A contains or absent check the rule is not anchored
                    // to, on that same full place.
                    Some(Check::Contains { path: p, .. } | Check::Absent { path: p, .. } | Check::AbsentAll { path: p, .. })
                        if p == path =>
                    {
                        model::checkout::crowded_file_anchor(store, &li.item, root, path).is_some()
                    }
                    _ => false,
                }
        })
        .map(|li| li.id)
        .collect()
}

/// The words a full-place point had when the owner
/// "decided which fact gives way". A point still carrying them was written by
/// an older build and is judged again under the current rule.
/// The session id THOR's own writes at a session start carry: no session's.
pub const MACHINE_SESSION: &str = "machine";

const OLD_ANCHOR_FULL_TEXT: &str = "owner decides which fact gives way";

/// THE POINTS AN OLDER BUILD LEFT. A full-place open point written
/// before 2.5 still says the owner decides which fact gives way, and went on
/// saying so until some evaluation started in its project. Judged again here,
/// at the first start of a session in that project: closed when no rule is held
/// by the place any more (a place with an honest exit is the agent's, and its
/// rules are tried again at the next evaluation), reworded to the current text
/// otherwise. Only points that still carry the old words are touched, so this
/// does nothing the second time. Written as THOR's eval-machine, like every
/// machine point; returns the ids it closed or reworded.
///
/// NO SESSION ID: THOR's own housekeeping at a session start is not
/// the session's work. Written under the agent's session id
/// a retraction by eval-machine under a headless agent's session), it read as
/// something that session did. It is written under `MACHINE_SESSION`.
pub fn refresh_old_anchor_full_points(store: &mut EventStore, project: &str) -> Vec<String> {
    let session = MACHINE_SESSION;
    let stale: Vec<model::store::OpenPoint> = model::store::open_points(store, Some(project))
        .into_iter()
        .filter(|p| p.machine && p.blocker.as_deref() == Some("anchor-full") && p.text.contains(OLD_ANCHOR_FULL_TEXT))
        .collect();
    let mut done = Vec::new();
    for point in stale {
        let Some(path) = point.subject.clone() else { continue };
        let blocker = Blocker::AnchorFull { path: path.clone() };
        let written = match lifted(store, project, &blocker) {
            Some(reason) => model::store::retract_machine_point(store, eval_machine(), session, &point.id, &reason).is_ok(),
            None => {
                let Ok(root) = project::registered_checkout(store, Some(project)) else { continue };
                let rules = anchor_full_rules(store, project, &path, &root);
                let carried_by = model::store::carriers_of(store, project, &path, i64::MAX);
                let text = point_text(store, project, &blocker, &rules, true, &carried_by);
                model::store::write_machine_point(store, eval_machine(), session, project, &blocker, &text).is_ok()
            }
        };
        if written {
            done.push(point.id);
        }
    }
    done
}

/// THOR's machine pass for one evaluation start (see this module's doc
/// comment): the project's old rules, tried one by one until `deadline`.
///
/// Writes as it goes: a rule or a note it decides (one `fact_revised` each,
/// as `teeth-eval`), and THOR's own open points (as `eval-machine`) - one per
/// subject a blocker holds, closed with a derived reason once the blocker no
/// longer holds. It never writes the batch record: `decide` does, from what
/// this returns. `box_secs` is only recorded.
pub fn machine_pass(store: &mut EventStore, project: &str, start: &EvaluationStart, deadline: Instant, box_secs: u64) -> Passed {
    machine_pass_until(store, project, start, box_secs, &mut |_| Instant::now() >= deadline)
}

/// `machine_pass`, ending where `stop` says (see `decide_until`).
fn machine_pass_until(
    store: &mut EventStore,
    project: &str,
    start: &EvaluationStart,
    box_secs: u64,
    stop: &mut dyn FnMut(usize) -> bool,
) -> Passed {
    let db = store.path();
    let session = start.frozen.session.clone();
    let corpus = Corpus::load(store);
    crate::trace::point("pass: corpus loaded");
    let mut compared = db.as_deref().map(teeth::read_matcher_tried).unwrap_or_default();
    let compared_before = compared.len();
    let order = candidates(store, project, start, &compared);
    crate::trace::point("pass: candidates listed");
    let mut machine = MachinePass { box_secs, ..MachinePass::default() };
    for (place, candidate) in order.iter().enumerate() {
        if stop(place) {
            machine.not_reached_ids = order[place..].iter().map(|c| c.id.clone()).collect();
            break;
        }
        machine.items.push(try_one(store, db.as_deref(), candidate, &corpus, &mut compared));
        if candidate.projectless {
            machine.projectless += 1;
        }
    }
    machine.not_reached = machine.not_reached_ids.len();
    crate::trace::point("pass: rules tried");
    if let (Some(db), true) = (db.as_deref(), compared.len() != compared_before) {
        teeth::write_matcher_tried(db, &compared);
    }
    let count = |machine: &MachinePass, outcome: MachineOutcome| machine.items.iter().filter(|i| i.outcome == outcome).count();
    machine.bites = count(&machine, MachineOutcome::Rule);
    machine.notes = count(&machine, MachineOutcome::Note);
    machine.pending_hung = count(&machine, MachineOutcome::PendingHung);
    machine.blocked = count(&machine, MachineOutcome::Blocked);
    machine.needs_agent = count(&machine, MachineOutcome::NeedsAgent);
    machine.a4_only = count(&machine, MachineOutcome::A4Only);

    // THOR's own open points: one per subject a blocker holds, naming the
    // rules it holds.
    let mut held: Vec<(Blocker, Vec<String>)> = Vec::new();
    for item in &machine.items {
        let Some(blocker) = item.blocker.as_ref().map(MachineBlocker::to_blocker) else { continue };
        match held.iter_mut().find(|(b, _)| *b == blocker) {
            Some((_, rules)) => rules.push(item.id.clone()),
            None => held.push((blocker, vec![item.id.clone()])),
        }
    }
    let reached_all = machine.not_reached == 0;
    for (blocker, rules) in &held {
        // THE OWNER QUEUE: a subject a valid evaluation already
        // filed past, still blocked now, is the owner's to decide - the
        // point says so, naming every carrying session with its date.
        let carried_by = model::store::carriers_of(store, project, blocker.subject(), i64::MAX);
        let text = point_text(store, project, blocker, rules, reached_all, &carried_by);
        let _ = model::store::write_machine_point(store, eval_machine(), &session, project, blocker, &text);
        machine.points.push(MachinePoint {
            id: model::store::machine_point_id(project, blocker),
            blocker: MachineBlocker::of(blocker),
            rules: rules.clone(),
            carried_by,
        });
    }
    // A point of an earlier start that this pass found no rule blocked by:
    // closed when its blocker no longer holds, kept when it does (the pass
    // may not have reached its rules). The project's own points, and THOR's
    // store-wide one for the rules with no project.
    let earlier: Vec<model::store::OpenPoint> = model::store::open_points(store, Some(project))
        .into_iter()
        .chain(model::store::open_points(store, None))
        .filter(|p| p.machine)
        .collect();
    for point in earlier {
        if machine.points.iter().any(|p| p.id == point.id) {
            continue;
        }
        let (Some(code), Some(subject)) = (point.blocker.clone(), point.subject.clone()) else { continue };
        let blocker = MachineBlocker { code, subject };
        // A per-project point for the rules with no project, the shape the
        // build wrote: the one store-wide point replaces it.
        if blocker.to_blocker().is_global_rules() && point.id != model::store::GLOBAL_RULES_POINT_ID {
            let reason = format!("replaced by THOR's one store-wide point '{}'", model::store::GLOBAL_RULES_POINT_ID);
            if model::store::retract_machine_point(store, eval_machine(), &session, &point.id, &reason).is_ok() {
                machine.points_closed.push((point.id, reason));
            }
            continue;
        }
        match lifted(store, project, &blocker.to_blocker()) {
            Some(reason) => {
                if model::store::retract_machine_point(store, eval_machine(), &session, &point.id, &reason).is_ok() {
                    machine.points_closed.push((point.id, reason));
                }
            }
            None => {
                let carried_by = model::store::carriers_of(store, project, &blocker.subject, i64::MAX);
                machine.points.push(MachinePoint { id: point.id, blocker, rules: Vec::new(), carried_by })
            }
        }
    }

    // THE DISPUTES TO VERIFY: every unanswered dispute written since the
    // project's previous report, or left over from the previous list, capped
    // like the batch. The rest are named so the next start lists them first.
    let carried = model::store::previous_evaluation_start(store, project, start.seq)
        .and_then(|previous| previous.frozen.machine)
        .map(|previous| previous.disputes_later_ids)
        .unwrap_or_default();
    let disputes = model::store::unverified_disputes(store, project, start.frozen.prev_report_seq, &carried);
    crate::trace::point("pass: disputes read");
    machine.disputes_later_ids = disputes.iter().skip(model::store::EVALUATION_DISPUTE_LIST).map(|d| d.id.clone()).collect();
    machine.disputes = disputes.into_iter().take(model::store::EVALUATION_DISPUTE_LIST).collect();

    // THOR'S HEALTH AND THE REFUSAL OUTCOMES known at the start, frozen here so
    // the start note shows them and the agent can act before it files.
    // A failure recorded before THOR classified them is asked of its
    // transcript again, so a sleep is not listed as THOR's.
    let host_wide = crate::attest::host_wide_recorded_faults(
        store,
        start.frozen.prev_report_seq,
        start.frozen.started_seq,
        crate::claude_dirs::projects_dir().as_deref(),
    );
    crate::trace::point("pass: transcript faults read");
    machine.signals = Some(model::store::signals_so_far_of(
        store,
        Some(project),
        start.frozen.prev_report_seq,
        start.frozen.started_seq,
        &host_wide,
    ));

    crate::trace::point("pass: signals computed");
    // THE FALSE-BLOCK SWEEP (`crate::sweep`): the rules that would refuse real
    // calls of the last 30 days that ran fine, from a short incremental pass
    // over the record of real calls (what it does not reach, the next start,
    // doctor or `serve sweep` carries on). Frozen with the signals. The
    // proxy above cannot see a false block that was walked around without
    // weakening the rule, so its line says where this one is.
    if let Some(signals) = machine.signals.as_mut() {
        let (hits, more, covered) = crate::sweep::for_evaluation(store, sweep_budget());
        signals.sweep = hits;
        signals.sweep_more = more;
        signals.sweep_partial = !covered.complete;
        if let Some(clause) = crate::sweep::proxy_clause(&signals.sweep, signals.sweep_more) {
            signals.refusals.push(' ');
            signals.refusals.push_str(&clause);
        }
    }

    crate::trace::point("pass: sweep done");
    // WHAT A RULE LET THROUGH ON THE OWNER'S OWN WORDS (`crate::owner_asked`) since the previous
    // report, every project's: the list is the owner's protection, so the first evaluation
    // after one shows it, the newest first.
    if let Some(signals) = machine.signals.as_mut() {
        let mut passes = crate::owner_asked::passes(store, start.frozen.prev_report_seq, start.frozen.started_seq);
        passes.reverse();
        signals.owner_asked_more = passes.len().saturating_sub(model::store::OWNER_ASKED_LISTED);
        signals.owner_asked = passes.iter().take(model::store::OWNER_ASKED_LISTED).map(crate::owner_asked::line).collect();
    }

    crate::trace::point("pass: owner asked read");
    let of = |outcome: MachineOutcome| -> Vec<String> {
        machine.items.iter().filter(|i| i.outcome == outcome).map(|i| i.id.clone()).collect()
    };
    let needing = of(MachineOutcome::NeedsAgent);
    let naming = of(MachineOutcome::A4Only);
    let batch: Vec<String> = needing.iter().take(model::store::EVALUATION_TEETH_BATCH).cloned().collect();
    let a4_list: Vec<String> = naming.iter().take(model::store::EVALUATION_A4_LIST).cloned().collect();
    Passed { batch_later: needing.len() - batch.len(), batch, a4_list, machine }
}

/// The place a pinned standing rule is logged at when a session starts.
const SESSION_START_PLACE: &str = "session start";

/// The longest stretch of the owner's prompt a "(prompt) word" place carries.
pub const PROMPT_EXCERPT_CHARS: usize = 80;

/// A firing from a typed prompt is logged as "(prompt) word" only: the log
/// keeps none of the owner's text, and neither does any record built from it
/// (the start record and its frozen places included). After a context summary
/// the session then cannot tell whether the item belonged there. So, at
/// RENDER time only, a short excerpt of the prompt around the matched word is
/// read from the real-call record's replies (`corpus::ReplyRow::prompt`,
/// already passed through `deliver::redact_secrets` and pruned after 30 days)
/// of the same session. A place with no such prompt left on record shows
/// nothing extra.
pub fn prompt_excerpt_for_place(replies: &[crate::corpus::ReplyRow], session: &str, place: &str) -> Option<String> {
    let words = place.strip_prefix("(prompt) ")?;
    let session: String = session.chars().take(8).collect();
    replies.iter().rev().filter(|r| r.s == session).find_map(|r| {
        words.split(',').map(str::trim).filter(|w| !w.is_empty()).find_map(|w| prompt_excerpt(&r.prompt, w))
    })
}

/// Fill the never-stored `Firings::excerpts` of `start` for display.
pub fn fill_prompt_excerpts(store: &EventStore, start: &mut EvaluationStart) {
    let Some(db) = store.path() else { return };
    if !start.frozen.fired.values().any(|f| f.triggers.iter().any(|t| t.starts_with("(prompt) "))) {
        return;
    }
    let replies = crate::corpus::load_replies(&db, crate::time::now_unix());
    let session = start.frozen.session.clone();
    for firings in start.frozen.fired.values_mut() {
        // An item served in another session reads from THAT session's prompts.
        let sessions = firings.sessions.clone();
        firings.excerpts = firings
            .triggers
            .iter()
            .enumerate()
            .map(|(i, t)| prompt_excerpt_for_place(&replies, sessions.get(i).unwrap_or(&session), t))
            .collect();
    }
}

/// At most `PROMPT_EXCERPT_CHARS` characters of `prompt` around the first
/// (case-blind) `word`, on one line, with "..." where it was cut.
fn prompt_excerpt(prompt: &str, word: &str) -> Option<String> {
    let flat: Vec<char> = prompt.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let lower: Vec<char> = flat.iter().map(|c| c.to_ascii_lowercase()).collect();
    let needle: Vec<char> = word.chars().map(|c| c.to_ascii_lowercase()).collect();
    if needle.is_empty() || needle.len() > lower.len() {
        return None;
    }
    let at = (0..=lower.len() - needle.len()).find(|&i| lower[i..i + needle.len()] == needle[..])?;
    let room = PROMPT_EXCERPT_CHARS.saturating_sub(needle.len());
    let start = at.saturating_sub(room / 2);
    let end = (start + PROMPT_EXCERPT_CHARS).min(flat.len());
    let start = end.saturating_sub(PROMPT_EXCERPT_CHARS).min(start);
    let body: String = flat[start..end].iter().collect();
    Some(format!("{}{}{}", if start > 0 { "..." } else { "" }, body, if end < flat.len() { "..." } else { "" }))
}

/// Whether a recorded place reads as the NAME OF A TOOL (`Agent`, `Artifact`,
/// `mcp__thor__remember`): one word with no path or option marks, starting with
/// a capital letter or `mcp__`. A bare lower-case command word is not one.
fn looks_like_a_tool_name(place: &str) -> bool {
    let word = !place.is_empty() && place.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == ':');
    word && (place.starts_with("mcp__") || place.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
}

/// An excerpt of a call as it is shown: one line, secrets blanked, at most 120 characters.
fn call_excerpt(raw: &str) -> String {
    let one_line = crate::inventory::redact(&raw.split_whitespace().collect::<Vec<_>>().join(" "));
    match one_line.chars().count() > 120 {
        true => format!("{}...", one_line.chars().take(120).collect::<String>()),
        false => one_line,
    }
}

/// The line under one judgement item: how often it fired in this session and
/// where, newest place first - at most `per_item` places.
pub fn fired_line(fired: Option<&model::store::Firings>, per_item: usize) -> String {
    match fired {
        Some(f) if f.elsewhere => {
            let when = f.last_date.as_deref().map(|d| format!(", last on {d}")).unwrap_or_default();
            let places = f
                .triggers
                .iter()
                .enumerate()
                .take(per_item)
                .map(|(i, t)| match f.excerpts.get(i).and_then(|e| e.as_deref()) {
                    Some(excerpt) => format!("'{t}' - \"{}\"", crate::inventory::redact(excerpt)),
                    None => format!("'{t}'"),
                })
                .collect::<Vec<_>>()
                .join(" | ");
            let shown = || f.triggers.iter().take(per_item);
            let advice = if shown().any(|t| t == SESSION_START_PLACE) {
                // A pinned standing rule is served at every session start: no
                // other session is needed to judge whether it belongs there.
                "That place is the session start: it was shown as a standing rule at the start of that session. The question is \
                 whether it still belongs at EVERY session start - judge that from its own text and the owner's rules, no other \
                 session is needed; mark it as noise if it should not be pinned"
                    .to_string()
            } else if let Some(words) = shown().find_map(|t| t.strip_prefix("(prompt) ")) {
                let excerpt = match f.excerpts.iter().take(per_item).flatten().next() {
                    Some(_) => "the owner's prompt around them is quoted above",
                    None => "the prompt itself is no longer on record",
                };
                format!(
                    "That place is a typed prompt of the owner: the words '{words}' of it reached this item ({excerpt}). Judge \
                     whether it belonged to a prompt about that; if that is not enough to judge it, skip it with the not-judgeable tag"
                )
            } else if let Some((at, tool)) = shown().enumerate().find(|(_, t)| looks_like_a_tool_name(t)) {
                // A tool call with no command and no file (an Agent or MCP
                // call) fired it by the tool's name: that name and the date are
                // all the serving record holds, plus an excerpt when it has one.
                let excerpt = f
                    .excerpts
                    .get(at)
                    .and_then(|e| e.as_deref())
                    .map(|e| format!(" and an excerpt of the call: \"{}\"", call_excerpt(e)))
                    .unwrap_or_else(|| ", and no excerpt of the call".to_string());
                format!(
                    "That place is a call of the tool '{tool}' that carried no command and no file: the serving record holds \
                     the tool's name{excerpt}, and the date above. Judge whether this item belongs at a call of that tool from \
                     its own text; if that is not enough to judge it, skip it with the not-judgeable tag"
                )
            } else if shown().any(|t| t == model::store::FIRED_WITHOUT_TRIGGER) {
                "That firing was recorded by an older build with no place at all: the record holds only the date above, neither \
                 a command, a file nor the tool's name. If that is not enough to judge it, skip it with the not-judgeable tag"
                    .to_string()
            } else {
                "If this place is not enough to judge it, skip it with the not-judgeable tag".to_string()
            };
            format!(
                "\n       fired only in another session of this project: {} time(s){when}; last at: {places}. {advice}",
                f.count
            )
        }
        Some(f) if !f.triggers.is_empty() => {
            let places = f
                .triggers
                .iter()
                .enumerate()
                .take(per_item)
                .map(|(i, t)| match f.excerpts.get(i).and_then(|e| e.as_deref()) {
                    Some(excerpt) => format!("'{t}' - \"{}\"", crate::inventory::redact(excerpt)),
                    None => format!("'{t}'"),
                })
                .collect::<Vec<_>>()
                .join(" | ");
            format!("\n       fired here {} time(s); last at: {places}", f.count)
        }
        Some(f) => format!("\n       fired here {} time(s)", f.count),
        None => "\n       where it fired was not recorded".to_string(),
    }
}

/// The compact line under one judgement item: how often it fired and the last
/// place, cut to 40 characters. Said the same way for a firing here and in
/// another session; what to do about an unclear place is said once for the list.
fn compact_fired_line(fired: Option<&model::store::Firings>) -> String {
    let place = |f: &model::store::Firings| match f.triggers.first() {
        Some(t) if t.chars().count() > 40 => format!(", last at '{}...'", t.chars().take(40).collect::<String>()),
        Some(t) => format!(", last at '{t}'"),
        None => String::new(),
    };
    match fired {
        Some(f) if f.elsewhere => format!(" - fired in another session {} time(s){}", f.count, place(f)),
        Some(f) => format!(" - fired here {} time(s){}", f.count, place(f)),
        None => " - where it fired was not recorded".to_string(),
    }
}

fn quoted(ids: &[String]) -> String {
    ids.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ")
}

/// How much of the start note the session is shown at most, in bytes: Claude
/// Code keeps a hook output over `HOOK_OUTPUT_LIMIT_BYTES` in a file and shows
/// the agent only its first 2 KB, and a cut at that limit lost whole sections
/// without a word (the signals never arrived). The margin
/// is for the cut's own line; what rides in front of the note (the Stop ask,
/// the continue line) is taken off the budget (`start_note_after`).
pub const START_NOTE_BUDGET: usize = 9_300;

/// The sweep's share: `SWEEP_BOX_SECS`, or what is left of the hard limit when that is less.
fn sweep_budget() -> Duration {
    let own = Duration::from_secs(SWEEP_BOX_SECS);
    match HARD_END.with(|c| c.get()) {
        Some(end) => own.min(end.saturating_duration_since(Instant::now())),
        None => own,
    }
}

/// The most seconds an evaluation start spends on the false-block sweep, on
/// top of the machine pass's own time box.
pub const SWEEP_BOX_SECS: u64 = 12;

/// What the note lists in full. Every list shows its first `n` items; the rest
/// are counted and pointed at (`more_line`). `usize::MAX` is the whole list.
#[derive(Clone)]
struct Caps {
    judgement: usize,
    batch: usize,
    a4: usize,
    disputes: usize,
    blocks: usize,
    sweep: usize,
    crowded: usize,
    /// List THOR's own open points one by one, or only count them.
    points: bool,
    /// The compact form of the judgement and the re-read lists: what to do
    /// with an item is said once for the list and each item is one short line
    /// (its id, how often and where it fired last). The first thing given up
    /// when the note is too long: it cuts no item and hides no id.
    compact: bool,
}

impl Caps {
    fn all() -> Self {
        Caps {
            judgement: usize::MAX,
            batch: usize::MAX,
            a4: usize::MAX,
            disputes: usize::MAX,
            blocks: usize::MAX,
            sweep: usize::MAX,
            crowded: usize::MAX,
            points: true,
            compact: false,
        }
    }

    /// Give up the least actionable thing still shown: the open points first
    /// (they need nothing), then the probable false blocks, the A4 list, the
    /// sweep's rules, the disputes, the batch and the judgement - each from its
    /// far end. `false`
    /// when nothing is left to give up.
    fn shrink(&mut self, frozen: &Frozen) -> bool {
        // Take one off a list that shows more than `floor` items.
        fn one_above(cap: &mut usize, len: usize, floor: usize) -> bool {
            let shown = (*cap).min(len);
            if shown <= floor {
                return false;
            }
            *cap = shown - 1;
            true
        }
        let one = |cap: &mut usize, len: usize| one_above(cap, len, 0);
        // SHORTER BEFORE CUT: say it once per list, keep every item and id.
        if !self.compact {
            self.compact = true;
            return true;
        }
        if self.points {
            self.points = false;
            return true;
        }
        let blocks = frozen.machine.as_ref().and_then(|m| m.signals.as_ref()).map_or(0, |s| s.false_blocks.len());
        let sweep = frozen.machine.as_ref().and_then(|m| m.signals.as_ref()).map_or(0, |s| s.sweep.len());
        let disputes = frozen.dispute_list().len();
        // The sweep's rules and the disputes are both things the report is
        // held to: neither is cut to nothing while the other still shows two.
        one(&mut self.blocks, blocks)
            || one(&mut self.a4, frozen.a4_list().len())
            || one_above(&mut self.sweep, sweep, 3)
            || one_above(&mut self.disputes, disputes, 2)
            || one_above(&mut self.sweep, sweep, 1)
            || one_above(&mut self.disputes, disputes, 1)
            || one(&mut self.batch, frozen.batch().len())
            || one(&mut self.crowded, frozen.outranked.len())
            || one(&mut self.sweep, sweep)
            || one(&mut self.disputes, disputes)
            || one(&mut self.judgement, frozen.judgement.len())
    }
}

/// The line that stands where a list was cut: how many items it holds back and
/// where the whole note is. Never a silent cut.
fn more_line(held_back: usize, record: &str) -> String {
    format!(
        "\n      {held_back} more item(s) of this list are NOT shown here, to keep this note under the size Claude Code shows \
         whole - read them in the whole note: mcp__thor__get(id: \"{record}\")."
    )
}

/// The start note whole: N, and the lists with the exact call that settles
/// each item. It is the start record's own text, kept on the log in full
/// (`mcp__thor__get` on the record shows it). Rendered from the frozen lists
/// alone, so the note and the record can never name different items.
pub fn render_start_note(id: &str, frozen: &Frozen) -> String {
    render_note(id, frozen, &Caps::all())
}

/// The start note as the session is shown it: the whole note when it fits
/// `START_NOTE_BUDGET`, else with the least actionable items left out, from the
/// far end of each list, each cut saying how many it held back and where the
/// whole note is. What the session must act on comes first and a cut never
/// takes an item without saying so.
pub fn render_start_note_within(id: &str, frozen: &Frozen, budget: usize) -> String {
    let (note, _) = fit_note(id, frozen, budget);
    note
}

/// The note that fits `budget`, and the caps it took to fit.
fn fit_note(id: &str, frozen: &Frozen, budget: usize) -> (String, Caps) {
    let mut caps = Caps::all();
    loop {
        let note = render_note(id, frozen, &caps);
        if note.len() <= budget || !caps.shrink(frozen) {
            return (note, caps);
        }
    }
}

/// The lists of items that NEED ACTION which the start note, fitted to
/// `budget`, leaves out in part: "judgement", "batch", "A4 list" or
/// "disputes". The open points and the probable false blocks need nothing and
/// are not counted. Used by `thor_bugs`: a note that cannot show what it asks
/// for is a defect of THOR's, not of the user's work.
pub fn lists_cut(id: &str, frozen: &Frozen, budget: usize) -> Vec<&'static str> {
    let (_, caps) = fit_note(id, frozen, budget);
    let mut cut = Vec::new();
    if frozen.judgement.len() > caps.judgement {
        cut.push("judgement");
    }
    if frozen.batch().len() > caps.batch {
        cut.push("batch");
    }
    if frozen.a4_list().len() > caps.a4 {
        cut.push("A4 list");
    }
    if frozen.dispute_list().len() > caps.disputes {
        cut.push("disputes");
    }
    if frozen.outranked.len() > caps.crowded {
        cut.push("crowded places");
    }
    cut
}

/// The lists `lists_cut` names, but only when the cut is NOT a deliberate one:
/// a cut with the whole note on the record (every id of the lists in it) and a
/// pointer to it in the shown note is how the note is meant to work. What is
/// left is a real defect of THOR's: the shown note has no pointer, or the whole
/// note does not hold an item of the lists.
pub fn lists_cut_without_a_way_to_the_rest(id: &str, frozen: &Frozen, budget: usize) -> Vec<&'static str> {
    let cut = lists_cut(id, frozen, budget);
    if cut.is_empty() {
        return cut;
    }
    let shown = render_start_note_within(id, frozen, budget);
    let whole = render_start_note(id, frozen);
    let ids = frozen
        .judgement
        .iter()
        .map(String::as_str)
        .chain(frozen.batch().iter().map(String::as_str))
        .chain(frozen.a4_list().iter().map(String::as_str))
        .chain(frozen.dispute_list().iter().map(|d| d.id.as_str()));
    match way_to_the_rest_is_missing(&shown, &whole, id, ids) {
        true => cut,
        false => Vec::new(),
    }
}

/// Whether a cut note leaves the session no way to the rest: the shown note
/// does not point at the record (`mcp__thor__get(id: "<record>")`), or the
/// whole note does not hold one of the listed ids.
fn way_to_the_rest_is_missing<'a>(shown: &str, whole: &str, record: &str, ids: impl Iterator<Item = &'a str>) -> bool {
    let pointer = format!("mcp__thor__get(id: \"{record}\")");
    !shown.contains(&pointer) || ids.into_iter().any(|item| !whole.contains(&format!("'{item}'")))
}

/// Whether the evaluation has nothing on any of its lists: THOR has finished
/// deciding, and there is no item to judge, no batch, no A4 list, no dispute,
/// no sweep item or probable false block, no crowded place, no open point, and
/// no hook failure or version skew to report. Such an evaluation is filed at
/// once with a one-line report.
pub fn nothing_to_do(frozen: &Frozen) -> bool {
    only_light_lists(frozen) && frozen.judgement.is_empty() && frozen.reread.is_empty() && !has_said(frozen)
}

fn has_said(frozen: &Frozen) -> bool {
    frozen.said.as_ref().is_some_and(|s| s.total > 0)
}

/// THOR has finished deciding and every list except the three light ones
/// (judgement, pinned re-read, owner messages) is empty, with quiet signals.
fn only_light_lists(frozen: &Frozen) -> bool {
    let Some(machine) = frozen.machine.as_ref().filter(|_| frozen.decided()) else { return false };
    let quiet_signals = machine.signals.as_ref().is_none_or(|s| {
        s.sweep.is_empty()
            && s.false_blocks.is_empty()
            && s.owner_asked.is_empty()
            && s.hook_failures == 0
            && s.skew_events == 0
            && s.host_wide_failures == 0
    });
    frozen.batch().is_empty()
        && frozen.a4_list().is_empty()
        && frozen.dispute_list().is_empty()
        && frozen.outranked.is_empty()
        && frozen.open_points.is_empty()
        && machine.points.is_empty()
        && quiet_signals
}

/// Whether the evaluation is a SHORT one: something to judge, a pinned note to
/// re-read and/or owner messages are on its lists, and nothing else is.
pub fn short_evaluation(frozen: &Frozen) -> bool {
    only_light_lists(frozen) && !nothing_to_do(frozen)
}

/// The line the Stop ask carries for a short evaluation: the complete steps,
/// in the order the filing gate checks them, so the routine file is not read.
/// `None` when the evaluation is not short.
pub fn short_evaluation_line(frozen: &Frozen) -> Option<String> {
    if !short_evaluation(frozen) {
        return None;
    }
    let report_id = report_id_named(frozen);
    let project = &frozen.project;
    let mut steps: Vec<String> = Vec::new();
    if !frozen.judgement.is_empty() {
        steps.push(format!(
            "For EACH item to judge in the note below: mcp__thor__get(id: \"<id>\", fired: true), check it is still TRUE \
             (revise it if not), then mcp__thor__mark(id: \"<id>\") if it belonged where it fired, or \
             mcp__thor__mark(id: \"<id>\", noise: true) if not. If you cannot judge one honestly, add the tag '{}<id>:<reason>' \
             to the report instead.",
            model::store::NOT_JUDGEABLE_TAG_PREFIX
        ));
    }
    if !frozen.reread.is_empty() {
        steps.push(
            "For EACH pinned note to re-read: mcp__thor__get(id: \"<id>\"), then mcp__thor__mark(id: \"<id>\") if it is still \
             right, or mcp__thor__revise(id: \"<id>\", text: \"<its text made right, or shorter>\"). Never unpin it, never mark it noise."
                .to_string(),
        );
    }
    if let Some(said) = frozen.said.as_ref().filter(|s| s.total > 0) {
        steps.push(format!(
            "Run `{}`, read every line, store what should hold later (mcp__thor__lookup first, then mcp__thor__remember or \
             mcp__thor__revise), and write a line `MISTAKES:` in the report with one line per mistake (`MISTAKES: none` if none).",
            said.command
        ));
    }
    steps.push(format!(
        "Ask yourself: what would you change about THOR, from what happened in this project? Every answer is fixed now \
         (what changed), a line `{}` in the report (one line per change to THOR; example: `{}`), or one-off (which \
         circumstance, and why it is gone). With nothing to change, write `THOR-CHANGE: none`; the report is refused \
         without one of these lines.",
        model::store::THOR_CHANGE_FORMAT,
        model::store::THOR_CHANGE_EXAMPLE
    ));
    steps.push("End the turn once, so THOR can check your calls; the report is refused before that.".to_string());
    steps.push(format!(
        "File the report: mcp__thor__remember(id: \"{report_id}\", kind: \"report\", project: \"{project}\", \
         tags: [\"evaluation-report\"], text: \"<your summary in plain words: what you judged, re-read or stored, and \
         the THOR-CHANGE line>\")."
    ));
    let numbered: Vec<String> = steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
    Some(format!(
        "[THOR] THIS EVALUATION IS SHORT (only items to judge, pinned notes to re-read and/or owner messages; no batch, A4 \
         list, dispute, sweep item, crowded place or open point), so you do not have to read the routine file. Do these in \
         order, with the THOR tools themselves (a call from a shell or a script settles nothing): {} THOR writes the \
         machine section of the report itself, and the turn cannot end until a report that counts is on file.",
        numbered.join(" ")
    ))
}

/// The words that tell the session to read the routine file, up to the place
/// the short path replaces them (see `ask_with_note`).
fn without_routine(ask: &str) -> String {
    const FROM: &str = "before you finish: ";
    const TO: &str = " A turn cannot end";
    match (ask.find(FROM), ask.find(TO)) {
        (Some(a), Some(b)) if a + FROM.len() <= b => {
            format!("{}the steps are below.{}", &ask[..a + FROM.len()], &ask[b..])
        }
        _ => ask.to_string(),
    }
}

/// The day (`YYYY-MM-DD`) the evaluation started.
fn start_date(frozen: &Frozen) -> String {
    crate::time::iso8601_from_unix(frozen.started_unix).chars().take(10).collect()
}

/// The id every text names for this evaluation's report: the first free id
/// at the start (`Frozen::report_id`), or the plain `eval-<project>-<date>`
/// for a record written before that field existed.
pub fn report_id_named(frozen: &Frozen) -> String {
    match frozen.report_id.is_empty() {
        true => format!("eval-{}-{}", frozen.project, start_date(frozen)),
        false => frozen.report_id.clone(),
    }
}

/// The first free report id RIGHT NOW for `frozen`'s evaluation: what a Stop
/// that holds the turn names, so a record that predates `Frozen::report_id`
/// is not told an id an earlier report already holds.
pub fn free_report_id_now(store: &EventStore, frozen: &Frozen) -> String {
    model::store::free_evaluation_report_id(store, &frozen.project, &start_date(frozen))
}

/// The day (`YYYY-MM-DD`) the evaluation `frozen` records started: the date
/// part of every report id it names.
pub fn started_on(frozen: &Frozen) -> String {
    start_date(frozen)
}

/// The first line of the Stop ask and of the start note when `nothing_to_do`:
/// says so, gives the one call that files the report at once, and says the
/// routine file does not have to be read for it. `None` when something is on
/// a list. The guarantees stay: the report is filed with the THOR tool, THOR
/// writes the machine section itself, and the turn is held until a report that
/// counts is on file.
pub fn nothing_to_do_line(frozen: &Frozen) -> Option<String> {
    if !nothing_to_do(frozen) {
        return None;
    }
    let report_id = report_id_named(frozen);
    let project = &frozen.project;
    Some(format!(
        "[THOR] NOTHING IS ON THIS EVALUATION'S LISTS (no item to judge, no pinned note to re-read, no teeth batch, no A4 list, no dispute, no sweep item, \
         no crowded place, no open point), so you do not have to read the routine file for it. File the report at once with \
         the THOR tool: mcp__thor__remember(id: \"{report_id}\", kind: \"report\", project: \"{project}\", \
         tags: [\"evaluation-report\"], text: \"<one or two plain sentences: nothing was on the lists, so nothing was judged \
         or repaired>\"). THOR writes the machine section of the report itself, and the turn cannot end until a report \
         that counts is on file."
    ))
}

fn render_note(id: &str, frozen: &Frozen, caps: &Caps) -> String {
    let mut out = nothing_to_do_line(frozen).map(|line| format!("{line}\n\n")).unwrap_or_default();
    out.push_str(&format!(
        "[THOR] The evaluation of '{}' started at log position {} ({}, {}; THOR's record '{id}'). The lists its report \
         is held to are fixed now: nothing that fires or is written later joins them.",
        frozen.project,
        frozen.started_seq,
        frozen.started_by,
        crate::time::iso8601_from_unix(frozen.started_unix)
    ));

    out.push_str("\n\n1. JUDGEMENT - ");
    if frozen.judgement.is_empty() {
        out.push_str("no item that fired in this session, or in another session of this project, owes a verdict, so the report is held to no judgement.");
    } else {
        // WHERE IT FIRED, under each item: the last distinct places
        // this session served it, frozen with the list. A long list shows one
        // place per item, so the note stays bounded.
        let per_item = if frozen.judgement.len() > model::store::FIRED_FULL_LIST_MAX { 1 } else { model::store::FIRED_TRIGGERS };
        let how_to_judge = if caps.compact {
            "Under each one is how often and where it fired last (mcp__thor__get(id: \"<id>\", fired: true) shows its recent \
             firings). For EACH one: first check it is still TRUE (revise it if the code says otherwise - a repair, not noise), \
             then mcp__thor__mark(id: \"<id>\") if it belonged where it fired, or mcp__thor__mark(id: \"<id>\", noise: true) \
             if not. Use the THOR tool itself - a verdict from a shell, a script or another session settles nothing:"
                .to_string()
        } else {
            format!(
                "Under each one is where it fired (here or in the other session; its last {per_item} distinct place(s); \
                 mcp__thor__get(id: \"<id>\", fired: true) shows its recent firings). Judge each one by whether it \
                 belonged THERE, with the THOR tool itself - a verdict from a shell, a script or another session settles \
                 nothing:"
            )
        };
        let basis = match caps.compact {
            true => format!("; {} more wait for the next evaluation", frozen.judgement_later),
            false => format!(
                " (a fact counts once per session; the most-served first, a quarter of what could be listed - at least {} \
                 and at most {} per evaluation - the ones this session saw fire ahead of the rest; {} more wait for the \
                 next evaluation)",
                model::store::EVALUATION_JUDGEMENT_LIST_MIN,
                model::store::EVALUATION_JUDGEMENT_LIST_MAX,
                frozen.judgement_later
            ),
        };
        out.push_str(&format!(
            "{} item(s) that fired in this session, or in another session of this project, and had fired in {}+ \
             sessions since their last verdict{basis}{ids}. {how_to_judge}",
            frozen.judgement.len(),
            model::store::JUDGEMENT_DEBT_AFTER,
            // The short form lists each id once, on its own line; only a cut list keeps the ids up here.
            ids = match caps.compact && caps.judgement >= frozen.judgement.len() {
                true => String::new(),
                false => format!(": {}", quoted(&frozen.judgement)),
            }
        ));
        for item in frozen.judgement.iter().take(caps.judgement) {
            if caps.compact {
                out.push_str(&format!("\n   - '{item}'{}", compact_fired_line(frozen.fired.get(item))));
                continue;
            }
            // CHECK TRUTH FIRST, on every line: field test 2 saw
            // ten verdicts given in five seconds with no look at whether the
            // items were still true; the advice stood once, above the list.
            out.push_str(&format!(
                "\n   - '{item}': first check it is still TRUE (revise it if the code says otherwise - a repair, not noise), \
                 then mcp__thor__mark(id: \"{item}\") if it belonged where it fired, or \
                 mcp__thor__mark(id: \"{item}\", noise: true) if not"
            ));
            out.push_str(&fired_line(frozen.fired.get(item), per_item));
        }
        if frozen.judgement.len() > caps.judgement {
            out.push_str(&more_line(frozen.judgement.len() - caps.judgement, id));
        }
        out.push_str(&format!(
            "\n   If you cannot judge one honestly, do not guess: add the tag '{}<id>:<reason>' to the report instead.",
            model::store::NOT_JUDGEABLE_TAG_PREFIX
        ));
    }

    // THE PINNED NOTES TO RE-READ: shown only when the evaluation
    // listed any. A re-read, never an unpin.
    if !frozen.reread.is_empty() {
        out.push_str(&format!(
            "\n\n1b. PINNED NOTES TO RE-READ - {} pinned note(s) (at most {} per evaluation, the ones re-read longest ago, \
             none within {} days of its last re-read): {}. A pinned note is the owner's standing choice, so it is RE-READ \
             here and never unpinned. {why}For each one: read it (mcp__thor__get(id: \"<id>\")), check it against the \
             code or the facts it is about, and do exactly ONE of two things with the THOR tool itself:",
            frozen.reread.len(),
            model::store::EVALUATION_REREAD_LIST,
            model::store::REREAD_MIN_DAYS,
            quoted(&frozen.reread),
            why = match caps.compact {
                true => "",
                false => "WHAT THIS MEANS: it is served at every session start, and nobody has looked at it for a while. ",
            }
        ));
        if caps.compact {
            // The ids stand in the list above; the two calls are said once.
            out.push_str(
                "\n   For EACH id: mcp__thor__mark(id: \"<id>\") if it is still right and still needed at every session \
                 start, or mcp__thor__revise(id: \"<id>\", text: \"<its text made right, or shorter>\")",
            );
        } else {
            for item in &frozen.reread {
                out.push_str(&format!(
                    "\n   - '{item}': mcp__thor__mark(id: \"{item}\") if it is still right and still needed at every session \
                     start, or mcp__thor__revise(id: \"{item}\", text: \"<its text made right, or shorter>\")"
                ));
            }
        }
        out.push_str(
            "\n   If you think one should not be pinned at all, say so in your report for the owner and leave it pinned: do \
             not unpin it, and do not mark it noise (that is refused). A tag, a reason or an unpin settles nothing. The \
             report is held until each one has a mark or a rewrite, and a mark or a revise of this turn counts once the \
             turn has ended.",
        );
    }

    out.push_str("\n\n2. TEETH - ");
    let machine = frozen.machine.as_ref().filter(|_| frozen.decided());
    match machine {
        None => out.push_str(&format!("{}.", model::store::STILL_DECIDING)),
        Some(machine) => {
            teeth_section(&mut out, id, frozen, machine, caps);
            disputes_section(&mut out, id, machine, caps);
            if let Some(signals) = machine.signals.as_ref().filter(|s| !s.sweep.is_empty()) {
                sweep_section(&mut out, id, signals, caps);
            }
            crowded_section(&mut out, id, frozen, caps);
            said_section(&mut out, frozen, caps);
        }
    }

    // WHAT NEEDS NO ACTION COMES LAST: the signals ask for a line in the
    // report and the open points for nothing, so a cut at the end of the note
    // never takes an item the session must act on.
    if let Some(signals) = machine.and_then(|machine| machine.signals.as_ref()) {
        signals_section(&mut out, id, signals, caps);
    }
    out.push_str("\n\n4. OPEN POINTS - ");
    open_points_section(&mut out, frozen, caps);
    out
}

/// Section 2 of the start note once the machine pass has finished: what THOR
/// decided itself, then the two lists that are the agent's, each item with
/// its reason and its exact call.
fn teeth_section(out: &mut String, record: &str, frozen: &Frozen, machine: &MachinePass, caps: &Caps) {
    let reached = machine.items.len();
    if reached == 0 && machine.not_reached == 0 {
        out.push_str("no rule of this project is owed a verdict from THOR's trial.");
        return;
    }
    // The rules tried include the ones that belong to no project: say so, so the
    // "of this project" count is not inflated by them.
    let tried = if machine.projectless == 0 {
        format!("{reached} old rule(s) of this project")
    } else {
        format!(
            "{} old rule(s) of this project and {} with no project ({reached} in all)",
            reached - machine.projectless.min(reached),
            machine.projectless
        )
    };
    // Only the outcomes that happened are named: the zero ones are the least
    // actionable words of the note.
    let outcomes: Vec<String> = [
        (machine.bites, "bite and are on the rule track now"),
        (machine.notes, "became a note"),
        (machine.pending_hung, "pending check(s) hung"),
        (machine.blocked, "held by a blocker only the owner can lift (see 4)"),
        (machine.needs_agent + machine.a4_only, "need you"),
        (machine.left_as_they_were(), "tried again and left as they were"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    let outcomes = if outcomes.is_empty() { "nothing needed a change".to_string() } else { outcomes.join(", ") };
    out.push_str(&format!(
        "THOR tried {tried} itself at the start (time box {} s): {outcomes}; not reached this time: {}{}",
        machine.box_secs,
        machine.not_reached,
        match machine.not_reached {
            0 => ".".to_string(),
            n => format!(
                " - the time box ended before THOR reached {n} old rule(s); they are not owed in this evaluation and they \
                 lead the next start."
            ),
        }
    ));
    let hung: Vec<String> =
        machine.items.iter().filter(|i| i.outcome == MachineOutcome::PendingHung).map(|i| i.id.clone()).collect();
    if !hung.is_empty() {
        out.push_str(&format!("\n   pending checks hung: {}.", quoted(&hung)));
    }
    let line = |id: &String| {
        let item = machine.items.iter().find(|i| &i.id == id);
        let why = item.map(|i| i.detail.as_str()).unwrap_or("");
        let call = item.and_then(|i| i.call.clone()).unwrap_or_else(|| agent_call(id));
        format!("\n      - '{id}': {}. Call: {call}", why.trim_end_matches('.'))
    };
    let batch = frozen.batch();
    if batch.is_empty() {
        out.push_str("\n   a. THE BATCH - no rule needs a fix from you.");
    } else {
        out.push_str(&format!(
            "\n   a. THE BATCH - {} rule(s) that need a fix only you can make (at most {}): {}. Make the fix each \
             line names with the call shown; THOR tries the rule again and answers rule, note, or what is still \
             missing. An item is done when it answers rule or note. A tag, a reason or an open point settles nothing:",
            batch.len(),
            model::store::EVALUATION_TEETH_BATCH,
            quoted(batch)
        ));
        batch.iter().take(caps.batch).for_each(|id| out.push_str(&line(id)));
        if batch.len() > caps.batch {
            out.push_str(&more_line(batch.len() - caps.batch, record));
        }
        if frozen.batch_later > 0 {
            out.push_str(&format!(
                "\n      {} more rule(s) need the same and are not this evaluation's: a later one starts with them.",
                frozen.batch_later
            ));
        }
    }
    let a4_list = frozen.a4_list();
    if a4_list.is_empty() {
        out.push_str("\n   b. THE A4 LIST - no rule only lacks the naming of its check's literal.");
    } else {
        out.push_str(&format!(
            "\n   b. THE A4 LIST - {} rule(s) whose check bites and whose text only has to name the check's literal (at \
             most {}): {}. For each one, reword its text so it names the literal - nothing else has to change; the item \
             is done when THOR answers rule:",
            a4_list.len(),
            model::store::EVALUATION_A4_LIST,
            quoted(a4_list)
        ));
        a4_list.iter().take(caps.a4).for_each(|id| out.push_str(&line(id)));
        if a4_list.len() > caps.a4 {
            out.push_str(&more_line(a4_list.len() - caps.a4, record));
        }
        let later = machine.a4_only.saturating_sub(a4_list.len());
        if later > 0 {
            out.push_str(&format!("\n      {later} more rule(s) like these wait for the next evaluation."));
        }
    }
}

/// The exact call that hangs the real check on a disputed rule, in the shape
/// of its first dispute: a command tooth (legitimate_calls, accept_refusing)
/// becomes a forbidden check, a file span (may_change) a contains check. The
/// text is reworded in the same call because a check's literal has to be named
/// in the rule's own text.
fn hang_call(id: &str, first_argument: &str, files: &[String]) -> String {
    let check = match (first_argument, files) {
        ("may_change", [file]) => format!(
            "check_kind: \"contains\", check_path: {}, check_literal: \"<the subject>\"",
            model::store::ascii_json(file)
        ),
        ("may_change", _) => "check_kind: \"contains\", check_path: \"<the file the span is in>\", check_literal: \"<the subject>\"".to_string(),
        _ => "check_kind: \"forbidden\", check_literals: [\"<the subject>\"]".to_string(),
    };
    format!(
        "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded to name the subject>\", {check}, \
         because: \"<only if it drops a quoted form: why, {}+ chars>\")",
        model::store::DISPUTE_REASON_MIN_CHARS
    )
}

/// The exact call that confirms a dispute: the same rule, with the reason
/// restated. The span it names is the one the dispute names, and the reason
/// is asked for in the words of that kind of dispute.
fn confirm_call(id: &str, first_argument: &str, span: &str) -> String {
    let why = match first_argument {
        "may_change" => format!("why {span} may change"),
        "accept_refusing" => format!("why refusing {span} is the intent"),
        _ => format!("why {span} is legitimate"),
    };
    format!("mcp__thor__revise(id: \"{id}\", because: \"<{why}, {}+ chars>\")", model::store::DISPUTE_REASON_MIN_CHARS)
}

/// Item c of section 2 of the start note: the disputes the agent verifies
/// (`MachinePass::disputes`). Every line says what the item means, the exact
/// calls and when it is done - a signal without those makes an agent guess.
fn disputes_section(out: &mut String, record: &str, machine: &MachinePass, caps: &Caps) {
    let list = &machine.disputes;
    if list.is_empty() {
        out.push_str("\n   c. DISPUTES TO VERIFY - no rule stored by dispute since the previous evaluation waits to be verified.");
        return;
    }
    let ids: Vec<String> = list.iter().map(|d| d.id.clone()).collect();
    out.push_str(&format!(
        "\n   c. DISPUTES TO VERIFY - {} rule(s) stored by dispute (legitimate_calls, may_change or accept_refusing) since \
         the previous evaluation and not verified yet (at most {}): {}. WHAT THIS MEANS: the writer called the tooth THOR \
         built from the rule's words wrong, so the rule is a note that can never refuse anything (an audit on \
         2026-10-07 found 7 of 11 such disputes wrong). WHAT TO DO, per rule: open it (mcp__thor__get) and the file or \
         command it is about. If the disputed literal IS the rule's subject, or a better check exists: call 1 (hang \
         it). If it is only an incidental span: call 2 (confirm, with a reason naming what you read; \
         one shorter than {min} characters is refused). WHEN AN ITEM IS DONE: THOR accepted the call (rule or note for call 1, \
         'revised' for call 2). Retracting the rule with a reason also settles an item, only for a rule that is simply \
         wrong; a tag, a note or a line in the report settles nothing, and the report is held until every item is \
         done. EXAMPLE: 'the sensor delay is in microseconds' disputed on \
         'delay': its subject is 'microseconds', so call 1 with check_kind \"contains\", check_path \"sensor.cfg\", \
         check_literal \"microseconds\".",
        list.len(),
        model::store::EVALUATION_DISPUTE_LIST,
        quoted(&ids),
        min = model::store::DISPUTE_REASON_MIN_CHARS
    ));
    for dispute in list.iter().take(caps.disputes) {
        let first = dispute.arguments.first().map(|(name, _)| name.as_str()).unwrap_or("legitimate_calls");
        let span = dispute
            .arguments
            .first()
            .and_then(|(_, values)| values.first())
            .map(|v| format!("'{}'", cut_words(v, 36)))
            .unwrap_or_else(|| "the span".to_string());
        let because = match dispute.because.as_deref().map(|b| cut_words(b, 50)).filter(|b| !b.is_empty()) {
            Some(reason) => format!("writer's reason: '{reason}'"),
            None => "no reason recorded".to_string(),
        };
        out.push_str(&format!(
            "\n      - '{id}': {args}; {because}.\n         Call 1 (hang the check): {hang}\n         \
             Call 2 (confirm the dispute): {confirm}",
            id = dispute.id,
            args = model::store::dispute_in_words(&dispute.arguments),
            hang = hang_call(&dispute.id, first, &dispute.files),
            confirm = confirm_call(&dispute.id, first, &span),
        ));
    }
    if list.len() > caps.disputes {
        out.push_str(&more_line(list.len() - caps.disputes, record));
    }
    if !machine.disputes_later_ids.is_empty() {
        out.push_str(&format!(
            "\n      {} more dispute(s) wait for the next evaluation, which lists them first.",
            machine.disputes_later_ids.len()
        ));
    }
}

/// Item d of section 2 of the start note: the rules the false-block sweep
/// found refusing real calls that ran fine (`crate::sweep`). Only present when
/// there are some. Says what it means, the exact calls, when an item is done
/// and an example - a signal without those makes an agent guess.
fn sweep_section(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    let list = &signals.sweep;
    let ids: Vec<String> = list.iter().map(|h| h.rule.clone()).collect();
    out.push_str(&format!(
        "\n   d. FALSE-BLOCK SWEEP - {} item(s) would refuse or fire on real calls or replies of the last 30 days that ran \
         fine ({}): {}. WHAT THIS MEANS: THOR tried each rule on the calls it recorded; one that refuses what ran \
         fine is probably too wide, and the proxy in 3 cannot see it when the call was walked around. WHAT TO DO, per \
         item: read its example and the rule (mcp__thor__get). Fine call: narrow it with mcp__thor__revise(id: \"<id>\", \
         text: \"<reworded>\", check_kind: \"forbidden\", check_literals: [\"<narrower literal>\"], because: \"<why, \
         {}+ characters>\") or anchor it where it belongs (an answer entry: edit the response rulebook next to the \
         store). Right call: say so in the report, with the id. DONE WHEN: each item has one outcome in your report and \
         a narrowed rule answered rule or note. EXAMPLE: 'no-force-push' refused 'git push --force-with-lease' (ran \
         fine): narrow its literal to --force.",
        list.len() + signals.sweep_more,
        if signals.sweep_partial { "not all of the record is covered yet" } else { "all of the record covered" },
        quoted(&ids),
        model::store::DISPUTE_REASON_MIN_CHARS
    ));
    for hit in list.iter().take(caps.sweep) {
        let what = if hit.kind == "answer" { "fire on" } else { "refuse" };
        out.push_str(&format!(
            "\n      - '{}': would {what} {} of {} real, {} ran fine; e.g. {}",
            hit.rule, hit.refuses, hit.of, hit.ran_fine, hit.example
        ));
    }
    if list.len() > caps.sweep {
        out.push_str(&more_line(list.len() - caps.sweep, record));
    }
    if signals.sweep_more > 0 {
        out.push_str(&format!("\n      {} more are named by `serve sweep`, not here.", signals.sweep_more));
    }
}

/// Item e of section 2 of the start note: the crowded places of the project
/// (`Frozen::outranked`), each with the facts that sit on it. Only present when
/// there are some. Says what it means, the three exits, when an item is done
/// and an example - a signal without those makes an agent guess.
fn crowded_section(out: &mut String, record: &str, frozen: &Frozen, caps: &Caps) {
    let list = &frozen.outranked;
    if list.is_empty() {
        return;
    }
    let max = model::item::MAX_ITEMS;
    out.push_str(&format!(
        "\n   e. CROWDED PLACES - {} place(s) (at most {}) where more than {max} facts apply, so the lowest ranked are \
         outranked and never shown at their moment. WHAT THIS MEANS: a block shows {max} facts at most; a rule that \
         lost its place there is silent exactly when it was written for. WHAT TO DO, per place: read its facts \
         (mcp__thor__get) and do one of three things until it holds {max} or fewer: FOLD - mcp__thor__revise one fact \
         to carry another's point, then mcp__thor__retract the other with a reason naming the survivor; MOVE - \
         mcp__thor__revise one fact's bindings to the narrower file, command or host it is really about; RETRACT - \
         mcp__thor__retract one that is stale, with a reason. A fact with no check gives way before a rule whose check \
         can refuse; never clear a check that is true. A place where every fact is a heavier refusing rule is not \
         listed. DONE WHEN: the place holds {max} or fewer facts; a tag, a reason or a line in the report settles \
         nothing, and the report is held until every place is done. EXAMPLE: 'deploy.sh' holds 6 facts, two of them \
         say the same: revise one to carry both, retract the other, retract a stale third.",
        list.len(),
        model::store::EVALUATION_OUTRANKED_LIST,
    ));
    for place in list.iter().take(caps.crowded) {
        if place.always {
            // The session start block: its limit is bytes, not a count. The ids
            // are the pinned facts it cuts, so the note names a few of them.
            const NAMED: usize = 8;
            let shown = &place.occupants[..place.occupants.len().min(NAMED)];
            let rest = place.occupants.len() - shown.len();
            out.push_str(&format!(
                "\n      - '{}': {} pinned fact(s) do not fit in the {} bytes a session start carries and are cut from \
                 it, so they are never shown there: {}{}. Same three exits (fold, bind one to the command, file, tool \
                 or moment it is about and unpin it, retract a stale one); done when the block fits.",
                place.label(),
                place.occupants.len(),
                model::item::HOOK_OUTPUT_LIMIT_BYTES,
                quoted(shown),
                if rest > 0 { format!(" and {rest} more") } else { String::new() }
            ));
            continue;
        }
        out.push_str(&format!("\n      - '{}': {} facts, {}", place.label(), place.occupants.len(), quoted(&place.occupants)));
    }
    if list.len() > caps.crowded {
        out.push_str(&more_line(list.len() - caps.crowded, record));
    }
}

/// Item f of section 2 of the start note: what the owner typed since the
/// project's previous evaluation (`Frozen::said`). Only present when there is
/// a message. Says what it means, the exact command, what to store, when it is
/// done and an example - a signal without those makes an agent guess.
fn said_section(out: &mut String, frozen: &Frozen, caps: &Caps) {
    let Some(said) = frozen.said.as_ref().filter(|s| s.total > 0) else { return };
    let waiting = match said.waiting() {
        0 => String::new(),
        n => format!(
            "; the print holds the oldest {} and the {n} newer ones wait for the next evaluation (the next window starts \
             after the last message printed, so none is dropped)",
            said.shown
        ),
    };
    let unreadable = match said.unreadable {
        0 => String::new(),
        n => format!(" {n} transcript file(s) could not be read and are not on the list."),
    };
    out.push_str(&format!(
        "\n   f. WHAT WENT WRONG AND WHAT THE OWNER WANTS - {} message(s) the owner typed in this project since {} (short and \
         repeated ones left out, secrets blanked){waiting}.{unreadable} WHAT THIS MEANS: an owner who is new to this never \
         says \"this is a rule\"; they just talk, so the mistakes made and the wishes that should hold later are in these \
         messages, in whatever language, and THOR has no word list to find them with. WHAT TO DO: run `{}` (it prints the \
         list, oldest first, one line each with its date), read every line, then answer three questions. 1. Where did the \
         owner have to correct you, say something twice, or have something undone? Each of those is a mistake. 2. Which of \
         those mistakes would happen again in a new conversation if nothing is stored? For each one, look it up first \
         (mcp__thor__lookup), then store a rule (mcp__thor__remember) or correct the note that should have prevented it \
         (mcp__thor__revise): one fact per note, bound to the file, command or moment it is about, with a falsifier, never \
         a secret. 3. Did the owner say how he wants something done, also for later? Store that the same way. In your \
         report, write a line that starts with `MISTAKES:` and under it one line per mistake: what it was, and the id of \
         the rule that now prevents it, or one sentence on why it needs none (a one-off). With nothing found, write \
         `MISTAKES: none`. DONE WHEN: the print command has run in this session after the start and the line is in your \
         report; THOR checks both and refuses the report without them, but it cannot check the judgement itself.{example}",
        said.total,
        crate::said::date_of_ms(said.since_ms),
        said.command,
        // The example is the first thing the short form leaves out of this item.
        example = match caps.compact {
            true => "",
            false => {
                " EXAMPLE: the owner wrote \"I told you to ask before deleting\" after a file was removed: that is a \
                 mistake; store a rule bound to the delete command, falsifier \"the owner says deleting no longer needs \
                 asking\", and write \"MISTAKES:\" then \"- deleted a file without asking: rule ask-before-delete\"; \
                 \"ok go ahead with that\" is no mistake and no wish."
            }
        }
    ));
}

/// The start note's words about hook failures that were the machine going to
/// sleep or shut down (`model::store::HOST_WIDE_WORDS`): what it means, the one
/// thing to do (nothing), when it is done and an example. `alongside` is true
/// when real THOR failures are on the same line, so the paragraph only adds the
/// difference.
fn host_wide_words(count: usize, alongside: bool) -> String {
    let meaning = if alongside {
        format!(
            " The {count} marked \"{}\" are not launch failures: a hook of another program failed at the same moment with \
             the same exit code. WHAT TO DO FOR THOSE: nothing; leave them out of the numbers you tell the owner about. \
             DONE WHEN: they are not in your launch-failure count.",
            model::store::HOST_WIDE_WORDS
        )
    } else {
        format!(
            "\n      WHAT THIS MEANS: {count} hook(s) {}. A hook of another program failed at the same moment with the same \
             exit code, so Windows was suspending or shutting down and no hook could start; it is not a THOR fault. WHAT TO \
             DO: nothing - do not tell the owner it is a THOR problem and do not count it as a hook launch failure; you may \
             name the number in your report. DONE WHEN: there is nothing left to do. EXAMPLE: \"THOR health: 0 hook launch \
             failures; 3 hooks failed while the machine was going to sleep or shutting down - not THOR, nothing to do.\"",
            model::store::HOST_WIDE_WORDS
        )
    };
    meaning
}

/// Item c of the signals: the calls a rule let through because the owner himself asked for the
/// step, for his list. Silent when there are none.
fn owner_asked_part(out: &mut String, signals: &model::store::SignalsSoFar) {
    if signals.owner_asked.is_empty() {
        return;
    }
    out.push_str(&format!(
        "\n   c. LET THROUGH ON THE OWNER'S OWN WORDS since the previous report ({} call(s)), a list for the owner that only \
         this note holds: a rule refused each of these, the call was repeated with a whole message of the owner quoted, \
         THOR found that message among the last two he typed, and the call went through.",
        signals.owner_asked.len() + signals.owner_asked_more
    ));
    for line in &signals.owner_asked {
        out.push_str(&format!("\n      - {line}"));
    }
    if signals.owner_asked_more > 0 {
        out.push_str(&format!("\n      and {} older one(s) not listed here.", signals.owner_asked_more));
    }
    out.push_str(
        "\n      WHAT THIS MEANS: THOR checked that the quoted words were the owner's own, not that they asked for that \
         step. This list is how he sees it when his words were used for something he did not ask. WHAT TO DO: make no \
         tool call for this. Write one plain line per call in your summary for the owner: what was done, and on which \
         words of his; when his words do not clearly ask for what was done (a bare yes, a message about something \
         else), say so in that line and ask him to check it. DONE WHEN: your \
         report names every call listed here. EXAMPLE: \"A rule that keeps windows hidden let one call through on your \
         words 'open the report in a window': the report was opened in a window.\"",
    );
}

/// Section 3 of the start note: THOR's health and the refusal outcomes known
/// at the start (`MachinePass::signals`), so the agent can act on them before
/// it files. Each says what it means, the exact calls, when it is done and an
/// example, or says there is nothing to do.
fn signals_section(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    out.push_str(match caps.compact {
        true => {
            "\n\n3. SIGNALS BEFORE YOU FILE - two signals from THOR's log since the previous report that counts; the \
             machine section of your filing records them again for this evaluation's own window."
        }
        false => {
            "\n\n3. SIGNALS BEFORE YOU FILE - two signals THOR read from its log, from the previous report that counts up to \
             this start (refusals not yet verified at a Stop are not counted). The machine section of your filing records \
             them again for this evaluation's own window."
        }
    });
    out.push_str(&format!("\n   a. {}", signals.health));
    if signals.hook_failures == 0 && signals.skew_events == 0 && signals.host_wide_failures == 0 {
        out.push_str("\n      Nothing to do here.");
    } else if signals.hook_failures == 0 && signals.skew_events == 0 {
        out.push_str(&host_wide_words(signals.host_wide_failures, false));
    } else {
        out.push_str(
            "\n      WHAT THIS MEANS: a hook launch failure is a THOR hook (guard or Stop) that could not start, so nothing \
             from THOR reached that call; a version-skew event is a filing refused because its tool server was built from \
             another THOR than the checker (the report is on file but does not count). WHAT TO DO: put both numbers, the \
             hook events and the sessions in your report and tell the owner in your summary: after a skew, to restart \
             Claude (the next end-of-turn ask files a new report); after a launch failure, that the named hook needs his \
             attention (exit 66 with no output next to a sleep is the machine, not a broken hook). You cannot restart or \
             repair anything. DONE WHEN: the report holds them and the owner was told. EXAMPLE: \"THOR health: 1 hook \
             launch failure (PreToolUse, exit 126, session 0de7dc52, at 2026-10-06T04:18:30Z) - the owner should look at \
             that hook; 0 version-skew events.\"",
        );
        if signals.host_wide_failures > 0 {
            out.push_str(&host_wide_words(signals.host_wide_failures, true));
        }
    }
    out.push_str(&format!("\n   b. {}", signals.refusals));
    false_blocks_part(out, record, signals, caps);
    owner_asked_part(out, signals);
}

/// What item b of the signals says under its first line: the probable false blocks, each with
/// what to do, or that there is nothing to do.
fn false_blocks_part(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    if signals.false_blocks.is_empty() {
        out.push_str("\n      Nothing to do here.");
        return;
    }
    for block in signals.false_blocks.iter().take(caps.blocks) {
        if caps.compact {
            // The read call is the same for every rule: it is said once below.
            let restore = block.restore.replace(
                "because: \"<why the weakening was a mistake - at least 20 characters>\"",
                "because: \"<why>\"",
            );
            out.push_str(&format!("\n      - {}\n         restore: {restore}", block.line));
            continue;
        }
        out.push_str(&format!(
            "\n      - {}\n         Read: mcp__thor__history(id: \"{}\")\n         If the refusal was right, restore: {}",
            block.line, block.rule, block.restore
        ));
    }
    if signals.false_blocks.len() > caps.blocks {
        out.push_str(&more_line(signals.false_blocks.len() - caps.blocks, record));
    }
    if signals.false_blocks_more > 0 {
        out.push_str(&format!(
            "\n      {} more are not listed here (the {} above are the rules that refused the most calls); every one is listed \
             by running `{}` (the memory path is the one in your hooks). The machine section of your report names up to \
             {} again.",
            signals.false_blocks_more,
            signals.false_blocks.len().min(caps.blocks),
            model::store::doctor_full_command_for(None),
            model::store::FALSE_BLOCKS_LISTED
        ));
    }
    out.push_str(&format!(
        "\n      WHAT THIS MEANS: a refusal counts as a PROBABLE false block when someone other than THOR then retracted the \
         refusing rule or weakened it (cleared or changed its check, lowered its severity, dropped a binding) - a proxy, \
         not a verdict. WHAT TO DO, per rule: {read}, then decide from the refused call and the file or \
         command the rule is about whether it was legitimate. If it WAS, the weakening was right: write in the report \
         the rule id, the refused call and why. If it was NOT, put the rule back with the restore call under it and \
         your own reason of {}+ characters in because (a retracted rule comes back under a NEW id tagged with the old \
         one). If you cannot tell, say so and restore nothing. DONE WHEN: every rule listed has one of those outcomes \
         in your report, and a restore was answered rule or note.{example}",
        model::store::DISPUTE_REASON_MIN_CHARS,
        example = match caps.compact {
            true => "",
            false => {
                " EXAMPLE: 'no-force-push' refused 'git push --force-with-lease origin main', then its check was cleared: \
                 that call is safe, so the report says \"no-force-push refused git push --force-with-lease origin main, \
                 which is safe; clearing its check was right\"."
            }
        },
        read = match caps.compact {
            true => "read it (mcp__thor__history(id: \"<rule>\"))",
            false => "run its Read call",
        }
    ));
}

/// Section 4 of the start note: THOR's own open points (nothing for the
/// agent to do), then the legacy ones an agent filed earlier.
fn open_points_section(out: &mut String, frozen: &Frozen, caps: &Caps) {
    // THOR's own: as the machine pass left them once it has run; before
    // that, the ones that were open at the start.
    let (own, closed): (Vec<String>, Vec<(String, String)>) = match &frozen.machine {
        Some(machine) => (
            machine
                .points
                .iter()
                .map(|p| {
                    // The store-wide point says so: one for every project,
                    // never this project's own.
                    let store_wide = p.id == model::store::GLOBAL_RULES_POINT_ID;
                    let held = match (p.rules.len(), store_wide) {
                        (0, false) => format!("'{}'", p.id),
                        (0, true) => format!("'{}' (one point for the whole memory: the rules with no project)", p.id),
                        (n, false) => format!("'{}' (holds {n} rule(s): {})", p.id, named(&p.rules)),
                        (n, true) => format!(
                            "'{}' (one point for the whole memory: holds {n} rule(s) with no project: {})",
                            p.id,
                            named(&p.rules)
                        ),
                    };
                    match p.carried_by.is_empty() {
                        true => held,
                        false => format!("{held} - owner decides - {}", model::store::carriers_compact(&p.carried_by)),
                    }
                })
                .collect(),
            machine.points_closed.clone(),
        ),
        None => (
            frozen.open_points.iter().filter(|id| model::store::is_machine_point_id(id)).map(|id| format!("'{id}'")).collect(),
            Vec::new(),
        ),
    };
    let legacy: Vec<String> =
        frozen.open_points.iter().filter(|id| !model::store::is_machine_point_id(id)).cloned().collect();
    if own.is_empty() && closed.is_empty() && legacy.is_empty() {
        out.push_str("none.");
        return;
    }
    out.push_str("written and closed by THOR itself; none of them holds this report, and nothing here is for you to do.");
    if !own.is_empty() && caps.points {
        out.push_str(&format!(
            "\n   - THOR's own, open ({}): {}. Each says in its own text what clears it (`get` shows it) and closes \
             itself when its subject settles.",
            own.len(),
            own.join(", ")
        ));
    } else if !own.is_empty() {
        out.push_str(&format!(
            "\n   - THOR's own, open: {} of them, not listed here to keep this note short (`doctor` lists them).",
            own.len()
        ));
    }
    for (id, reason) in &closed {
        out.push_str(&format!("\n   - closed at this start: '{id}' ({reason})."));
    }
    if !legacy.is_empty() {
        out.push_str(&format!(
            "\n   - legacy ({}), filed by an agent before THOR wrote them itself: {}. They settle nothing and hold no \
             filing; doctor lists them for the owner. Retract one with a reason only when what it names is resolved.",
            legacy.len(),
            quoted(&legacy)
        ));
    }
}

/// The start note of `start`, as the session is shown it: rendered from its
/// frozen lists, exactly as when it started, within `START_NOTE_BUDGET`.
pub fn start_note(start: &EvaluationStart) -> String {
    start_note_after(start, 0)
}

/// `start_note` for a text that goes out with `in_front` bytes of other words
/// before it (the Stop ask, the continue line): the same size limit holds for
/// the two together.
pub fn start_note_after(start: &EvaluationStart, in_front: usize) -> String {
    render_start_note_within(&start.id, &start.frozen, START_NOTE_BUDGET.saturating_sub(in_front))
}

/// The Stop ask with the start note beside it. When the evaluation has
/// nothing on its lists (`nothing_to_do_line`), that line comes FIRST, in front
/// of the ask, and is not repeated at the top of the note.
pub fn ask_with_note(ask: &str, start: &EvaluationStart) -> String {
    // A SHORT evaluation: the steps follow the ask (so what the ask opens with
    // stays first) and the ask no longer sends the session to the routine file.
    if let Some(line) = short_evaluation_line(&start.frozen) {
        let ask = without_routine(ask);
        let note = start_note_after(start, ask.len() + line.len() + 4);
        return format!("{ask}\n\n{line}\n\n{note}");
    }
    let front = nothing_to_do_line(&start.frozen);
    let in_front = ask.len() + front.as_ref().map_or(0, |l| l.len() + 2) + 2;
    let note = start_note_after(start, in_front);
    let note = match &front {
        Some(line) => note.strip_prefix(&format!("{line}\n\n")).unwrap_or(&note).to_string(),
        None => note,
    };
    match front {
        Some(line) => format!("{line}\n\n{ask}\n\n{note}"),
        None => format!("{ask}\n\n{note}"),
    }
}

/// The ask of a turn held AGAIN for an evaluation that is already open, in under about 1.2 kB:
/// how many times it was asked and since when, what is still owed in one line each, and the exact
/// call that prints the whole ask and the lists once more. The full text is for the first hold;
/// repeating its 5 to 6 kB at every turn only taught the assistant to skim it.
pub fn short_ask(store: &EventStore, start: &EvaluationStart, asked: u32, since: &str, command: &str) -> String {
    let judgement = model::store::evaluation_judgement_owed(store, start, &[]).owed;
    let reread = model::store::evaluation_reread_owed(store, start).owed;
    let batch = model::store::evaluation_frozen_batch_owed(store, start);
    let disputes = model::store::evaluation_frozen_disputes_owed(store, start);
    let mut owed: Vec<String> = Vec::new();
    if let Some(id) = judgement.first() {
        owed.push(format!("{} item(s) without a verdict, for example '{id}' (mark it, or skip it with a not-judgeable tag)", judgement.len()));
    }
    if let Some(id) = reread.first() {
        owed.push(format!("{} pinned note(s) not re-read, for example '{id}' (get it, then mark it or revise its text)", reread.len()));
    }
    if let Some((id, _)) = batch.first() {
        owed.push(format!("{} rule(s) of the batch still undecided, for example '{id}'", batch.len()));
    }
    if let Some((id, _)) = disputes.first() {
        owed.push(format!("{} dispute(s) not verified, for example '{id}'", disputes.len()));
    }
    // While THOR has not finished its own pass over the old rules the batch is not known yet and
    // a filing is refused, so "nothing is left, file the report" would send the session straight
    // into that refusal.
    let owed = match (start.frozen.decided(), owed.is_empty()) {
        (false, _) => format!("- {}", model::store::STILL_DECIDING),
        (true, true) => "- nothing on the lists is left: file the report".to_string(),
        (true, false) => owed.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n"),
    };
    format!(
        "[THOR] The evaluation of '{}' is still open (started {}) and its report is not filed: asked {asked} time(s), the first {since}. \
         This turn is held for it: file the report in this turn.\nStill owed:\n{owed}\n\
         The whole ask and the lists again: call the Skill tool with skill \"{command}\" (the owner can type /{command}); \
         the evaluation is open, so it starts nothing new.",
        start.frozen.project,
        crate::time::iso8601_from_unix(start.frozen.started_unix),
    )
}

/// What the session is told when it opens the routine while an evaluation
/// of `project` is already open: where, since when, and - when it is this
/// session's own - the start note again.
pub fn continue_note(start: &EvaluationStart, this_session: bool) -> String {
    let when = crate::time::iso8601_from_unix(start.frozen.started_unix);
    if this_session {
        let line = format!(
            "[THOR] an evaluation of {} is already open since log seq {} (started {when} in this session) - continue \
             it: the start note is repeated below.\n\n",
            start.frozen.project, start.frozen.started_seq
        );
        let note = start_note_after(start, line.len());
        format!("{line}{note}")
    } else {
        format!(
            "[THOR] an evaluation of {} is already open since log seq {} (started {when} in another session) - \
             continue it there: nothing was started here.",
            start.frozen.project, start.frozen.started_seq
        )
    }
}

/// What the session is told when it opens the routine while no evaluation
/// of `project` is due and none is open: nothing starts.
pub fn not_due_note(project: &str) -> String {
    format!("[THOR] no evaluation of {project} is due yet - nothing to do.")
}

/// The bare command name at the end of a skill or command reference:
/// `/thor-eval`, `user:thor-eval` and `thor-eval` all read `thor-eval`.
fn command_name(raw: &str) -> &str {
    let raw = raw.trim().trim_start_matches('/');
    raw.rsplit(':').next().unwrap_or(raw)
}

fn is_eval_command(raw: &str, names: &[String]) -> bool {
    let name = command_name(raw);
    names.iter().any(|n| n == name)
}

/// Whether a prompt the owner typed runs the evaluation command: its first
/// word is the command itself, or Claude Code's own expansion of it names it.
/// Never a mere mention further along - "and end with /thor-eval" at the end
/// of a task is a plan for later, not the start of an evaluation.
pub fn prompt_starts_evaluation(prompt: &str, names: &[String]) -> bool {
    let first = prompt.split_whitespace().next().unwrap_or("");
    if first.starts_with('/') && is_eval_command(first, names) {
        return true;
    }
    names.iter().any(|name| prompt.contains(&format!("<command-name>/{name}</command-name>")))
}

/// Whether a tool call opens the evaluation routine: the `Skill` tool naming
/// it, or the older `SlashCommand` tool running it.
pub fn call_starts_evaluation(tool_name: &str, tool_input: Option<&serde_json::Value>, names: &[String]) -> bool {
    let field = match tool_name {
        "Skill" => "skill",
        "SlashCommand" => "command",
        _ => return false,
    };
    tool_input
        .and_then(|input| input.get(field))
        .and_then(|v| v.as_str())
        .and_then(|v| v.split_whitespace().next())
        .is_some_and(|v| is_eval_command(v, names))
}

/// Close the evaluation `start` records as VOID: `outside` is
/// the write to one of its frozen items that came from outside an attested
/// THOR call of it. One more `fact_revised` by `eval-machine` on the start
/// record (`model::store::record_evaluation_void`); from then on it is no
/// longer open, so the next start signal - the next Stop ask - starts a fresh
/// evaluation with a fresh list. Called by the tool server when a filing
/// meets such a write. `None` when the record could not be written (a store
/// held read-only): the filing is refused all the same, and the next filing
/// attempt closes it.
pub fn void(store: &mut EventStore, start: &EvaluationStart, outside: &model::store::FrozenVoid) -> Option<EvaluationStart> {
    model::store::record_evaluation_void(store, eval_machine(), start, outside).ok()
}

#[cfg(test)]
mod pass_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec![EVAL_COMMAND_NAME.to_string(), "t-eval".to_string(), "my-eval".to_string()]
    }

    /// The list of calls a rule let through on the owner's words says what it means, what to do,
    /// when it is done and gives an example; with nothing to list it says nothing at all.
    #[test]
    fn the_calls_let_through_on_the_owners_words_are_listed_with_what_to_do() {
        let mut signals = model::store::SignalsSoFar::default();
        let mut out = String::new();
        owner_asked_part(&mut out, &signals);
        assert!(out.is_empty(), "silent when nothing was let through: {out}");
        signals.owner_asked =
            vec!["'keep-windows-hidden' let this through on 2026-11-30 (session 0b0b0b0b): 'acme-open report.html' - on the owner's words \"open the report\"".to_string()];
        signals.owner_asked_more = 2;
        owner_asked_part(&mut out, &signals);
        for part in [
            "   c. LET THROUGH ON THE OWNER'S OWN WORDS since the previous report (3 call(s))",
            "- 'keep-windows-hidden' let this through",
            "and 2 older one(s) not listed here",
            "WHAT THIS MEANS:",
            "WHAT TO DO:",
            "DONE WHEN:",
            "EXAMPLE:",
        ] {
            assert!(out.contains(part), "missing {part:?} in {out}");
        }
    }

    #[test]
    fn only_the_first_word_of_a_prompt_starts_an_evaluation() {
        assert!(prompt_starts_evaluation("/thor-eval", &names()));
        assert!(prompt_starts_evaluation("/t-eval", &names()));
        assert!(prompt_starts_evaluation("  /my-eval please", &names()));
        assert!(prompt_starts_evaluation("<command-message>x</command-message>\n<command-name>/thor-eval</command-name>", &names()));
        assert!(!prompt_starts_evaluation("Fix the button. End with /thor-eval.", &names()), "a plan for later is not a start");
        assert!(!prompt_starts_evaluation("/thor-evaluate", &names()));
        assert!(!prompt_starts_evaluation("/my-eval", &[EVAL_COMMAND_NAME.to_string()]), "an unlisted name starts nothing");
    }

    #[test]
    fn the_skill_tool_naming_the_routine_starts_an_evaluation() {
        let skill = serde_json::json!({"skill": "thor-eval"});
        assert!(call_starts_evaluation("Skill", Some(&skill), &names()));
        let short = serde_json::json!({"skill": "t-eval"});
        assert!(call_starts_evaluation("Skill", Some(&short), &names()));
        let namespaced = serde_json::json!({"skill": "user:my-eval"});
        assert!(call_starts_evaluation("Skill", Some(&namespaced), &names()));
        let other = serde_json::json!({"skill": "my-brief"});
        assert!(!call_starts_evaluation("Skill", Some(&other), &names()));
        let slash = serde_json::json!({"command": "/thor-eval"});
        assert!(call_starts_evaluation("SlashCommand", Some(&slash), &names()));
        assert!(!call_starts_evaluation("Read", Some(&skill), &names()));
    }

    /// Both built-in names, plus the owner's own name listed beside the store.
    #[test]
    fn both_built_in_names_and_a_listed_one_open_the_routine() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert_eq!(command_names(&db), vec!["thor-eval".to_string(), "t-eval".to_string()], "nothing listed, the two built-in names");
        std::fs::write(extra_names_path(&db), "/my-eval\n\n/t-eval\n").unwrap();
        assert_eq!(command_names(&db), vec!["thor-eval".to_string(), "t-eval".to_string(), "my-eval".to_string()]);
    }

    fn store_with_events(dir: &Path, n: usize) -> (PathBuf, EventStore) {
        let db = dir.join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        for _ in 0..n {
            store.append_event("x", "x", "hook", EventKind::ItemServed, "some-id", None, "{}").unwrap();
        }
        (db, store)
    }

    fn start_records(store: &EventStore) -> Vec<thor_core::event_store::Event> {
        store
            .get_all_events()
            .unwrap()
            .into_iter()
            .filter(|e| e.entity_id.starts_with(model::store::EVALUATION_START_PREFIX))
            .collect()
    }

    /// A fresh start is ONE record on the log, by `eval-machine`, in the
    /// evaluating session, at the log's tip - written in two events: the
    /// start, then the batch record once THOR's pass has run.
    #[test]
    fn a_start_is_one_record_in_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let started = start(&db, &mut store, "sess", "Acme Demo", "skill").unwrap();
        assert!(started.fresh);
        assert_eq!(started.start.frozen.started_seq, 3);
        assert_eq!(started.start.id, "evaluation-start-acme-demo-3");
        assert!(started.start.frozen.decided(), "the batch record is written before `start` returns");
        let records = start_records(&store);
        assert_eq!(records.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![EventKind::FactCreated, EventKind::FactRevised], "{records:?}");
        assert!(records.iter().all(|e| e.entity_id == started.start.id), "both on the one record");
        assert_eq!((records[0].actor.as_str(), records[0].session_id.as_str()), ("eval-machine", "sess"));
        assert_eq!((records[1].actor.as_str(), records[1].session_id.as_str()), ("eval-machine", "sess"));
        let item = model::store::show(&store, "evaluation-start-acme-demo-3").unwrap();
        assert_eq!(item.kind, Kind::Report);
        assert_eq!(item.tags, vec![model::store::EVALUATION_START_TAG.to_string()]);
        assert!(item.text.contains("[THOR] The evaluation of 'Acme Demo' started at log position 3"), "{}", item.text);
    }

    /// A second start signal - the Stop hook asking again on the next turn,
    /// the command typed again - never moves the start and writes nothing.
    #[test]
    fn a_second_start_keeps_the_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let first = start(&db, &mut store, "sess", "p", "skill").unwrap();
        store.append_event("x", "x", "hook", EventKind::ItemServed, "some-id", None, "{}").unwrap();
        let again = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        assert!(!again.fresh);
        assert_eq!(again.start, first.start, "the start never moves while the evaluation is open");
        assert_eq!(start_records(&store).len(), 2, "no second record: still the start and its batch record");
        // ONE PROJECT, ONE EVALUATION: "sess" is active (its start
        // is a minute old), so another session starts none beside it.
        assert_eq!(start(&db, &mut store, "other-sess", "p", "skill"), None, "another session starts none beside it");
        assert_eq!(start_records(&store).len(), 2, "nothing written for the refused start");
    }

    /// THE HARD LIMIT: work that runs past the end of the start is not waited for,
    /// and work that finishes before it is returned as it is.
    #[test]
    fn a_pass_that_runs_past_the_end_is_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let began = try_begin_until(&db, &mut store, "sess", "p", "skill", None, None).unwrap();
        assert!(!began.start.frozen.decided(), "a begun start has no batch yet");

        let slow = Instant::now();
        let none = run_bounded(&db, began.start.clone(), Instant::now() + Duration::from_millis(300), |_, start| {
            std::thread::sleep(Duration::from_secs(5));
            start
        });
        assert!(none.is_none(), "the limit came first: nothing comes back");
        assert!(slow.elapsed() < Duration::from_secs(3), "it did not wait for the slow pass: {:?}", slow.elapsed());

        let quick = run_bounded(&db, began.start.clone(), Instant::now() + Duration::from_secs(30), |_, start| start);
        assert_eq!(quick, Some(began.start), "an answer in time comes back");
    }

    /// The bounded pass writes through a connection of its own and the caller reads the record
    /// back: the start is decided, exactly as `decide` leaves it.
    #[test]
    fn a_pass_inside_its_limit_leaves_the_start_decided() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let began = try_begin_until(&db, &mut store, "sess", "p", "skill", None, Some(Instant::now() + Duration::from_secs(60))).unwrap();
        let decided = decide_by(&mut store, began.start, Instant::now() + Duration::from_secs(60));
        assert!(decided.frozen.decided());
        let read_back = open_evaluation(&store, "sess", "p").unwrap();
        assert!(read_back.frozen.decided(), "the batch record is on the log");
        assert_eq!(start_records(&store).len(), 2, "the start and its batch record, nothing more");
    }

    /// A project's served item, fired `n` times in `session` at `at` (unix),
    /// on `trigger` - assistant deliveries, the ones the judgement list counts.
    /// `n` firings in `n` sessions (the debt counts a fact once per session,
    /// `session` first, then "<session>-1"...
    fn fire(store: &mut EventStore, session: &str, id: &str, n: usize, at: i64, trigger: Option<&str>) {
        let at = crate::time::iso8601_from_unix(at);
        for i in 0..n {
            crate::deliver::record_delivery_with_trigger(
                store,
                &crate::deliver::nth_session(session, i),
                session,
                crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
                &at,
                &[id.to_string()],
                trigger,
            );
        }
    }

    /// `n` firings, all in `session` itself - for what a session saw fire
    /// there - and `PADDING` other sessions that fired it too, so it is owed.
    fn fire_here(store: &mut EventStore, session: &str, id: &str, n: usize, at: i64, trigger: Option<&str>) {
        let at = crate::time::iso8601_from_unix(at);
        for _ in 0..n {
            crate::deliver::record_delivery_with_trigger(
                store,
                session,
                session,
                crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
                &at,
                &[id.to_string()],
                trigger,
            );
        }
    }

    /// 40 other sessions that fired `id` once each: it is owed a verdict.
    fn pad(store: &mut EventStore, id: &str, at: i64) {
        fire(store, "pad", id, model::store::JUDGEMENT_DEBT_AFTER, at, None);
    }

    /// A decided rule of project "p" (a note), so the machine pass leaves it.
    fn noted_rule(store: &mut EventStore, id: &str, binding: model::item::Binding) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("fixture rule {id} of project p"),
            bindings: vec![binding],
            severity: None,
            project: Some("p".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the fixture rule turns out to be wrong".to_string()),
            check: None,
        };
        model::store::declare(store, "fixture", "fixture", "fixture", &item).unwrap();
        crate::teeth::fixture::decide(store, id);
    }

    /// FIELD DEFECT 1: two sessions evaluated one project at once,
    /// with overlapping frozen lists. Now a second session's start is refused
    /// while the first one's session is active - whatever the first start's
    /// age - and the refusal names that session and how long it has been
    /// quiet.
    #[test]
    fn a_second_session_starts_no_evaluation_beside_an_active_one() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 2);
        let now = crate::time::now_unix();
        noted_rule(&mut store, "fx-rule", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "make".to_string() });
        // A's evaluation started 90 minutes ago, and A worked a minute ago.
        let a = crate::attest::fixture::quiet_start_at(&mut store, "sess-a", "p", now - 90 * 60);
        fire(&mut store, "sess-a", "fx-rule", 1, now - 60, Some("make all"));
        assert_eq!(start(&db, &mut store, "sess-b", "p", "stop-ask"), None, "B starts nothing beside A's evaluation");
        match try_start(&db, &mut store, "sess-b", "p", "stop-ask") {
            Err(StartRefused::RunningElsewhere { start, idle_minutes }) => {
                assert_eq!(start.id, a.id);
                assert!(idle_minutes <= 2, "{idle_minutes}");
                let note = running_elsewhere_note(&start, idle_minutes);
                assert!(note.contains("is running in session sess-a") && note.contains("since its last activity"), "{note}");
            }
            other => panic!("{other:?}"),
        }
        assert!(still_open(&store, &a), "A's evaluation stands");
    }

    /// FIELD DEFECT 1, the other half: once the running evaluation's session
    /// has been quiet for 30 minutes, a new start takes over - the old one is
    /// closed as SUPERSEDED, never voided for the work it did.
    #[test]
    fn a_quiet_sessions_evaluation_is_superseded_never_voided() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 2);
        let now = crate::time::now_unix();
        noted_rule(&mut store, "fx-rule", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "make".to_string() });
        let a = crate::attest::fixture::quiet_start_at(&mut store, "sess-a", "p", now - 3 * 3600);
        fire(&mut store, "sess-a", "fx-rule", 1, now - 45 * 60, Some("make all"));
        let b = start(&db, &mut store, "sess-b", "p", "stop-ask").expect("B takes the evaluation over");
        assert!(b.fresh);
        let a_now = model::store::evaluation_starts_of_session(&store, "sess-a").into_iter().find(|s| s.id == a.id).unwrap();
        assert!(!still_open(&store, &a_now), "A's evaluation is no longer the one running");
        assert_eq!(a_now.frozen.void, None, "superseded, never voided for the work it did");
        assert!(model::store::show(&store, &a.id).unwrap().text.contains("THIS EVALUATION WAS SUPERSEDED"));
    }

    /// An owed rule written straight into the log (the write gate would ask a
    /// heavy rule for a tooth, which is what it lacks), in `project`.
    fn owed_rule(store: &mut EventStore, id: &str, project: Option<&str>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("a heavy fixture rule {id}"),
            bindings: vec![model::item::Binding::Moment(intent::Action::Commit)],
            severity: Some(model::item::Severity::Irreversible),
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        let body = serde_json::to_string(&item).unwrap();
        store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
    }

    /// FIELD TEST 12, R3: the TEETH sentence said "old rule(s) of this project"
    /// and counted the rules with no project too. It now says how many of the
    /// rules tried have no project, and the parts add up to the whole.
    #[test]
    fn the_teeth_sentence_counts_the_rules_with_no_project_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        owed_rule(&mut store, "own-rule-a", Some("p"));
        owed_rule(&mut store, "own-rule-b", Some("p"));
        owed_rule(&mut store, "global-rule", None);
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        let machine = started.start.frozen.machine.clone().expect("decided");
        assert_eq!((machine.items.len(), machine.projectless), (3, 1), "{machine:?}");
        let note = start_note(&started.start);
        assert!(
            note.contains("THOR tried 2 old rule(s) of this project and 1 with no project (3 in all) itself"),
            "{note}"
        );
    }

    /// With no projectless rule among them the sentence is as it always was,
    /// and a record written before the count existed reads as 0.
    #[test]
    fn the_teeth_sentence_is_unchanged_when_every_rule_tried_has_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        owed_rule(&mut store, "own-rule-a", Some("p"));
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        assert!(start_note(&started.start).contains("THOR tried 1 old rule(s) of this project itself"));
        let old: model::store::MachinePass = serde_json::from_str("{\"bites\":1}").unwrap();
        assert_eq!(old.projectless, 0);
    }

    /// FIELD DEFECT 4: the start note said "`get` shows where it
    /// fired" and nothing showed it. Each judgement item now carries this
    /// session's last distinct places, the part around its own anchor first.
    #[test]
    fn the_start_note_shows_where_each_item_fired_in_this_session() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        let now = crate::time::now_unix();
        noted_rule(&mut store, "fx-fired", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() });
        pad(&mut store, "fx-fired", now - 900);
        fire_here(&mut store, "sess", "fx-fired", 30, now - 600, Some("git push origin main"));
        fire_here(&mut store, "sess", "fx-fired", 10, now - 300, Some("git push --tags"));
        fire_here(&mut store, "other", "fx-fired", 5, now - 200, Some("git push elsewhere"));
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        assert_eq!(started.start.frozen.judgement, vec!["fx-fired".to_string()]);
        let note = start_note(&started.start);
        assert!(
            note.contains("fired here 40 time(s); last at: 'git push --tags' | 'git push origin main'"),
            "the places this session saw it fire, newest first: {note}"
        );
        assert!(!note.contains("git push elsewhere"), "another session's firing is not this one's: {note}");
    }

    /// A firing from a typed prompt was shown as "(prompt) ram" only, which a
    /// session after a context summary could not judge. The place now carries
    /// a short excerpt of the prompt around the matched word, with secrets
    /// blanked the way the real-call record blanks them.
    #[test]
    fn a_prompt_firing_in_the_start_note_carries_a_short_blanked_excerpt_of_the_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        let now = crate::time::now_unix();
        noted_rule(&mut store, "fx-prompted", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "ram".to_string() });
        pad(&mut store, "fx-prompted", now - 900);
        fire_here(&mut store, "sess", "fx-prompted", 40, now - 600, Some("(prompt) ram"));
        let prompt = format!(
            "{} how much RAM does the printer board have? password=hunter2hunter2 {}",
            "background words ".repeat(12),
            "and more trailing words ".repeat(12)
        );
        crate::corpus::record_reply(&db, &crate::corpus::reply_row(&crate::corpus::ReplyJudged { t: now - 500, session: "sess", subagent: false, owner_reads: false, cwd: "/work", reply: "a reply", prompt: &prompt, commands: &[], held: false, warn: false, why: "" }));
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        let note = start_note(&started.start);
        let line = note.lines().find(|l| l.contains("(prompt) ram")).expect("the place is listed");
        assert!(line.contains("how much RAM does the printer board have?"), "{line}");
        assert!(!line.contains("hunter2"), "a secret is blanked before it is kept: {line}");
        let quoted = line.split('"').nth(1).expect("the excerpt is quoted");
        assert!(quoted.chars().count() <= super::PROMPT_EXCERPT_CHARS + 6, "short: {quoted}");
        // THE OWNER'S WORDS STAY OUT OF EVERY LOG EVENT: not the start record,
        // not the frozen place, not the stored note.
        for event in store.events_since(0).unwrap() {
            assert!(!event.body.contains("how much RAM does the printer board"), "an event carries the prompt: {}", event.entity_id);
        }
        // Read back later, the excerpt is rendered again from the record.
        let reopened = open_evaluation(&store, "sess", "p").unwrap();
        assert!(start_note(&reopened).contains("how much RAM does the printer board have?"));
        // Once the replies record is pruned, nothing extra is shown.
        std::fs::remove_file(crate::corpus::replies_path(&db)).unwrap();
        let pruned = open_evaluation(&store, "sess", "p").unwrap();
        let note = start_note(&pruned);
        assert!(note.contains("(prompt) ram") && !note.contains("how much RAM"), "{note}");
    }

    /// FIELD TEST 2, defect 1: an evaluation started by an older
    /// build carries no frozen places, and its note said "where it fired was
    /// not recorded" for every item although the log held each firing. The
    /// places are now computed at read time from the log, the same way the
    /// start freezes them.
    #[test]
    fn a_start_from_an_older_build_shows_where_each_item_fired_at_read_time() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        let now = crate::time::now_unix();
        noted_rule(&mut store, "fx-old", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() });
        pad(&mut store, "fx-old", now - 900);
        fire_here(&mut store, "sess", "fx-old", 40, now - 600, Some("git push origin main"));
        let mut frozen = model::store::frozen_now(&store, "sess", "p", "stop-ask", now).unwrap();
        assert_eq!(frozen.judgement, vec!["fx-old".to_string()]);
        // What an older build wrote: no places at all.
        frozen.fired.clear();
        let id = model::store::evaluation_start_id("p", frozen.started_seq);
        let item = Item {
            id: id.clone(),
            kind: Kind::Report,
            text: render_start_note(&id, &frozen),
            bindings: vec![],
            severity: None,
            project: Some("p".to_string()),
            tags: vec![model::store::EVALUATION_START_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::record_evaluation_start(&mut store, eval_machine(), &item, &frozen).unwrap();
        let again = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        assert!(!again.fresh, "the open evaluation is kept");
        let note = start_note(&again.start);
        assert!(note.contains("fired here 40 time(s); last at: 'git push origin main'"), "{note}");
        assert!(!note.contains("was not recorded"), "{note}");
    }

    /// The list stays bounded: however many items owe a verdict, the start
    /// freezes and shows a quarter of them, at least `EVALUATION_JUDGEMENT_LIST_MIN`
    /// and at most `EVALUATION_JUDGEMENT_LIST_MAX` (the most-served first, here
    /// all equal so by id), and says how many still wait.
    #[test]
    fn a_long_judgement_list_is_cut_to_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        let now = crate::time::now_unix();
        let n = model::store::EVALUATION_JUDGEMENT_LIST_MIN + 4;
        for i in 0..n {
            let id = format!("fx-long-{i:02}");
            noted_rule(&mut store, &id, model::item::Binding::Target { kind: model::item::TargetKind::Command, value: format!("make t{i}") });
            pad(&mut store, &id, now - 900);
            fire_here(&mut store, "sess", &id, 39, now - 600, Some(&format!("make t{i} --old")));
            fire_here(&mut store, "sess", &id, 1, now - 300, Some(&format!("make t{i} --new")));
        }
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        let cap = model::store::judgement_list_cap(n);
        assert_eq!(cap, model::store::EVALUATION_JUDGEMENT_LIST_MIN, "a small backlog is listed at the minimum");
        let expected: Vec<String> = (0..cap).map(|i| format!("fx-long-{i:02}")).collect();
        assert_eq!(started.start.frozen.judgement, expected, "{n} owed, the first {cap} by id are frozen");
        assert_eq!(started.start.frozen.judgement_later, n - cap);
        let note = start_note(&started.start);
        assert!(
            note.contains(&format!(
                "a quarter of what could be listed - at least {} and at most {} per evaluation",
                model::store::EVALUATION_JUDGEMENT_LIST_MIN,
                model::store::EVALUATION_JUDGEMENT_LIST_MAX
            )),
            "{note}"
        );
        assert!(note.contains(&format!("{} more wait for the next evaluation", n - cap)), "the start note says how many still wait: {note}");
        assert!(note.contains("fired here 40 time(s); last at: 'make t0 --new' | 'make t0 --old'"), "{note}");
        assert!(!note.contains(&format!("fx-long-{cap:02}")), "the sixth owed item is not on this evaluation's list: {note}");
    }

    /// File a report for `session`'s open evaluation of "p" the way Claude
    /// Code files one (`crate::attest::fixture::attested_filing`), with the
    /// session's transcript under `root`.
    fn file_report(store: &mut EventStore, root: &Path, session: &str, id: &str, text: &str) {
        let report = Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: text.to_string(),
            bindings: vec![],
            severity: None,
            project: Some("p".to_string()),
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        crate::attest::fixture::attested_filing(store, root, session, &report, &format!("toolu_{id}")).unwrap();
    }

    /// Only the evaluation's OWN report closes it: a report another session
    /// files for the same project in parallel must not restart this one.
    #[test]
    fn only_its_own_filed_report_closes_an_evaluation() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let first = start(&db, &mut store, "sess", "p", "skill").unwrap();

        file_report(&mut store, dir.path(), "other", "eval-p-other", "Another session reviewed the quoter rules today.");
        assert!(still_open(&store, &first.start), "a parallel report closes nothing");
        assert_eq!(start(&db, &mut store, "sess", "p", "stop-ask").unwrap().start, first.start);

        file_report(&mut store, dir.path(), "sess", "eval-p-mine", "This session settled its batch and judged its list.");
        assert!(!still_open(&store, &first.start), "its own filed report closes it");
        let next = start(&db, &mut store, "sess", "p", "skill").unwrap();
        assert!(next.fresh && next.start.frozen.started_seq > first.start.frozen.started_seq, "{next:?}");
    }

    /// Correcting a report filed BEFORE the start is not a filing: the
    /// evaluation stays open.
    #[test]
    fn a_typo_fix_of_an_earlier_report_closes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        file_report(&mut store, dir.path(), "sess", "eval-p-earlier", "Last week this session settled its batch and its list.");
        let started = start(&db, &mut store, "sess", "p", "command").unwrap();
        assert!(started.fresh);

        let filed = model::store::show(&store, "eval-p-earlier").unwrap();
        let mut fixed = filed.clone();
        // Below the machine section THOR wrote: the only part a revise may
        // change.
        fixed.text = filed.text.replace("its batch and its list.", "its batch and its whole list.");
        assert_ne!(fixed.text, filed.text, "fixture sanity");
        model::store::revise(&mut store, "sess", "l", "a", &filed, &fixed).unwrap();
        assert!(still_open(&store, &started.start), "a correction of an older report files nothing");
    }

    /// An evaluation abandoned for longer than the open window is closed: the
    /// next signal starts a fresh one.
    #[test]
    fn an_evaluation_older_than_its_window_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let (_db, mut store) = store_with_events(dir.path(), 2);
        let mut frozen = model::store::frozen_now(&store, "sess", "p", "skill", 1_000).unwrap();
        frozen.started_unix = crate::time::now_unix() - (model::store::EVALUATION_OPEN_HOURS * 3600 + 60);
        let item = Item {
            id: model::store::evaluation_start_id("p", frozen.started_seq),
            kind: Kind::Report,
            text: "an old start".to_string(),
            bindings: vec![],
            severity: None,
            project: Some("p".to_string()),
            tags: vec![model::store::EVALUATION_START_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::record_evaluation_start(&mut store, SystemActor::new(model::store::EVAL_MACHINE_ACTOR), &item, &frozen).unwrap();
        assert_eq!(open_evaluation(&store, "sess", "p"), None, "too old to be the one running");
    }

    /// The note names exactly what the record froze.
    #[test]
    fn the_note_names_the_lists_the_record_froze() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 1);
        let started = start(&db, &mut store, "sess", "p", "command").unwrap();
        let note = start_note(&started.start);
        let stored = model::store::show(&store, &started.start.id).unwrap();
        assert_eq!(note, stored.text, "the record's text is the note");
        assert!(note.contains("1. JUDGEMENT - no item that fired in this session, or in another session of this project, owes a verdict"), "{note}");
        assert!(note.contains("2. TEETH - no rule"), "{note}");
        assert!(note.contains("4. OPEN POINTS - none."), "{note}");
    }

    /// The retired handover sidecar is deleted, and a planted one changes
    /// nothing: nothing reads it.
    #[test]
    fn the_retired_handover_sidecar_is_deleted_and_never_read() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 2);
        let planted = serde_json::json!({
            "evaluations": [{"session_id": "sess", "project": "p", "started_seq": 1, "started_unix": crate::time::now_unix(), "started_by": "skill"}],
            "filings": [],
        });
        std::fs::write(retired_handover_path(&db), planted.to_string()).unwrap();
        assert_eq!(open_evaluation(&store, "sess", "p"), None, "a planted sidecar opens nothing");
        let started = start(&db, &mut store, "sess", "p", "skill").unwrap();
        assert!(started.fresh && started.start.frozen.started_seq == 2, "the start is the log's own: {started:?}");
        retire_handover_sidecar(&db);
        assert!(!retired_handover_path(&db).exists());
    }

    /// D10: an evaluation whose list was changed behind it is closed as
    /// void by eval-machine - once - and the next start signal of the session
    /// writes a fresh start with a fresh list, never the void one again.
    #[test]
    fn a_void_evaluation_is_closed_and_the_next_start_is_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 4);
        let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        let outside = model::store::FrozenVoid {
            id: "some-id".to_string(),
            seq: 3,
            door: "written by 'cli' with no stamp of THOR's tool server".to_string(),
        };
        let void = super::void(&mut store, &started.start, &outside).expect("closed");
        assert_eq!(void.frozen.void.as_ref(), Some(&outside));
        assert!(!still_open(&store, &void), "a void evaluation is not the one running");
        assert_eq!(open_evaluation(&store, "sess", "p"), None);
        let records = start_records(&store);
        assert_eq!(records.len(), 3, "start, batch record, void mark: {records:?}");
        assert!(records.iter().all(|e| e.actor == "eval-machine" && e.session_id == "sess"));
        assert_eq!(super::void(&mut store, &started.start, &outside), Some(void.clone()), "voided once");
        assert_eq!(start_records(&store).len(), 3);
        assert!(resume(&mut store, "sess").is_empty(), "nothing to resume in a void evaluation");

        let fresh = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
        assert!(fresh.fresh, "the next signal starts a fresh evaluation: {fresh:?}");
        assert_ne!(fresh.start.id, started.start.id);
        assert!(fresh.start.frozen.started_seq > started.start.frozen.started_seq);
    }

    /// An evaluation with nothing on its lists says so in its first line, in
    /// the start note and in the Stop ask, gives the one call that files the
    /// report, and says the routine file need not be read. With anything on a
    /// list the line is absent.
    #[test]
    fn an_evaluation_with_empty_lists_says_so_first_and_gives_the_filing_call() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
        let frozen = &started.start.frozen;
        assert!(nothing_to_do(frozen), "fixture sanity: an empty store has nothing to do");
        let line = nothing_to_do_line(frozen).expect("the line");
        for part in [
            "NOTHING IS ON THIS EVALUATION'S LISTS",
            "do not have to read the routine file",
            "mcp__thor__remember(id: \"eval-Acme Demo-",
            "kind: \"report\"",
            "project: \"Acme Demo\"",
            "tags: [\"evaluation-report\"]",
            "one or two plain sentences",
            "THOR writes the machine section",
            "the turn cannot end until a report that counts is on file",
        ] {
            assert!(line.contains(part), "missing {part:?} in {line}");
        }
        let note = start_note(&started.start);
        assert!(note.starts_with(&line), "the start note opens with it: {note}");
        let ask = ask_with_note("[THOR] The ask.", &started.start);
        assert!(ask.starts_with(&line), "the Stop ask opens with it: {ask}");
        assert_eq!(ask.matches("NOTHING IS ON THIS EVALUATION'S LISTS").count(), 1, "said once: {ask}");
        assert!(ask.contains("[THOR] The ask.") && ask.contains("1. JUDGEMENT"), "the ask and the lists stay: {ask}");

        // Anything on a list takes the line away.
        let mut judged = frozen.clone();
        judged.judgement.push("some-rule".to_string());
        assert!(nothing_to_do_line(&judged).is_none());
        assert!(!start_note_after(&EvaluationStart { frozen: judged.clone(), ..started.start.clone() }, 0).contains("NOTHING IS ON"));
        let mut crowded = frozen.clone();
        crowded.open_points.push("legacy-point".to_string());
        assert!(!nothing_to_do(&crowded));
        let mut undecided = frozen.clone();
        undecided.batch = None;
        assert!(!nothing_to_do(&undecided), "while THOR is still deciding nothing is claimed");
    }

    /// A SHORT evaluation (only judgement, pinned re-read and/or owner messages
    /// on its lists) carries the complete steps and no instruction to read the
    /// routine file; any other list item keeps that instruction.
    #[test]
    fn a_short_evaluation_carries_the_steps_and_any_other_list_keeps_the_routine() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
        let ask = "[THOR] Due. Run the THOR evaluation before you finish: read '/x/thor-eval.md' and do what it says. \
                   The owner can type /thor-eval to run it. A turn cannot end until the report is filed.";
        let with = |frozen: Frozen| ask_with_note(ask, &EvaluationStart { frozen, ..started.start.clone() });

        let mut judged = started.start.frozen.clone();
        judged.judgement.push("some-rule".to_string());
        assert!(short_evaluation(&judged));
        let text = with(judged.clone());
        for part in [
            "THIS EVALUATION IS SHORT",
            "do not have to read the routine file",
            "mcp__thor__get(id: \"<id>\", fired: true)",
            "mcp__thor__mark(id: \"<id>\", noise: true)",
            "End the turn once",
            "mcp__thor__remember(id: \"eval-Acme Demo-",
            "tags: [\"evaluation-report\"]",
        ] {
            assert!(text.contains(part), "missing {part:?} in {text}");
        }
        assert!(!text.contains("thor-eval.md") && !text.contains("do what it says"), "no routine instruction: {text}");
        assert!(text.contains("A turn cannot end"), "the rest of the ask stays: {text}");

        let mut pinned = started.start.frozen.clone();
        pinned.reread.push("pinned-note".to_string());
        assert!(short_evaluation_line(&pinned).unwrap().contains("Never unpin it"));

        for other in [
            |f: &mut Frozen| f.open_points.push("legacy-point".to_string()),
            |f: &mut Frozen| f.batch = Some(vec!["a-rule".to_string()]),
        ] {
            let mut frozen = judged.clone();
            other(&mut frozen);
            assert!(!short_evaluation(&frozen));
            let text = with(frozen);
            assert!(text.contains("read '/x/thor-eval.md' and do what it says"), "the routine stays: {text}");
            assert!(!text.contains("THIS EVALUATION IS SHORT"));
        }
        assert!(!short_evaluation(&started.start.frozen), "an empty evaluation is the other short path");
    }

    /// The short path asks the question the routine asks, with the format and
    /// the example the filing refusal quotes.
    #[test]
    fn the_short_evaluation_line_asks_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
        let mut judged = started.start.frozen.clone();
        judged.judgement.push("some-rule".to_string());
        let line = short_evaluation_line(&judged).expect("a short evaluation");
        for part in [
            "what would you change about THOR, from what happened in this project?",
            model::store::THOR_CHANGE_FORMAT,
            model::store::THOR_CHANGE_EXAMPLE,
            "THOR-CHANGE: none",
            "one-off",
        ] {
            assert!(line.contains(part), "missing {part:?} in {line}");
        }
        assert!(nothing_to_do_line(&started.start.frozen).is_some_and(|l| !l.contains("THOR-CHANGE")), "the nothing-to-do path asks nothing");
    }

    /// a second evaluation of a project on the same day
    /// was told `eval-<project>-<date>`, which the first one's report already
    /// held. The start now freezes the first FREE id and every text names it.
    #[test]
    fn a_second_evaluation_on_the_same_day_is_told_the_next_free_report_id() {
        let dir = tempfile::tempdir().unwrap();
        let (db, mut store) = store_with_events(dir.path(), 3);
        let first = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
        let date = started_on(&first.start.frozen);
        let plain = format!("eval-Acme Demo-{date}");
        assert_eq!(first.start.frozen.report_id, plain);
        let line = nothing_to_do_line(&first.start.frozen).expect("the line");
        assert!(line.contains(&format!("id: \"{plain}\",")), "{line}");

        // The first evaluation's report now holds that id.
        let earlier = Item {
            id: plain.clone(),
            kind: Kind::Report,
            text: "the first evaluation of the day".to_string(),
            bindings: vec![],
            severity: None,
            project: Some("Acme Demo".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "fixture", "fixture", "fixture", &earlier).unwrap();
        assert_eq!(free_report_id_now(&store, &first.start.frozen), format!("{plain}-2"), "the Stop names the free one");

        let mut second = model::store::frozen_now(&store, "sess-2", "Acme Demo", "stop-ask", first.start.frozen.started_unix).unwrap();
        second.report_id = model::store::free_evaluation_report_id(&store, "Acme Demo", &started_on(&second));
        second.batch = Some(vec![]);
        second.a4_list = Some(vec![]);
        second.machine = Some(model::store::MachinePass::default());
        let line = nothing_to_do_line(&second).expect("the line");
        assert!(line.contains(&format!("id: \"{plain}-2\",")) && !line.contains(&format!("id: \"{plain}\",")), "{line}");

        // A record written before the field existed names the plain id.
        second.report_id.clear();
        assert!(nothing_to_do_line(&second).unwrap().contains(&format!("id: \"{plain}\",")));
    }

    /// an item that fired in another session only at
    /// its session start, or on a typed prompt, showed a place that gave the
    /// evaluator nothing to judge, so every one was skipped.
    #[test]
    fn an_item_that_fired_elsewhere_at_session_start_or_on_a_prompt_says_what_to_judge() {
        let place = |trigger: &str| model::store::Firings {
            count: 3,
            triggers: vec![trigger.to_string()],
            elsewhere: true,
            last_date: Some("2026-11-17".to_string()),
            sessions: vec!["abcd1234".to_string()],
            ..Default::default()
        };
        let line = fired_line(Some(&place("session start")), 3);
        assert!(line.contains("fired only in another session of this project: 3 time(s), last on 2026-11-17"), "{line}");
        assert!(line.contains("shown as a standing rule at the start of that session"), "{line}");
        assert!(line.contains("whether it still belongs at EVERY session start"), "{line}");
        assert!(line.contains("no other session is needed") && line.contains("mark it as noise if it should not be pinned"), "{line}");

        let mut prompted = place("(prompt) ram, board");
        let bare = fired_line(Some(&prompted), 3);
        assert!(bare.contains("words 'ram, board' of it reached this item") && bare.contains("no longer on record"), "{bare}");
        prompted.excerpts = vec![Some("how much RAM does the board have?".to_string())];
        let quoted = fired_line(Some(&prompted), 3);
        assert!(quoted.contains("\"how much RAM does the board have?\"") && quoted.contains("quoted above"), "{quoted}");

        let other = fired_line(Some(&place("git push origin main")), 3);
        assert!(other.contains("If this place is not enough to judge it, skip it with the not-judgeable tag"), "{other}");
    }
}
