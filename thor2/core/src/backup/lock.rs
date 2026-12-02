use super::*;

/// The file in the backup repository's own `.git` folder that says a backup is
/// running in it. It never sits beside the memory (so it is not one of the state
/// files the uninstall lists): the backup repository is kept by the uninstall on
/// purpose, and a lock left in it goes stale after an hour.
pub(crate) const RUN_LOCK_NAME: &str = "thor-backup.lock";

/// A lock this old belongs to a run that was killed (Claude Code stops a hook at
/// its time limit, a machine can lose power): no run takes this long, because
/// every git command is stopped at its own limit. It is taken over.
const RUN_LOCK_STALE: Duration = Duration::from_secs(3600);

/// A backup running in this repository. The lock goes when this value does.
pub(crate) struct RunLockGuard {
    pub(crate) path: PathBuf,
}

impl Drop for RunLockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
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
    // Twice: the first attempt may find a stale lock, which is removed before the second.
    for _ in 0..2 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
                return RunLock::Taken(RunLockGuard { path });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                match age {
                    Some(age) if age >= RUN_LOCK_STALE => {
                        let _ = std::fs::remove_file(&path);
                    }
                    Some(age) => return RunLock::Busy { minutes: age.as_secs() / 60 },
                    // Its age cannot be read: treat it as fresh, never as a reason to run twice.
                    None => return RunLock::Busy { minutes: 0 },
                }
            }
            Err(_) => return RunLock::Unavailable,
        }
    }
    RunLock::Busy { minutes: 0 }
}
