//! What the integration tests of `ops` share: one sandbox for every program a test starts.
//!
//! A test never lets a program it starts reach the real home folder, the real Claude Code
//! files, the real git configuration or the scheduled tasks of the machine it runs on.
//! `InHome::in_home` is the one place that says how; `sandbox.rs` wraps it in a temporary
//! home folder, `layout.rs` names where a program keeps its memory in that folder and
//! `git.rs` runs git in it. A test file declares only the parts it uses with
//! `#[path = "common/<part>.rs"] mod <part>;`, so no part is ever compiled without being
//! used; `layout.rs` and `git.rs` add methods to `Sandbox`, so they come with `sandbox.rs`.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// A command that runs in a home folder of the test's own.
pub trait InHome {
    /// Run in `home` as the user's home folder, with everything that would otherwise reach
    /// outside it pointed into it or removed:
    /// - `HOME`, `USERPROFILE`, `LOCALAPPDATA` and `APPDATA` name folders inside `home`;
    /// - `CLAUDE_CONFIG_DIR` is removed, because a person who runs the tests with it set
    ///   would otherwise move Claude Code's files (settings, commands, transcripts) out of
    ///   the test's home folder, into their own;
    /// - `GIT_CONFIG_GLOBAL` is a file in `home` and the system git configuration is off, so
    ///   git never runs a hook dispatcher or a setting of the machine;
    /// - `THOR_SCHTASKS_XML` is a file in `home` (`tasks.xml`, absent unless the test writes
    ///   it), so `doctor` never reads the machine's own scheduled tasks.
    fn in_home(&mut self, home: impl AsRef<OsStr>) -> &mut Self;
}

impl InHome for Command {
    fn in_home(&mut self, home: impl AsRef<OsStr>) -> &mut Self {
        let home = Path::new(home.as_ref());
        self.env("HOME", home)
            .env("USERPROFILE", home)
            .env("LOCALAPPDATA", home.join("localappdata"))
            .env("APPDATA", home.join("appdata"))
            .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("THOR_SCHTASKS_XML", home.join("tasks.xml"))
            .env_remove("CLAUDE_CONFIG_DIR")
    }
}
