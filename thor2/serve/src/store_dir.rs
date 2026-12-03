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
    acquire(lock_path, stale_after, wait_max)
}

/// `lock_with` that takes the lock even while the folder is held (for `write_always` files).
fn acquire(lock_path: &Path, stale_after: std::time::Duration, wait_max: std::time::Duration) -> FileLock {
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
    update_json_with(path, false, write, change)
}

/// `update_json` for a state file written even while the folder is held (`write_always`): the
/// lock is taken for real. It is for the copy's own state, which the hook updates under a hold.
pub fn update_json_always<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    update_json_with(path, true, write_always, change)
}

/// `update_json` for a file that holds a person's own choice: written with `write_durable`.
pub fn update_json_durable<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    update_json_with(path, false, write_durable, change)
}

/// The shared path of the `update_json` family: `while_held` takes the lock for real even while
/// the folder is held, and `write_file` is the write that fits the file.
fn update_json_with<T, R>(
    path: &Path,
    while_held: bool,
    write_file: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
    change: impl FnOnce(&mut T) -> R,
) -> std::io::Result<R>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    let lock_path = lock_path_of(path);
    let _lock = if while_held { acquire(&lock_path, LOCK_STALE, LOCK_WAIT_MAX) } else { lock(&lock_path) };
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
mod tests;
