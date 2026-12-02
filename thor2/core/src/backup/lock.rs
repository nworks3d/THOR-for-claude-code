use super::*;

use std::fs::TryLockError;

/// The file in the backup repository's own `.git` folder that carries the
/// run lock. It never sits beside the memory (so it is not one of the state
/// files the uninstall lists): the backup repository is kept by the uninstall
/// on purpose.
pub(crate) const RUN_LOCK_NAME: &str = "thor-backup.lock";

/// A backup running in this repository. The operating system's lock on the
/// open file is the lock: it goes when this value is dropped, and also when
/// the process dies (Claude Code stops a hook at its time limit, a machine can
/// lose power), so a killed run never leaves a lock behind that needs a
/// timeout. The file itself stays on disk; removing it would let two runs hold
/// locks on two different files.
pub(crate) struct RunLockGuard {
    _file: std::fs::File,
}

pub(crate) enum RunLock {
    Taken(RunLockGuard),
    /// Another backup holds it, and has for this long.
    Busy { minutes: u64 },
    /// A lock could not be made here (no `.git` folder to hold it, no right to
    /// write). The backup goes on without: a lock problem never stops a backup.
    Unavailable,
}

/// Take the one-backup-at-a-time lock of `repo` (see `backup_inner`).
pub(crate) fn take_run_lock(repo: &Path) -> RunLock {
    let git_dir = repo.join(".git");
    if !git_dir.is_dir() {
        return RunLock::Unavailable;
    }
    let path = git_dir.join(RUN_LOCK_NAME);
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path) else {
        return RunLock::Unavailable;
    };
    match file.try_lock() {
        Ok(()) => {
            // The write moves the file's modification time to now, which is
            // what a waiting run reports as "started N min ago".
            let _ = writeln!(file, "{}", std::process::id());
            RunLock::Taken(RunLockGuard { _file: file })
        }
        Err(TryLockError::WouldBlock) => {
            let minutes = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map_or(0, |age| age.as_secs() / 60);
            RunLock::Busy { minutes }
        }
        Err(TryLockError::Error(_)) => RunLock::Unavailable,
    }
}
