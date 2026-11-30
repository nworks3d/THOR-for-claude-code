//! The store's own directory, and the one promise a hook call can make about
//! it: `serve hook --no-record` leaves every file there exactly as it found
//! it - the store, its SQLite companions, and every state file beside it
//! (`eval-debt-state.json`, `session-watermark.json`, `capture-owed.json`,
//! `teeth-asked.json`, the guard markers, the decay stamp, ...).
//!
//! THE DEFECT THIS CLOSES (measured 2026-09-26 on a copy of a real store).
//! `--no-record` skipped the three delivery writes and nothing else, so a
//! measurement run still wrote a session line into `eval-debt-state.json`,
//! and every other state file a hook arm keeps was just as open to it. The
//! flag's own promise, "leave no trace", held for the log and not for the
//! directory the log lives in.
//!
//! HOW IT HOLDS. For the length of one hook call the store's directory is
//! HELD (`hold`, released when the returned guard drops). While it is held,
//! every state file write beside the store goes through `write`, which does
//! nothing, and every store open goes through `open_existing`/`open_for_hook`,
//! which hand back a read-only connection (`EventStore::open_read_only`), so a
//! write that slips past this module still fails instead of landing. The
//! decisions a hook call makes are computed exactly as before; only the writes
//! are skipped, which is what keeps the output of a held call the same as an
//! ordinary one's.
//!
//! Keyed by directory, not a process-wide switch: the unit tests call the hook
//! in-process, many at once, each in its own temporary directory, and a held
//! directory must never silence a neighbour's writes.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thor_core::event_store::EventStore;

/// The held directories; the flag is true for a COPY hold (`hold_copy`).
static HELD: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());

/// The directory a store (or a state file beside it) lives in, exactly as the
/// caller's own path spells it - every state file is built by joining a name
/// onto the store path's own parent, so the two always compare equal.
fn dir_of(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Releases one hold when dropped.
pub struct Hold {
    dir: PathBuf,
    copy: bool,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = held.iter().position(|(d, c)| *d == self.dir && *c == self.copy) {
            held.remove(i);
        }
    }
}

/// Hold the directory of `db_path` read-only until the returned guard drops.
pub fn hold(db_path: &Path) -> Hold {
    let dir = dir_of(db_path);
    HELD.lock().unwrap_or_else(|e| e.into_inner()).push((dir.clone(), false));
    Hold { dir, copy: false }
}

/// Hold the directory of a COPY store (`thor_core::copy_mode`): the same as
/// `hold`, except the per-machine telemetry sidecar stays writable. The store
/// itself is opened read-only, so no event can be appended; every other state
/// file beside it is left alone. (The once-per-context counts live in the
/// `shown-counts` folder below the store's directory, which `hold` never
/// covered either, so they keep working.)
pub fn hold_copy(db_path: &Path) -> Hold {
    let dir = dir_of(db_path);
    HELD.lock().unwrap_or_else(|e| e.into_inner()).push((dir.clone(), true));
    Hold { dir, copy: true }
}

/// Whether the store at `db_path` is a copy (marker beside it, or THOR_COPY=1).
pub fn is_copy(db_path: &Path) -> bool {
    thor_core::copy_mode::is_copy(db_path)
}

/// Hold `db_path`'s directory the way its mode asks: a copy hold for a copy
/// store, a full hold when `no_record`, nothing otherwise.
pub fn hold_for(db_path: &Path, no_record: bool) -> Option<Hold> {
    match (is_copy(db_path), no_record) {
        (true, _) => Some(hold_copy(db_path)),
        (false, true) => Some(hold(db_path)),
        (false, false) => None,
    }
}

/// Whether `path` (the store, or a file beside it) sits in a held directory.
pub fn is_held(path: &Path) -> bool {
    let dir = dir_of(path);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(d, copy)| *d == dir && !(*copy && name == thor_core::copy_mode::TELEMETRY))
}

