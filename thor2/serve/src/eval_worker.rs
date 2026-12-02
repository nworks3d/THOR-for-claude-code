//! The machine pass of an evaluation start, finished by a program of its own when a Stop cannot.
//!
//! Why: a Stop may hold the reply for `eval_session::start_box()` at most. The pass runs on a
//! thread of the hook and the hook exits when it answers, so a pass that costs more than the box
//! was cut off and started again from the same place at every Stop: its stages after the rule
//! loop (reading the log, the transcripts, the sweep) are not saved, so it never finished and the
//! evaluation never showed its lists.
//!
//! WHAT IT DOES NOW. When the box runs out, the Stop hands the pass to `serve decide-evaluation`,
//! a detached program with no window and a far longer limit (`WORKER_END_SECS`). It runs the same
//! pass, from the verdicts already saved, and writes the batch record. A marker beside the store
//! says a worker is running, so the Stops meanwhile say THOR is still deciding and do not repeat
//! the pass; the next Stop after it finished shows the start note with its lists. A marker older
//! than `MARKER_STALE_SECS` was left by a worker that died, and the next Stop runs the pass itself
//! again.
//!
//! Nothing is waived by time: a rule the worker does not reach in `WORKER_LOOP_SECS` waits for the
//! next start, exactly as when a Stop runs out of its box.

use crate::eval_session;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, Instant};
use thor_core::event_store::EventStore;

/// The marker beside the store: which evaluation a worker is deciding, and since when.
pub const MARKER_FILE: &str = "eval-pass-worker.json";
/// The hard limit of one worker, in seconds.
pub const WORKER_END_SECS: u64 = 240;
/// What the rule loop of a worker may keep of that limit, in seconds.
pub const WORKER_LOOP_SECS: u64 = 150;
/// A marker this old belongs to a worker that is gone (the pass after the rule loop has no limit of
/// its own, so this is well past the longest one measured).
pub const MARKER_STALE_SECS: i64 = 900;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    session: String,
    project: String,
    started_unix: i64,
}

fn marker_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, MARKER_FILE)
}

fn read_marker(db: &Path) -> Option<Marker> {
    let text = std::fs::read_to_string(marker_path(db)).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn live(marker: &Marker, now: i64) -> bool {
    now - marker.started_unix < MARKER_STALE_SECS
}

/// Whether a worker is deciding this evaluation right now.
pub fn alive(db: &Path, session: &str, project: &str) -> bool {
    read_marker(db).is_some_and(|m| m.session == session && m.project == project && live(&m, crate::time::now_unix()))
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
    thor_core::process::detached_without_console_window(&mut command);
    command.spawn().is_ok()
}

/// What a test runs instead of starting a program.
#[cfg(test)]
pub(crate) type Spawner = fn(&Path, &str, &str) -> bool;

#[cfg(test)]
thread_local! {
    pub(crate) static SPAWNER: std::cell::Cell<Option<Spawner>> = const { std::cell::Cell::new(None) };
}

/// Hand the pass of `session`'s evaluation of `project` to a worker. `false` when none could be
/// started (a held or copied store, another evaluation's worker running, no `serve` program): the
/// next Stop then runs the pass itself, as before.
pub fn hand_over(db: &Path, session: &str, project: &str) -> bool {
    if crate::store_dir::is_held(db) || crate::store_dir::is_copy(db) {
        return false;
    }
    let now = crate::time::now_unix();
    if let Some(other) = read_marker(db).filter(|m| live(m, now)) {
        return other.session == session && other.project == project;
    }
    let marker = Marker { session: session.to_string(), project: project.to_string(), started_unix: now };
    let Ok(text) = serde_json::to_string(&marker) else { return false };
    if crate::store_dir::write_always(&marker_path(db), text).is_err() {
        return false;
    }
    if spawn(db, session, project) {
        return true;
    }
    let _ = std::fs::remove_file(marker_path(db));
    false
}

/// What `serve decide-evaluation` runs: finish the pass of the open evaluation of `session` and
/// `project` that has no batch record yet, then take the marker away. Returns whether the
/// evaluation holds its batch afterwards.
pub fn run(db: &Path, session: &str, project: &str) -> bool {
    let decided = match EventStore::open_existing(db) {
        Ok(mut store) => decide(&mut store, session, project),
        Err(_) => false,
    };
    if read_marker(db).is_some_and(|m| m.session == session && m.project == project) {
        let _ = std::fs::remove_file(marker_path(db));
    }
    decided
}

/// The pass itself, with the worker's limits.
pub(crate) fn decide(store: &mut EventStore, session: &str, project: &str) -> bool {
    let Some(start) = eval_session::open_evaluation(store, session, project) else { return false };
    if start.frozen.decided() {
        return true;
    }
    let end = Instant::now() + Duration::from_secs(WORKER_END_SECS);
    let loop_box = Duration::from_secs(WORKER_LOOP_SECS);
    eval_session::decide_until_end_within(store, start, end, loop_box).frozen.decided()
}
