//! The store's own directory, and the one promise a hook call can make about
//! it: `serve hook --no-record` leaves every file there exactly as it found
//! it - the store, its SQLite companions, and every state file beside it
//! (`eval-debt-state.json`, `session-watermark.json`, `capture-owed.json`,
//! `teeth-asked.json`, the guard markers, the decay stamp, ...).
//!
//! Why: a measurement run that skips only the delivery writes still writes
//! state files (a session line into `eval-debt-state.json`, every other file a
//! hook arm keeps), so the flag's promise, "leave no trace", has to cover the
//! directory the log lives in and not only the log.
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
    if writes_skipped() {
        return Err(skipped_for_want_of_the_lock());
    }
    if is_held(path) {
        return Ok(());
    }
    thor_core::file_write::write_in_one_piece(path, contents.as_ref())
}

/// `write`, for a file that holds a person's own choice (a mode, a folder they named, a yes or
/// a no): the text is also flushed to the disk before the rename, so a power loss right after
/// it cannot leave the file empty or half written and turn a "no" back into the default. Such
/// files are written when the person changes something, not at every hook call, so the flush
/// costs nothing that is felt. The state THOR writes at every call is not flushed: it is
/// rebuilt by itself when it is lost (`read_json_for_update`).
pub fn write_durable(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if writes_skipped() {
        return Err(skipped_for_want_of_the_lock());
    }
    if is_held(path) {
        return Ok(());
    }
    thor_core::file_write::write_in_one_piece_durably(path, contents.as_ref())
}

/// `write` for a file that is written whatever the folder's hold says: a copy's own evaluation
/// state (a copy holds its folder against every other write), a file the installer or the ship
/// job writes. The same one-piece write, so a reader never sees half a file.
pub fn write_always(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    if writes_skipped() {
        return Err(skipped_for_want_of_the_lock());
    }
    thor_core::file_write::write_in_one_piece(path, contents.as_ref())
}

/// A lock file older than this was left by a hook that died. A writer holds the lock for
/// milliseconds (a read, a change in memory, one file written); the longest hold measured was 1.1 s
/// on a machine under heavy load, so ten seconds is nine times that and still short enough that
/// the one hook that meets a dead holder's lock waits it out rather than stalls a session.
const LOCK_STALE: std::time::Duration = std::time::Duration::from_secs(10);
/// The most a change waits for the lock in all. It outlasts `LOCK_STALE`, so a lock left by a dead
/// holder always turns stale inside the wait; only a live holder that keeps taking the lock again
/// can outlast it, and then the update is SKIPPED, never written without the lock.
const LOCK_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(15);
/// A takeover claim older than this was left by a hook that died while taking a lock over.
const CLAIM_STALE: std::time::Duration = std::time::Duration::from_secs(2);

thread_local! {
    /// How many locks of this thread were given up on (the wait ran out with a live holder).
    /// While one is alive the thread writes nothing through this module (`write`).
    static UNTAKEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The error of a write that is skipped because this thread's lock was not taken.
fn skipped_for_want_of_the_lock() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::WouldBlock,
        "the state file is locked by another process: this update was skipped, not written without the lock",
    )
}

fn writes_skipped() -> bool {
    UNTAKEN.with(|n| n.get() > 0)
}

/// A lock file, removed when dropped. Not taken means the directory is held (every write is
/// skipped anyway) or the lock stayed with a live holder past the wait (`skipping`: every write of
/// this thread through this module is refused until the guard is dropped, so nothing is changed
/// beside the holder).
pub struct FileLock {
    path: Option<PathBuf>,
    skipping: bool,
}

impl FileLock {
    /// Whether this lock was really taken (not given up on, and not skipped for a held folder).
    pub fn is_taken(&self) -> bool {
        self.path.is_some()
    }

    fn none() -> FileLock {
        FileLock { path: None, skipping: false }
    }

    fn untaken() -> FileLock {
        UNTAKEN.with(|n| n.set(n.get() + 1));
        FileLock { path: None, skipping: true }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
        if self.skipping {
            UNTAKEN.with(|n| n.set(n.get().saturating_sub(1)));
        }
    }
}