/// Whether the memory file at `db_path` cannot be written right now: the file
/// is marked read-only, or a one-byte test file cannot be made and removed in
/// its folder (a read-only folder, a full disk). Never true while the folder is
/// held read-only on purpose (a measurement run or a copy): that is not a fault.
/// Every hold that can only be settled by a write is released while this is true.
pub fn cannot_be_written(db_path: &Path) -> bool {
    if is_held(db_path) || is_copy(db_path) || !db_path.exists() {
        return false;
    }
    if std::fs::metadata(db_path).is_ok_and(|m| m.permissions().readonly()) {
        return true;
    }
    let probe = dir_of(db_path).join(format!(".thor-write-probe-{}.tmp", std::process::id()));
    let made = std::fs::write(&probe, b"x");
    let _ = std::fs::remove_file(&probe);
    made.is_err()
}

/// Write a state file beside the store - skipped, successfully, while that
/// directory is held. ATOMIC: the text goes to a temporary file in the same
/// folder and is then renamed over the target, so a reader (or a writer that
/// loses the race) never sees half a file or one with extra text behind it.
/// The rename is retried for a moment when the target is held open.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if is_held(path) {
        return Ok(());
    }
    write_atomic(path, contents.as_ref())
}

/// `write`, for a file that holds a person's own choice (a mode, a folder they named, a yes or
/// a no): the text is also flushed to the disk before the rename, so a power loss right after
/// it cannot leave the file empty or half written and turn a "no" back into the default. Such
/// files are written when the person changes something, not at every hook call, so the flush
/// costs nothing that is felt. The state THOR writes at every call is not flushed: it is
/// rebuilt by itself when it is lost (`read_json_for_update`).
pub fn write_durable(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if is_held(path) {
        return Ok(());
    }
    write_atomic_with(path, contents.as_ref(), true)
}

/// `write` for a file that is written whatever the folder's hold says: a copy's own evaluation
/// state (a copy holds its folder against every other write), a file the installer or the ship
/// job writes. The same one-piece write, so a reader never sees half a file.
pub fn write_always(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    write_atomic(path, contents.as_ref())
}

fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, contents, false)
}

