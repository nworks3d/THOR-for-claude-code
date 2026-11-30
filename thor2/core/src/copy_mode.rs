//! COPY MODE: a store that is only a read-only copy of the main machine's log.
//!
//! The main machine is the only writer of the event log (a single hash chain).
//! A second machine (a laptop) can still run the full hooks if its store is a
//! COPY: the hooks open it read-only and never append an event, so the chain
//! cannot fork. What the hooks would have recorded goes to a per-machine
//! sidecar (`copy-telemetry.jsonl`) instead.
//!
//! A store is a copy when a marker file `thor-copy.json` sits beside it (the
//! pull writes it), or when the environment variable `THOR_COPY` is `1`. The
//! marker alone suffices, so a laptop install needs no settings change.
//!
//! The marker also remembers where the copy is pulled from (`repo`, a git
//! clone of the backup) and how the last pull went, so a session start can say
//! "the copy is stale" in one line and decide whether a refresh is due.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The marker file beside the store.
pub const MARKER: &str = "thor-copy.json";
/// The per-machine sidecar the hooks write instead of log events.
pub const TELEMETRY: &str = "copy-telemetry.jsonl";
/// The telemetry file is cut when it grows past this many bytes.
const TELEMETRY_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// A session start asks for a pull at most this often, unless the marker says
/// otherwise.
pub const DEFAULT_MIN_INTERVAL_SECS: i64 = 3600;

/// What the marker says. Every field is optional: an empty `{}` is a valid
/// marker that only says "this store is a copy".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Marker {
    /// A git clone of the backup repository (it holds `<subdir>/events-NNNN.jsonl`).
    #[serde(default)]
    pub repo: Option<String>,
    /// The folder inside the clone that holds the segments. Default `thor2`.
    #[serde(default)]
    pub subdir: Option<String>,
    /// The git remote to fetch from. Default: the clone's own upstream.
    #[serde(default)]
    pub remote: Option<String>,
    /// Seconds between pulls. Default `DEFAULT_MIN_INTERVAL_SECS`.
    #[serde(default)]
    pub min_interval_secs: Option<i64>,
    /// When the copy last changed, as a unix time.
    #[serde(default)]
    pub pulled_at_unix: i64,
    /// The copy's chain tip when it last changed.
    #[serde(default)]
    pub tip_seq: i64,
    /// When a pull last SUCCEEDED, whether or not it changed the copy: the
    /// moment the copy was last known to match the source.
    #[serde(default)]
    pub checked_at_unix: i64,
    /// When a pull was last tried (ok or not).
    #[serde(default)]
    pub last_attempt_unix: i64,
    /// Why the last pull failed; empty when it did not.
    #[serde(default)]
    pub last_error: String,
    /// SELECTIVE COPY: the project scopes this copy holds. Empty together with
    /// `include_global == false` means "no selection": the whole memory.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// SELECTIVE COPY: also hold the items that belong to no project (the
    /// general work rules).
    #[serde(default)]
    pub include_global: bool,
    /// The selection the copy file was last built with (`Selection::canonical`),
    /// empty for a whole-memory copy. A pull that finds it different from the
    /// current selection builds the copy again from the source.
    #[serde(default)]
    pub built_selection: String,
    /// The last event of the source (seq and hash) the copy was built from.
    /// A selective copy has its own chain, so this is how a pull sees that
    /// the source has not moved.
    #[serde(default)]
    pub source_seq: i64,
    #[serde(default)]
    pub source_hash: String,
    /// The commit of the backup the copy was built from, when the source was
    /// fetched from an address (so an unchanged backup is not downloaded again).
    #[serde(default)]
    pub source_commit: String,
    /// A sign that this copy has the replica connector wired (any text, for
    /// example its address), for a connector that is in neither of Claude
    /// Code's own files. Not needed: a session that uses a connector added in
    /// claude.ai is recognised by its own transcript. Used by the weekly check
    /// on a copy (`serve::copy_eval`).
    #[serde(default)]
    pub connector: Option<String>,
}

/// Which part of the memory a copy holds. The default (nothing selected) is
/// the whole memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub scopes: Vec<String>,
    pub include_global: bool,
}

impl Selection {
    /// Whether anything was selected. A selection of nothing is the whole memory.
    pub fn is_active(&self) -> bool {
        !self.scopes.is_empty() || self.include_global
    }