/// What creating the lock file came to.
enum Created {
    Taken(FileLock),
    /// The file is there: a holder has it, wait for it.
    Held,
    /// Refused with no lock file to be seen. On Windows a lock file that is being deleted
    /// answers "access denied" for a moment; a folder nobody may write in answers it for good.
    Denied,
    /// The file cannot be made at all (the folder is not there, a full disk): waiting never helps.
    Unwritable,
}

/// How long a refusal with no lock file in sight is treated as a holder's lock going away,
/// before it counts as a folder that cannot be written. A lock is held for milliseconds.
const DENIED_GRACE: std::time::Duration = std::time::Duration::from_millis(250);

/// Create the lock file and put this process's id in it.
fn create_lock(lock_path: &Path) -> Created {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(lock_path) {
        Ok(mut file) => {
            // The holder's process id, so a waiter of the same process knows who has it.
            let _ = std::io::Write::write_all(&mut file, std::process::id().to_string().as_bytes());
            Created::Taken(FileLock { path: Some(lock_path.to_path_buf()), skipping: false })
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || lock_path.exists() => Created::Held,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Created::Denied,
        Err(_) => Created::Unwritable,
    }
}

/// The age of the file `path` by its own modified time, `None` when it is not there or its time
/// cannot be read (or lies in the future).
fn age_of(path: &Path) -> Option<std::time::Duration> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

/// The lock that guards a read-modify-write of one state file: `lock_path` is a file beside it
/// (`lock_path_of`).
///
/// NEVER WITHOUT THE LOCK. A holder keeps the lock for milliseconds; one that died leaves it for
/// ever. So the lock file's own age decides: a lock younger than `LOCK_STALE` is waited for (short
/// sleeps), an older one belongs to a holder that is gone and is taken over. Giving up after a
/// short wait and writing beside the holder would lose updates (a holder can stall for over a
/// second on a loaded machine). If the wait passes `LOCK_WAIT_MAX` with a lock that stays fresh (a live
/// holder that keeps taking it again), the guard comes back NOT taken and every write of this
/// thread through this module fails with `WouldBlock` until it is dropped: the callers write
/// best effort (`let _ = write(..)`) and read the file again at the next call. In the ordinary case
/// the lock is free or held for milliseconds and nothing here is slow.
pub fn lock(lock_path: &Path) -> FileLock {
    lock_with(lock_path, LOCK_STALE, LOCK_WAIT_MAX)
}

/// `lock` with the stale age and the longest wait passed in.
fn lock_with(lock_path: &Path, stale_after: std::time::Duration, wait_max: std::time::Duration) -> FileLock {
    if is_held(lock_path) {
        return FileLock::none();
    }
    let started = std::time::Instant::now();
    let mut denied_since: Option<std::time::Instant> = None;
    loop {
        match create_lock(lock_path) {
            Created::Taken(taken) => return taken,
            Created::Unwritable => return FileLock::untaken(),
            Created::Denied => {
                if denied_since.get_or_insert_with(std::time::Instant::now).elapsed() > DENIED_GRACE {
                    return FileLock::untaken();
                }
            }
            Created::Held => denied_since = None,
        }
        // A lock held by another thread of THIS process is never dead: a thread lets go of it
        // when it ends, even when it panics, however slow it is.
        let ours = std::fs::read_to_string(lock_path).is_ok_and(|text| text.trim() == std::process::id().to_string());
        if !ours && age_of(lock_path).is_some_and(|age| age > stale_after) {
            if let Some(taken) = take_over(lock_path, stale_after) {
                return taken;
            }
        }
        if started.elapsed() > wait_max {
            return FileLock::untaken();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Take over a lock that looks stale. Exactly one waiter at a time may remove it: the one that
/// creates the claim file beside it. Under the claim the age is checked again, so a lock another
/// waiter took over a moment ago (and so is fresh) is never removed, and the lock is created at
/// once; a waiter that loses any of these goes back to waiting.
fn take_over(lock_path: &Path, stale_after: std::time::Duration) -> Option<FileLock> {
    let claim = lock_path.with_file_name(format!("{}.takeover", lock_path.file_name()?.to_string_lossy()));
    if std::fs::OpenOptions::new().write(true).create_new(true).open(&claim).is_err() {
        // Someone else is taking it over, or a claim was left behind by one that died doing it.
        if age_of(&claim).is_some_and(|age| age > CLAIM_STALE) {
            let _ = std::fs::remove_file(&claim);
        }
        return None;
    }
    if age_of(lock_path).is_some_and(|age| age > stale_after) {
        let _ = std::fs::remove_file(lock_path);
    }
    let taken = match create_lock(lock_path) {
        Created::Taken(taken) => Some(taken),
        Created::Held | Created::Denied | Created::Unwritable => None,
    };
    let _ = std::fs::remove_file(&claim);
    taken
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
/// leaves a state file of the right size filled with NUL bytes, and keeping it
/// would skip every later update for good.
///
/// A file whose content does not parse (half a document, text followed by
/// NUL bytes, bytes that are no text) will never parse later either: writes
/// are a rename, so nobody ever sees a file while it is being written. It is
/// set aside as `<name>.corrupt` (the newest one is kept, for a person who
/// wants to look) and the state starts again from nothing. Keeping it would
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

/// A locked read-modify-write of one JSON state file: takes the file's lock, reads it
/// (`read_json_for_update`; a missing or set-aside file starts from `T::default()`), applies
/// `change`, writes the result in one piece (only when `change` altered the state) and returns what `change` returned. Errors, naming
/// the file, when the file cannot be read right now or the lock was not taken; `change` has not
/// run then, and the file is left as it was. A write failure is an error too. While the folder is
/// held (`hold`) the change is computed but nothing is written.
pub fn update_json<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    update_json_with(path, write, change)
}

/// `update_json` for a file that holds a person's own choice: written with `write_durable`.
pub fn update_json_durable<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    update_json_with(path, write_durable, change)
}

fn update_json_with<T, R>(
    path: &Path,
    write_file: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
    change: impl FnOnce(&mut T) -> R,
) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    let _lock = lock(&lock_path_of(path));
    if writes_skipped() {
        return Err(skipped_for_want_of_the_lock());
    }
    let Some(read) = read_json_for_update::<T>(path) else {
        let message = format!("{} cannot be read right now: update skipped", path.display());
        return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, message));
    };
    let mut state = read.unwrap_or_default();
    let before = serde_json::to_vec_pretty(&state).map_err(std::io::Error::other)?;
    let result = change(&mut state);
    let after = serde_json::to_vec_pretty(&state).map_err(std::io::Error::other)?;
    if after != before {
        write_file(path, after)?;
    }
    Ok(result)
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
    /// (1.8 s in all) all take it for real. A waiter that gave up after a second would write beside
    /// the others and lose their updates.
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

    /// A holder of the same process that is slow (here 1.5 s, far below `LOCK_WAIT_MAX`) is not
    /// stuck: the waiter still gets the lock for real.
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

    const MS: fn(u64) -> std::time::Duration = std::time::Duration::from_millis;

    /// A lock file as another process leaves it: a foreign process id, and a modified time `age` ago.
    fn foreign_lock(path: &Path, age: std::time::Duration) {
        std::fs::write(path, (std::process::id() + 1).to_string()).unwrap();
        let old = std::time::SystemTime::now() - age;
        std::fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(old).unwrap();
    }

    /// A lock left by a holder that died (a foreign process id, a modified time long ago) is taken
    /// over, and the lock then belongs to the new holder alone.
    #[test]
    fn a_stale_lock_of_another_process_is_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        foreign_lock(&lock_file, std::time::Duration::from_secs(3600));
        let started = std::time::Instant::now();
        let held = lock_with(&lock_file, MS(500), MS(5_000));
        assert!(held.is_taken(), "a dead holder's lock is taken over");
        assert!(started.elapsed() < MS(2_000), "at once, not after the whole wait: {:?}", started.elapsed());
        assert_eq!(std::fs::read_to_string(&lock_file).unwrap(), std::process::id().to_string(), "the lock is ours now");
        assert!(!lock_file.with_file_name("state.json.lock.takeover").exists(), "the claim is gone");
    }

    /// A lock of another process that is still fresh is waited for; when the wait runs out with the
    /// lock still fresh the guard is not taken and nothing is written beside the holder: the write
    /// is refused, and a later one, once the guard is gone, goes through.
    #[test]
    fn a_fresh_lock_of_another_process_is_waited_for_and_then_the_write_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        let state = dir.path().join("state.json");
        foreign_lock(&lock_file, MS(0));
        let started = std::time::Instant::now();
        {
            let held = lock_with(&lock_file, std::time::Duration::from_secs(60), MS(300));
            assert!(!held.is_taken(), "a live holder's lock is not taken over");
            assert!(started.elapsed() >= MS(300), "it was waited for first: {:?}", started.elapsed());
            let refused = write(&state, "blind").unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::WouldBlock);
            assert!(write_durable(&state, "blind").is_err() && write_always(&state, "blind").is_err());
            assert!(!state.exists(), "nothing was written without the lock");
            assert!(lock_file.exists(), "the holder's lock is untouched");
        }
        write(&state, "free").unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "free", "the guard is gone: writing works again");
    }

    /// A lock file that cannot be made at all (the folder is not there) is no holder: the guard
    /// comes back not taken at once instead of waiting out the whole wait for a lock that does not
    /// exist.
    #[test]
    fn a_lock_in_a_folder_that_is_not_there_is_given_up_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("no-such-folder").join("state.json.lock");
        let started = std::time::Instant::now();
        let held = lock_with(&lock_file, MS(500), std::time::Duration::from_secs(5));
        assert!(!held.is_taken());
        assert!(started.elapsed() < MS(1_000), "not waited for: {:?}", started.elapsed());
    }

    /// Eight waiters meet a dead holder's lock at the same moment: exactly one at a time takes it
    /// over and none ever holds it together with another.
    #[test]
    fn waiters_that_meet_a_stale_lock_together_take_it_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let lock_file = dir.path().join("state.json.lock");
        foreign_lock(&lock_file, std::time::Duration::from_secs(3600));
        let inside = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (lock_file, inside, barrier) = (lock_file.clone(), inside.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    let held = lock_with(&lock_file, MS(500), std::time::Duration::from_secs(20));
                    let others = inside.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    std::thread::sleep(MS(20));
                    inside.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    (held.is_taken(), others)
                })
            })
            .collect();
        for handle in handles {
            let (taken, others) = handle.join().unwrap();
            assert!(taken, "every waiter got its turn");
            assert_eq!(others, 0, "nobody held the lock together with another");
        }
    }

    /// The child of `two_processes_never_lose_an_update`: adds one to a counter file 100 times,
    /// each time under the lock. Does nothing unless the parent test started it.
    #[test]
    fn counter_child() {
        let Ok(dir) = std::env::var("THOR_LOCK_TEST_DIR") else { return };
        let state = Path::new(&dir).join("counter.json");
        for _ in 0..100 {
            let _held = lock(&lock_path_of(&state));
            let n: u64 = std::fs::read_to_string(&state).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            write(&state, (n + 1).to_string()).expect("the lock was taken, so the write is allowed");
        }
    }

    /// Two real processes (this test binary, started twice) add to one counter file under the lock
    /// at the same time and lose no update.
    #[test]
    fn two_processes_never_lose_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let spawn = || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["store_dir::tests::counter_child", "--exact", "--test-threads=1"])
                .env("THOR_LOCK_TEST_DIR", dir.path())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let (mut a, mut b) = (spawn(), spawn());
        assert!(a.wait().unwrap().success() && b.wait().unwrap().success());
        let total: u64 = std::fs::read_to_string(dir.path().join("counter.json")).unwrap().trim().parse().unwrap();
        assert_eq!(total, 200, "no update was lost");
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
        let taken = lock_with(&lock_path, std::time::Duration::from_secs(10), std::time::Duration::from_millis(800));
        assert!(!taken.is_taken(), "no lock was taken");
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

    #[derive(Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Counter {
        n: u32,
    }

    #[test]
    fn update_json_starts_from_default_when_the_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("counter.json");
        let seen = update_json::<Counter, u32>(&path, |c| {
            c.n += 1;
            c.n
        })
        .unwrap();
        assert_eq!(seen, 1);
        assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 1 })));
    }

    #[test]
    fn update_json_keeps_and_changes_existing_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("counter.json");
        std::fs::write(&path, r#"{"n":41}"#).unwrap();
        update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
        assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 42 })));
    }

    #[test]
    fn update_json_sets_a_damaged_file_aside_and_still_lands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("counter.json");
        std::fs::write(&path, "{\"n\": 4").unwrap();
        update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
        assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 1 })));
        assert!(dir.path().join("counter.json.corrupt").exists());
    }

    #[test]
    fn update_json_loses_no_update_across_threads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("counter.json");
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 100 })));
    }
}