fn write_atomic_with(path: &Path, contents: &[u8], flush: bool) -> std::io::Result<()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("state");
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}.{unique}.tmp", std::process::id()));
    if flush {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
    } else {
        std::fs::write(&temp, contents)?;
    }
    // On Windows a rename over a file that another writer is replacing at that instant is
    // refused. It is tried again for up to a second: with only a fifth of a second a busy
    // machine (a build running beside the hooks) dropped a state write now and then, and a
    // dropped write is how a "said once" line comes back.
    //
    // WRITERS OF ONE PROCESS TAKE TURNS. The retries are for a writer in ANOTHER process, which
    // is rare. Ten threads of one process renaming over the same file at once refuse each other
    // far more often, and on a loaded machine a thread could lose every one of its two hundred
    // tries (seen 2026-11-30: "access denied" after a full second). Inside one process there is
    // nothing to gain from racing, so the renames of a process go one at a time.
    static RENAMES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = RENAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut last = Ok(());
    for _ in 0..200 {
        match std::fs::rename(&temp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last = Err(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(&temp);
    last
}

/// How long a change waits for a state file's lock, held by ONE holder that does not let go,
/// before it goes on without.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
/// The most a change waits in all, however often the lock changes hands meanwhile.
const LOCK_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(10);
/// A lock older than this was left by a hook that died.
const LOCK_STALE: std::time::Duration = std::time::Duration::from_secs(10);

/// A lock file, removed when dropped. `None` inside means none was taken: the
/// directory is held, or the lock stayed taken past the wait.
pub struct FileLock(Option<PathBuf>);

impl FileLock {
    /// Whether this lock was really taken (not given up on, and not skipped for a held folder).
    pub fn is_taken(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The lock that guards a read-modify-write of one state file: `lock_path` is
/// a file beside it (`lock_path_of`). Waits up to a second for ONE holder, then goes
/// on without: a hook that is slow or a lock that is stuck must never hold a
/// tool call or a turn end.
///
/// THE WAIT STARTS AGAIN WHEN THE LOCK CHANGES HANDS. Ten hooks at once on a loaded machine take
/// the lock one after the other, each for a few milliseconds, but the last of them could wait
/// longer than a second in all, give up, and write beside the others: its update was lost (seen
/// 2026-11-30, 4 of 250 runs of the ten-hooks test under load, every one with an expired wait).
/// A lock that is taken by someone else meanwhile is not stuck, it is busy, so only a wait for
/// the same holder counts towards the second, and `LOCK_WAIT_MAX` bounds the whole wait.
pub fn lock(lock_path: &Path) -> FileLock {
    if is_held(lock_path) {
        return FileLock(None);
    }
    let started = std::time::Instant::now();
    let mut holder_since = started;
    let mut holder_stamp: Option<std::time::SystemTime> = None;
    loop {
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(lock_path) {
            // The holder's process id, so a waiter of the same process knows who has it.
            let _ = std::io::Write::write_all(&mut file, std::process::id().to_string().as_bytes());
            return FileLock(Some(lock_path.to_path_buf()));
        }
        // A lock held by another thread of THIS process is never stuck: a thread lets go of it
        // when it ends, even when it panics. Such a holder can be slow (seen 2026-11-30: 1.1 s
        // inside the critical section on a loaded machine, a file written to the disk under a scan)
        // and then every waiter used to give up after a second and write beside it, losing its update.
        let ours = std::fs::read_to_string(lock_path).is_ok_and(|text| text.trim() == std::process::id().to_string());
        let modified = std::fs::metadata(lock_path).and_then(|m| m.modified()).ok();
        if modified != holder_stamp {
            holder_stamp = modified;
            holder_since = std::time::Instant::now();
        }
        let stale = modified.and_then(|at| at.elapsed().ok()).is_some_and(|age| age > LOCK_STALE);
        // A stale lock that cannot be removed (a folder that refuses deletes) is waited out like
        // a held one: retrying at once made this loop spin without ever reaching the time limit.
        if stale && std::fs::remove_file(lock_path).is_ok() {
            continue;
        }
        if (!ours && holder_since.elapsed() > LOCK_WAIT) || started.elapsed() > LOCK_WAIT_MAX {
            return FileLock(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The lock file of the state file `state`: the same name with `.lock` added.
pub fn lock_path_of(state: &Path) -> PathBuf {
    let name = state.file_name().and_then(|n| n.to_str()).unwrap_or("state");
    state.with_file_name(format!("{name}.lock"))
}

/// Read a state file that holds JSON for a read-modify-write. A file that is
/// not there is `Some(None)` (start from nothing); a file that cannot be READ
/// right now (another program holds it, no permission) is `None`: the caller
/// keeps the file and skips its update, never writing an empty state over it.
///
/// A file that holds nothing but NUL bytes or white space is `Some(None)`
/// too: there is no state in it to keep. A power loss right after a write
/// leaves a state file of the right size filled with NUL bytes (measured
/// 2026-11-25: two state files written four minutes before an unexpected
/// shutdown), and keeping it would skip every later update for good.
///
/// A file whose content does not parse (half a document, text followed by
/// NUL bytes, bytes that are no text) will never parse later either: writes
/// are a rename, so nobody ever sees a file while it is being written. It is
/// set aside as `<name>.corrupt` (the newest one is kept, for a person who
/// wants to look) and the state starts again from nothing. Keeping it used to
/// skip every later update for good, the same freeze as the NUL file.
pub fn read_json_for_update<T: serde::de::DeserializeOwned>(path: &Path) -> Option<Option<T>> {
    let text = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    let parsed = text.as_deref().map(|text| {
        if text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).is_empty() {
            return Ok(None);
        }
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map(Some)
    });
    match parsed {
        Some(Ok(state)) => Some(state),
        _ => {
            set_aside(path);
            Some(None)
        }
    }
}

/// Move a state file that cannot be parsed out of the way, as `<name>.corrupt`. Nothing is
/// touched while the directory is held (a measurement run changes nothing beside the store).
fn set_aside(path: &Path) {
    if is_held(path) {
        return;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("state");
    let aside = path.with_file_name(format!("{name}.corrupt"));
    let _ = std::fs::remove_file(&aside);
    let _ = std::fs::rename(path, &aside);
}

/// `EventStore::open_existing`, or a read-only open while the directory is held.
pub fn open_existing(db_path: &Path) -> anyhow::Result<EventStore> {
    if is_held(db_path) {
        return EventStore::open_read_only(db_path);
    }
    EventStore::open_existing(db_path)
}

/// The hook's own main open: `EventStore::new` (which may create the store,
/// finish its schema and checkpoint it), or a read-only open while held - a
/// held call never creates a store that is not there.
pub fn open_for_hook(db_path: &Path) -> Option<EventStore> {
    if is_held(db_path) {
        return EventStore::open_read_only(db_path).ok();
    }
    EventStore::new(db_path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock that keeps changing hands is busy, not stuck: six hooks that each hold it for 300 ms
    /// (1.8 s in all) all take it for real. Waiting a second in all made the last ones give up and
    /// write beside the others, losing their updates.
    #[test]
    fn a_waiter_outlasts_a_lock_that_keeps_changing_hands() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let lock_file = lock_file.clone();
                std::thread::spawn(move || {
                    let held = lock(&lock_file);
                    let taken = held.is_taken();
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    taken
                })
            })
            .collect();
        let taken: Vec<bool> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(taken, vec![true; 6], "every waiter got the lock for real");
    }

    /// A holder of the same process that is slow (here 1.5 s, longer than the second a waiter gives
    /// a stuck holder) is not stuck: the waiter still gets the lock for real.
    #[test]
    fn a_waiter_outlasts_a_slow_holder_of_its_own_process() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        let held = lock(&lock_file);
        assert!(held.is_taken());
        let waiter = {
            let lock_file = lock_file.clone();
            std::thread::spawn(move || lock(&lock_file).is_taken())
        };
        std::thread::sleep(std::time::Duration::from_millis(1500));
        drop(held);
        assert!(waiter.join().unwrap(), "the waiter waited for the slow holder instead of writing beside it");
    }

    /// A lock held by ANOTHER process that never lets go is still given up on after a second (a
    /// hook that died must not hold a tool call).
    #[test]
    fn a_waiter_still_gives_up_on_a_stuck_lock_of_another_process() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        std::fs::write(&lock_file, (std::process::id() + 1).to_string()).unwrap();
        let started = std::time::Instant::now();
        let waited = lock(&lock_file);
        assert!(!waited.is_taken());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(lock_file.exists(), "a lock this call did not take is not removed");
    }

    #[test]
    fn many_threads_writing_one_state_file_always_leave_one_whole_value() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let handles: Vec<_> = (0..10)
            .map(|n| {
                let state = state.clone();
                std::thread::spawn(move || {
                    for round in 0..20 {
                        write(&state, format!("[\"{n}-{round}\"]{}", " ".repeat(n * 700))).unwrap();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let text = std::fs::read_to_string(&state).unwrap();
        let parsed: Vec<String> = serde_json::from_str(&text).expect("whole JSON, nothing left over from a longer write");
        assert_eq!(parsed.len(), 1);
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 1, "no temporary file is left behind: {names:?}");
    }

    #[test]
    fn a_state_file_that_cannot_be_parsed_is_told_apart_from_one_that_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
        // A file that does not parse is told apart by what is left beside it: it is set aside.
        std::fs::write(&state, "[\"a\"] and more").unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
        assert_eq!(std::fs::read_to_string(dir.path().join("state.json.corrupt")).unwrap(), "[\"a\"] and more");
        std::fs::write(&state, "[\"a\"]").unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(Some(vec!["a".to_string()])));
    }

    #[test]
    fn a_state_file_a_power_loss_filled_with_nul_bytes_starts_again_from_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        std::fs::write(&state, vec![0u8; 21015]).unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None), "no state in it to keep");
        std::fs::write(&state, "").unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
    }

    /// What a power loss leaves when the file is larger than one disk block: the start of the
    /// document, then NUL bytes. It never parses again, so it is set aside and the state starts
    /// from nothing; the same for half a document and for bytes that are no text. A file that
    /// parses is never touched.
    #[test]
    fn a_state_file_that_will_never_parse_is_set_aside_and_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let aside = dir.path().join("state.json.corrupt");
        let cases: [&[u8]; 4] = [b"[\"a\",\"b\0\0\0\0", b"\0\0[\"a\"]", b"{\"half\": [1, 2", &[0xff, 0xfe, 0x00, 0x41]];
        for broken in cases {
            std::fs::write(&state, broken).unwrap();
            assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None), "{broken:?}");
            assert!(!state.exists(), "the broken file is out of the way");
            assert_eq!(std::fs::read(&aside).unwrap(), broken, "and kept beside it for a look");
        }
        std::fs::write(&state, "[\"a\"]").unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(Some(vec!["a".to_string()])));
        assert!(state.exists(), "a file that parses stays where it is");
    }

    /// A held directory (a measurement run) changes nothing: the broken file stays.
    #[test]
    fn a_held_directory_sets_nothing_aside() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let state = dir.path().join("state.json");
        std::fs::write(&state, "{\"half\": [1, 2").unwrap();
        let _hold = hold(&db);
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
        assert!(state.exists() && !dir.path().join("state.json.corrupt").exists());
    }

    #[test]
    fn a_durable_write_lands_whole_and_replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("choice.json");
        write_durable(&state, "{\"mode\":\"off\"}").unwrap();
        write_durable(&state, "{\"mode\":\"on\"}").unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "{\"mode\":\"on\"}");
        let left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, vec!["choice.json".to_string()], "no temporary file is left behind");
    }

    /// A lock file that is old and cannot be removed is waited out, not retried without end.
    #[test]
    fn a_stale_lock_that_cannot_be_removed_is_waited_out() {
        let dir = tempfile::tempdir().unwrap();
        // A folder under the lock's name: creating the lock file fails, and removing it as a file fails too.
        let lock_path = dir.path().join("state.json.lock");
        std::fs::create_dir(&lock_path).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let _ = std::fs::File::open(&lock_path).and_then(|f| f.set_modified(old));
        let started = std::time::Instant::now();
        let taken = lock(&lock_path);
        assert!(taken.0.is_none(), "no lock was taken");
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "and the wait ended: {:?}", started.elapsed());
    }

    #[test]
    fn a_held_directory_skips_writes_and_a_released_one_takes_them_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let state = dir.path().join("state.json");
        {
            let _hold = hold(&db);
            assert!(is_held(&state));
            write(&state, "held").unwrap();
            assert!(!state.exists(), "a held directory must take no write");
        }
        assert!(!is_held(&state));
        write(&state, "free").unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "free");
    }

    #[test]
    fn holding_one_directory_never_silences_another() {
        let held_dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let _hold = hold(&held_dir.path().join("t.db"));
        let state = other.path().join("state.json");
        write(&state, "written").unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "written");
    }

    #[test]
    fn a_copy_hold_skips_every_state_write_but_the_telemetry_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        std::fs::write(&db, b"x").unwrap();
        thor_core::copy_mode::write_marker(&db, &Default::default()).unwrap();
        assert!(is_copy(&db));
        let _hold = hold_for(&db, false).expect("a copy store is always held");
        let state = dir.path().join("eval-debt-state.json");
        write(&state, "no").unwrap();
        assert!(!state.exists(), "a copy takes no state write");
        let telemetry = thor_core::copy_mode::telemetry_path(&db);
        write(&telemetry, "yes\n").unwrap();
        assert!(telemetry.exists(), "the per-machine telemetry sidecar stays writable");
    }

    #[test]
    fn a_plain_store_is_not_held_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(hold_for(&db, false).is_none());
        let _h = hold_for(&db, true).expect("no_record holds");
        assert!(is_held(&dir.path().join("state.json")));
    }
}
