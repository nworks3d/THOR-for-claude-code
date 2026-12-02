//! What the integration tests of `ops` share.

use std::ffi::OsStr;
use std::process::Command;

/// A command that runs in a home folder of the test's own.
pub trait InHome {
    /// Run in `home` as the user's home folder, and with `CLAUDE_CONFIG_DIR` removed: a person
    /// who runs the tests with that variable set would otherwise move Claude Code's files
    /// (settings, commands, transcripts) out of the test's home folder, into their own.
    fn in_home(&mut self, home: impl AsRef<OsStr>) -> &mut Self;
}

impl InHome for Command {
    fn in_home(&mut self, home: impl AsRef<OsStr>) -> &mut Self {
        self.env("USERPROFILE", home).env_remove("CLAUDE_CONFIG_DIR")
    }
}