    /// A stable text for the selection: sorted, without duplicates, so the same
    /// choice always compares equal. Empty for "the whole memory".
    pub fn canonical(&self) -> String {
        if !self.is_active() {
            return String::new();
        }
        let mut scopes: Vec<String> = self.scopes.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        scopes.sort();
        scopes.dedup();
        format!("scopes={};global={}", scopes.join(","), self.include_global)
    }

    /// The selection in words, for a status line.
    pub fn describe(&self) -> String {
        if !self.is_active() {
            return "the whole memory".to_string();
        }
        let mut parts: Vec<String> = self.scopes.iter().map(|s| format!("project {s}")).collect();
        if self.include_global {
            parts.push("general rules (no project)".to_string());
        }
        parts.join(", ")
    }
}

impl Marker {
    pub fn selection(&self) -> Selection {
        Selection { scopes: self.scopes.clone(), include_global: self.include_global }
    }

    pub fn set_selection(&mut self, selection: &Selection) {
        self.scopes = selection.scopes.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        self.scopes.sort();
        self.scopes.dedup();
        self.include_global = selection.include_global;
    }
}

/// `doctor` warns when the last successful change of the copy is older than this.
pub const DOCTOR_STALE_SECS: i64 = 3 * 24 * 3600;

pub fn marker_path(db: &Path) -> PathBuf {
    db.parent().unwrap_or_else(|| Path::new(".")).join(MARKER)
}

pub fn telemetry_path(db: &Path) -> PathBuf {
    db.parent().unwrap_or_else(|| Path::new(".")).join(TELEMETRY)
}

/// Whether the store at `db` is a copy: the marker is there, or `THOR_COPY=1`.
pub fn is_copy(db: &Path) -> bool {
    std::env::var("THOR_COPY").map(|v| v == "1").unwrap_or(false) || marker_path(db).is_file()
}

/// The marker as written, or the default when it is missing or unreadable.
pub fn read_marker(db: &Path) -> Marker {
    std::fs::read_to_string(marker_path(db)).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
}

