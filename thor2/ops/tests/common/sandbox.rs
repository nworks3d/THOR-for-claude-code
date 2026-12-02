//! A temporary home folder and the commands that run in it.

use crate::common::InHome;
use std::path::Path;
use std::process::Command;

/// A throwaway home folder. Everything started through `command` runs in it (see `InHome`),
/// and it is deleted when the sandbox is dropped.
pub struct Sandbox {
    home: tempfile::TempDir,
}

impl Sandbox {
    pub fn new() -> Self {
        Self { home: tempfile::tempdir().expect("a temporary home folder") }
    }

    pub fn home(&self) -> &Path {
        self.home.path()
    }

    /// `program` ready to run in this home folder.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command.in_home(self.home());
        command
    }
}
