//! The evaluation a Stop asks for, prepared and decided by a program of its own, so a Stop never
//! waits on it.
//!
//! Why: a Stop holds the reply for as long as it works. Once the weekly check is due, the work
//! behind the ask - the readings the ask words (each walks the whole log), the start record with
//! its frozen lists and the owner's messages, then the machine pass over every old rule - would
//! run inside that Stop, on a big log for many seconds (`THOR_HOOK_TRACE` measures it).
//!
//! WHAT IT DOES. When a Stop finds the evaluation due and none open for this session, it does
//! not start it: it hands the whole start to `serve decide-evaluation`, a detached program with no
//! window (`prepare_for_ask`), and holds the turn with one plain line. The program takes the ask's
//! readings (kept for the Stop that shows the note, `ask_cache`), writes the start record, and
//! runs the machine pass with the limits below. The next Stop finds the evaluation open and
//! decided and shows its note, as it always did.
//!
//! WHY NOT AHEAD OF TIME. The start record freezes the lists of the evaluation and opens it: from
//! then on its session is held until the report counts and no other session of the project may
//! start one. Preparing it before the ask is due would hold a session that owes nothing yet and
//! freeze lists that the work up to the ask would change. So it starts at the ask, in the program.
//!
//! The same program also finishes a pass a Stop gave up after its box (`eval_session::decide_by`).
//! A marker beside the store says a program is running, so the Stops meanwhile say THOR is
//! still preparing and do not repeat the work. A marker older than `MARKER_STALE_SECS` was left by
//! a program that died; a program that ended without an evaluation leaves its marker marked
//! `failed`, and the Stops then do the work themselves.
//!
//! Nothing is waived by time: a rule the program does not reach in `WORKER_LOOP_SECS` waits for
//! the next start, exactly as when a Stop runs out of its box.

use crate::eval_session;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, Instant};
use thor_core::event_store::EventStore;

/// The marker beside the store: which evaluation a worker is preparing or deciding, and since when.
pub const MARKER_FILE: &str = "eval-pass-worker.json";
/// The hard limit of one worker, in seconds.
pub const WORKER_END_SECS: u64 = 240;
/// What the rule loop of a worker may keep of that limit, in seconds.
pub const WORKER_LOOP_SECS: u64 = 150;
/// A marker this old belongs to a worker that is gone (the pass after the rule loop has no limit of
/// its own, so this is well past the longest one).
pub const MARKER_STALE_SECS: i64 = 900;
/// The environment variable that makes a Stop start the evaluation itself instead of handing it
/// to a worker: set it to `inline`. For a machine that cannot start the program, and for a
/// test that wants the start inside the Stop it runs.
pub const PREPARE_ENV: &str = "THOR_EVAL_PREPARE";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    session: String,
    project: String,
    started_unix: i64,
    /// The worker ended without an evaluation to show: the Stops do the work themselves.
    #[serde(default)]
    failed: bool,
}

impl Marker {
    fn is_for(&self, session: &str, project: &str) -> bool {
        self.session == session && self.project == project
    }
}

fn marker_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, MARKER_FILE)
}

fn read_marker(db: &Path) -> Option<Marker> {
    let text = std::fs::read_to_string(marker_path(db)).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn write_marker(db: &Path, marker: &Marker) -> bool {
    serde_json::to_string(marker).is_ok_and(|text| crate::store_dir::write_always(&marker_path(db), text).is_ok())
}

/// The lock a read of the marker and the write that follows it hold together, so two Stops never
/// both find no worker and both start one.
fn lock_marker(db: &Path) -> crate::store_dir::FileLock {
    crate::store_dir::lock(&crate::store_dir::lock_path_of(&marker_path(db)))
}

fn live(marker: &Marker, now: i64) -> bool {
    now - marker.started_unix < MARKER_STALE_SECS
}

/// Whether a worker is working on this evaluation right now.
pub fn alive(db: &Path, session: &str, project: &str) -> bool {
    read_marker(db).is_some_and(|m| m.is_for(session, project) && !m.failed && live(&m, crate::time::now_unix()))
}

/// What a Stop that finds the evaluation due does about starting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handover {
    /// A worker prepares it: hold the turn with this line.
    Preparing(String),
    /// A worker prepares it for another session of the project: say this line, hold nothing.
    Elsewhere(String),
    /// No worker can: the Stop starts the evaluation itself.
    Inline,
}

/// The Stop's way of starting the evaluation of `project` for `session`: hand the whole start to
/// a worker (`hand_over`) and say so, or `Inline` when that cannot be done.
pub fn prepare_for_ask(db: &Path, session: &str, project: &str) -> Handover {
    if std::env::var(PREPARE_ENV).is_ok_and(|v| v.trim().eq_ignore_ascii_case("inline")) {
        return Handover::Inline;
    }
    let now = crate::time::now_unix();
    if read_marker(db).is_some_and(|m| m.project == project && m.session != session && !m.failed && live(&m, now)) {
        return Handover::Elsewhere(format!(
            "[THOR] The evaluation of '{project}' is being prepared for another session of the project. Nothing is needed from you."
        ));
    }
    match hand_over(db, session, project) {
        true => Handover::Preparing(format!(
            "[THOR] The evaluation of '{project}' is due. THOR is preparing it in a background program, so this turn end \
             does not wait for it. Nothing is needed from you, and nothing from the assistant yet: end this turn once more, \
             and the next turn end lists what is to be done."
        )),
        false => Handover::Inline,
    }
}