/// Write the marker (atomically: a temporary file, then a rename).
pub fn write_marker(db: &Path, marker: &Marker) -> std::io::Result<()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // The renames of one process go one at a time (a rename over a file another writer is
    // replacing at that instant is refused on Windows).
    static RENAMES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let path = marker_path(db);
    // One temporary file per writer: a name every writer shared let two of them write into the
    // same file and rename half of it over the marker.
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{MARKER}.{}.{unique}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(marker).unwrap_or_else(|_| "{}".into()))?;
    let _turn = RENAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut last = Ok(());
    for _ in 0..200 {
        match std::fs::rename(&tmp, &path) {
            Ok(()) => return Ok(()),
            Err(e) => last = Err(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(&tmp);
    last
}

/// Append one telemetry line: what a normal hook would have written to the log.
/// Best effort, like every sidecar: a line that cannot be written is lost.
pub fn telemetry(db: &Path, kind: &str, mut fields: serde_json::Value) {
    use std::io::Write as _;
    let path = telemetry_path(db);
    if let Some(object) = fields.as_object_mut() {
        object.insert("kind".into(), kind.into());
        object.insert("at_unix".into(), now_unix().into());
    }
    let Ok(line) = serde_json::to_string(&fields) else { return };
    if std::fs::metadata(&path).map(|m| m.len() > TELEMETRY_MAX_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("jsonl.old"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

/// The telemetry lines of one kind, oldest first (for a status line and tests).
pub fn telemetry_lines(db: &Path, kind: &str) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(telemetry_path(db)).unwrap_or_default();
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v.get("kind").and_then(|k| k.as_str()) == Some(kind))
        .collect()
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Whether a pull is due: the marker names a `repo`, and the last attempt is
/// older than the interval.
pub fn pull_due(marker: &Marker, now: i64) -> bool {
    marker.repo.is_some() && now - marker.last_attempt_unix >= marker.min_interval_secs.unwrap_or(DEFAULT_MIN_INTERVAL_SECS)
}

/// The one plain line a session start says on a copy machine. It also says,
/// when the last pull failed, that the old copy is still in use.
pub fn session_line(marker: &Marker) -> String {
    session_line_with(marker, false)
}

/// `session_line`, told whether the replica connector is configured on this
/// machine: then the weekly check is asked here too, and the sentence about
/// the connector's queue replaces the one about the main machine.
pub fn session_line_with(marker: &Marker, connected: bool) -> String {
    // A copy that names a backup to refresh from but has no `sync` program beside
    // the running one is never refreshed again, and `spawn_pull` fails without a
    // word (9.10). Said here, at every session start, until it is put right.
    let sync_missing = marker.repo.is_some() && std::env::current_exe().ok().and_then(|me| sync_program_beside(&me)).is_none();
    session_line_for(marker, connected, sync_missing)
}

/// `session_line_with`, told whether the `sync` program is missing: the part a
/// test can reach without a machine that lacks one.
fn session_line_for(marker: &Marker, connected: bool, sync_missing: bool) -> String {
    let mut line = match connected {
        true => format!("This machine runs a copy of the memory. Nothing is written into this copy. {CONNECTOR_LINE}"),
        false => String::from(
            "This machine runs a copy of the memory; the weekly check runs on the main machine, unless this session has the replica connector's tools (then it is asked here too). Nothing is written into this copy: a note is saved on the main machine (or queued for it, in a session that has those tools) and shows up here after the next pull.",
        ),
    };
    let selection = marker.selection();
    if selection.is_active() {
        line.push_str(&format!(" It holds only: {}. Notes of other projects are not on this machine on purpose.", selection.describe()));
    }
    if !marker.last_error.is_empty() {
        line.push_str(&format!(" The last refresh of the copy failed ({}), so the older copy is still in use.", marker.last_error));
    }
    if sync_missing {
        line.push_str(" This copy cannot be refreshed at all: the program sync, which brings it up to date, is missing next to THOR's other programs, so it only gets older. Next step: run THOR's install command again, which puts the whole set of programs in one folder, then start a new session.");
    }
    line
}

/// The `sync` program that sits beside `exe` (the running program), when it is there.
fn sync_program_beside(exe: &Path) -> Option<PathBuf> {
    let sync = exe.parent()?.join(if cfg!(windows) { "sync.exe" } else { "sync" });
    sync.is_file().then_some(sync)
}

/// The one plain sentence a session start adds on a copy that is connected to
/// the replica connector: where its writes go and how long they take.
pub const CONNECTOR_LINE: &str = "This machine is connected to the replica connector: notes and corrections written here (and the weekly check's report) go through the connector's queue and land on the main machine within the hour.";

/// Start `sync pull` for this copy in the background, with no console window,
/// and do not wait for it. The session uses the copy as it is now; the pull
/// swaps in a fresher one for the next session. Returns whether it started.
/// The `sync` program is looked for beside the running program.
pub fn spawn_pull(db: &Path) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let Some(sync) = sync_program_beside(&me) else { return false };
    let mut command = std::process::Command::new(sync);
    command
        .arg("pull")
        .arg("--db")
        .arg(db)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW | DETACHED_PROCESS: no console window, outlives the hook.
        command.creation_flags(0x0800_0000 | 0x0000_0008);
    }
    command.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_beside_the_store_makes_it_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(!is_copy(&db));
        write_marker(&db, &Marker::default()).unwrap();
        assert!(is_copy(&db));
    }

    /// Two writers at once never leave half a file: every writer has a temporary file of its own,
    /// and a reader (here the other thread, right after each write) always finds a whole marker.
    #[test]
    fn two_writers_never_leave_a_half_marker() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let big = |tag: &str| Marker { scopes: (0..400).map(|n| format!("{tag}-{n}")).collect(), ..Marker::default() };
        let writers: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|tag| {
                let db = db.clone();
                let marker = big(tag);
                std::thread::spawn(move || {
                    for _ in 0..60 {
                        write_marker(&db, &marker).unwrap();
                        let text = std::fs::read_to_string(marker_path(&db)).unwrap();
                        let read: Marker = serde_json::from_str(&text).expect("a whole marker");
                        assert!(read.scopes.len() == 400 && read.scopes.iter().all(|s| s.starts_with(tag) || s.starts_with(if tag == "a" { "b-" } else { "a-" })));
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec![MARKER.to_string()], "no temporary file is left behind: {left:?}");
    }

    #[test]
    fn an_empty_or_bom_marker_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        std::fs::write(marker_path(&db), "\u{feff}{}").unwrap();
        assert_eq!(read_marker(&db), Marker::default());
    }

    #[test]
    fn telemetry_lines_come_back_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        telemetry(&db, "item_served", serde_json::json!({ "id": "a" }));
        telemetry(&db, "gate_refused", serde_json::json!({ "rule": "r" }));
        assert_eq!(telemetry_lines(&db, "item_served").len(), 1);
        assert_eq!(telemetry_lines(&db, "gate_refused")[0]["rule"], "r");
    }

    #[test]
    fn a_pull_is_due_only_with_a_repo_and_an_old_enough_attempt() {
        let mut m = Marker::default();
        assert!(!pull_due(&m, 10_000), "no repo named: nothing to pull from");
        m.repo = Some("x".into());
        assert!(pull_due(&m, 10_000));
        m.last_attempt_unix = 9_000;
        assert!(!pull_due(&m, 10_000));
        assert!(pull_due(&m, 9_000 + DEFAULT_MIN_INTERVAL_SECS));
    }

    #[test]
    fn a_selection_of_nothing_is_the_whole_memory_and_compares_stably() {
        let none = Selection::default();
        assert!(!none.is_active());
        assert_eq!(none.canonical(), "");
        assert_eq!(none.describe(), "the whole memory");
        let a = Selection { scopes: vec!["b".into(), "a".into(), "a".into()], include_global: false };
        let b = Selection { scopes: vec!["a".into(), "b".into()], include_global: false };
        assert_eq!(a.canonical(), b.canonical());
        assert_ne!(a.canonical(), Selection { include_global: true, ..b.clone() }.canonical());
        assert!(Selection { scopes: vec![], include_global: true }.is_active(), "general rules alone are a selection");
    }

    #[test]
    fn the_selection_survives_the_marker() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let mut m = Marker::default();
        m.set_selection(&Selection { scopes: vec!["zeta".into(), "alpha".into()], include_global: true });
        write_marker(&db, &m).unwrap();
        let back = read_marker(&db).selection();
        assert_eq!(back.scopes, vec!["alpha".to_string(), "zeta".to_string()]);
        assert!(back.include_global);
        // An older marker without the fields reads as "no selection".
        std::fs::write(marker_path(&db), r#"{"repo":"x"}"#).unwrap();
        assert!(!read_marker(&db).selection().is_active());
    }

    #[test]
    fn the_session_line_names_a_selection_only_when_there_is_one() {
        let mut m = Marker::default();
        assert!(!session_line(&m).contains("holds only"));
        m.set_selection(&Selection { scopes: vec!["alpha".into()], include_global: true });
        let line = session_line(&m);
        assert!(line.contains("holds only: project alpha, general rules (no project)"), "{line}");
    }

    /// 9.10: a copy whose `sync` program is missing used to say nothing: the
    /// refresh simply never started, and the copy only got older.
    #[test]
    fn a_copy_that_cannot_refresh_because_sync_is_missing_says_so_at_a_session_start() {
        let mut m = Marker { repo: Some("backup".into()), ..Default::default() };
        let said = session_line_for(&m, false, true);
        assert!(said.contains("cannot be refreshed") && said.contains("program sync") && said.contains("Next step"), "{said}");
        assert!(!session_line_for(&m, false, false).contains("cannot be refreshed"), "a copy that can refresh says nothing of it");
        // It is said on top of a failed refresh, not instead of it.
        m.last_error = "git fetch timed out".into();
        let both = session_line_for(&m, true, true);
        assert!(both.contains("git fetch timed out") && both.contains("cannot be refreshed"), "{both}");
        // A copy that names no backup has nothing to refresh from, and the real entry point says nothing.
        assert!(!session_line_with(&Marker::default(), false).contains("cannot be refreshed"));
    }

    #[test]
    fn the_sync_program_is_found_only_beside_the_running_program() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(if cfg!(windows) { "serve.exe" } else { "serve" });
        let sync = dir.path().join(if cfg!(windows) { "sync.exe" } else { "sync" });
        assert_eq!(sync_program_beside(&exe), None);
        std::fs::write(&sync, b"not a real program").unwrap();
        assert_eq!(sync_program_beside(&exe), Some(sync));
    }

    #[test]
    fn the_session_line_names_a_failed_refresh() {
        let mut m = Marker::default();
        assert!(!session_line(&m).contains("failed"));
        m.last_error = "git fetch timed out".into();
        assert!(session_line(&m).contains("git fetch timed out"));
    }
}
