/// What a backup run did, as a value a caller can match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupResult {
    /// Another run holds the backup folder: nothing was done.
    Busy,
    /// The last copy is younger than the debounce: nothing was done.
    Fresh,
    /// The export matched the last copy: nothing to commit.
    Unchanged,
    /// Committed in a folder with no remote: the copy stays on this machine.
    Local,
    /// Committed and pushed to the remote.
    Pushed,
}

impl BackupResult {
    /// The word a program prints for another program to read (`--outcome`).
    pub fn word(self) -> &'static str {
        match self {
            BackupResult::Busy => "busy",
            BackupResult::Fresh => "fresh",
            BackupResult::Unchanged => "unchanged",
            BackupResult::Local => "local",
            BackupResult::Pushed => "pushed",
        }
    }

    pub fn from_word(word: &str) -> Option<BackupResult> {
        [BackupResult::Busy, BackupResult::Fresh, BackupResult::Unchanged, BackupResult::Local, BackupResult::Pushed]
            .into_iter()
            .find(|r| r.word() == word.trim())
    }

    /// Whether the run looked at the log and settled with the backup folder (anything but a run
    /// that was skipped), so the time of the last copy moves.
    pub fn ran(self) -> bool {
        !matches!(self, BackupResult::Busy | BackupResult::Fresh)
    }
}

/// The result of one backup run: what happened, and the plain line that says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOutcome {
    pub result: BackupResult,
    line: String,
}

impl BackupOutcome {
    pub(crate) fn new(result: BackupResult, line: String) -> BackupOutcome {
        BackupOutcome { result, line }
    }
}

impl std::fmt::Display for BackupOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.line)
    }
}