/// The program that runs a worker: this one when it is `serve`, else the `serve` beside it.
#[cfg(not(test))]
fn serve_program() -> Option<std::path::PathBuf> {
    let me = std::env::current_exe().ok()?;
    let name = format!("serve{}", std::env::consts::EXE_SUFFIX);
    match me.file_name().is_some_and(|n| *n == *name) {
        true => Some(me),
        false => Some(me.parent()?.join(name)).filter(|p| p.is_file()),
    }
}

fn spawn(db: &Path, session: &str, project: &str) -> bool {
    // A test never starts a program: it names what runs instead, or nothing starts.
    #[cfg(test)]
    return SPAWNER.with(|s| s.get()).is_some_and(|spawner| spawner(db, session, project));
    #[cfg(not(test))]
    spawn_program(db, session, project)
}

#[cfg(not(test))]
fn spawn_program(db: &Path, session: &str, project: &str) -> bool {
    let Some(program) = serve_program() else { return false };
    let mut command = std::process::Command::new(program);
    command
        .arg("--db")
        .arg(db)
        .args(["decide-evaluation", "--session", session, "--project", project])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    thor_core::process::spawn_detached_without_console_window(&mut command).is_ok()
}

/// What a test runs instead of starting a program.
#[cfg(test)]
pub(crate) type Spawner = fn(&Path, &str, &str) -> bool;

#[cfg(test)]
thread_local! {
    pub(crate) static SPAWNER: std::cell::Cell<Option<Spawner>> = const { std::cell::Cell::new(None) };
}

/// Hand the work on `session`'s evaluation of `project` to a worker. `false` when none could be
/// started (a held or copied store, another evaluation's worker running, a worker that already
/// failed on this one, no `serve` program): the Stop then does the work itself.
pub fn hand_over(db: &Path, session: &str, project: &str) -> bool {
    if crate::store_dir::is_held(db) || crate::store_dir::is_copy(db) {
        return false;
    }
    let now = crate::time::now_unix();
    let _lock = lock_marker(db);
    if let Some(other) = read_marker(db).filter(|m| live(m, now)) {
        match (other.failed, other.is_for(session, project)) {
            // A worker is on it, or another one is busy: the Stop does not start a second.
            (false, same) => return same,
            // It failed on this very evaluation: not tried again until the marker goes stale.
            (true, true) => return false,
            // A failure of another evaluation is no reason to wait.
            (true, false) => {}
        }
    }
    let marker = Marker { session: session.to_string(), project: project.to_string(), started_unix: now, failed: false };
    if !write_marker(db, &marker) {
        return false;
    }
    if spawn(db, session, project) {
        return true;
    }
    let _ = std::fs::remove_file(marker_path(db));
    false
}

/// What `serve decide-evaluation` runs: start the evaluation of `session` and `project` when it is
/// not open yet, finish its pass when it has no batch record yet, then take the marker away - or,
/// when there is no evaluation to show afterwards, mark it `failed`. Returns whether the
/// evaluation holds its batch afterwards.
pub fn run(db: &Path, session: &str, project: &str) -> bool {
    let decided = match EventStore::open_existing(db) {
        Ok(mut store) => prepare_and_decide(&mut store, db, session, project),
        Err(_) => false,
    };
    let _lock = lock_marker(db);
    if let Some(ours) = read_marker(db).filter(|m| m.is_for(session, project)) {
        match decided {
            true => {
                let _ = std::fs::remove_file(marker_path(db));
            }
            false => {
                write_marker(db, &Marker { failed: true, ..ours });
            }
        }
    }
    decided
}

/// The start itself, when the evaluation is not open yet, and the pass, with the worker's limits.
fn prepare_and_decide(store: &mut EventStore, db: &Path, session: &str, project: &str) -> bool {
    let Some(start) = eval_session::open_evaluation(store, session, project).or_else(|| begin(store, db, session, project)) else {
        return false;
    };
    if start.frozen.decided() {
        return true;
    }
    let end = Instant::now() + Duration::from_secs(WORKER_END_SECS);
    let loop_box = Duration::from_secs(WORKER_LOOP_SECS);
    eval_session::decide_until_end_within(store, start, end, loop_box).frozen.decided()
}

/// What a Stop's ask does around the start, here without a time box: the ask's two slow readings,
/// kept for the Stop that shows the note (`ask_cache`), the start record, and the project's lease
/// (`holder`). `None` when another session runs the project's evaluation or the log cannot be
/// written; the Stops then say so themselves.
fn begin(store: &mut EventStore, db: &Path, session: &str, project: &str) -> Option<model::store::EvaluationStart> {
    let now = crate::time::now_unix();
    let want_rot = crate::usefulness::cadence_in(db) == crate::usefulness::EvalCadence::WeeklyUnlessRot;
    let tip_before = store.cache_fingerprint().ok();
    let shared = &*store;
    crate::ask_cache::readings(
        db,
        shared,
        project,
        session,
        now,
        None,
        want_rot,
        || crate::ask_cache::verdict_list_words(shared, project, session),
        || crate::eval_filing::project_rot(shared, project),
    );
    let started = eval_session::try_begin(db, store, session, project, "stop-ask").ok()?;
    crate::ask_cache::carry_over(db, project, session, now, tip_before, &started.start.id);
    crate::holder::claim(db, project, session, now);
    Some(started.start)
}
