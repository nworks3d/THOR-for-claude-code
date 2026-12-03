//! Runs `serve` (usually `serve hook`) once with a payload on stdin, in the sandbox.
//! Every test program that declares this file uses a part of it.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

/// One run of `serve` in the sandbox, ready to be started with [`Serve::run`].
pub struct Serve {
    command: Command,
}

/// What a finished run printed and how it ended.
#[derive(Debug)]
pub struct Ran {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// `serve --db <db> hook`.
pub fn hook(db: &Path) -> Serve {
    hook_program(env!("CARGO_BIN_EXE_serve"), db)
}

/// `<program> --db <db> hook` where `program` is a copy of `serve`.
pub fn hook_program(program: impl AsRef<OsStr>, db: &Path) -> Serve {
    serve_program(program, [OsStr::new("--db"), db.as_os_str(), OsStr::new("hook")])
}

/// `serve <args>`, with the sandbox's environment.
pub fn serve<'a>(args: impl IntoIterator<Item = &'a OsStr>) -> Serve {
    serve_program(env!("CARGO_BIN_EXE_serve"), args)
}

/// `<program> <args>` where `program` is a copy of `serve`, with the sandbox's environment.
pub fn serve_program<'a>(program: impl AsRef<OsStr>, args: impl IntoIterator<Item = &'a OsStr>) -> Serve {
    let mut command = Command::new(program);
    crate::common::apply_sandbox(&mut command);
    command.args(args);
    Serve { command }
}

impl Serve {
    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.command.arg(arg);
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command.args(args);
        self
    }

    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.command.env(key, value);
        self
    }

    pub fn env_remove(mut self, key: impl AsRef<OsStr>) -> Self {
        self.command.env_remove(key);
        self
    }

    /// `HOME` and `USERPROFILE` both name `home`.
    pub fn home(self, home: &Path) -> Self {
        self.env("HOME", home).env("USERPROFILE", home)
    }

    pub fn current_dir(mut self, dir: &Path) -> Self {
        self.command.current_dir(dir);
        self
    }

    /// Change the command in a way the methods above do not cover.
    pub fn configure(mut self, change: impl FnOnce(&mut Command)) -> Self {
        change(&mut self.command);
        self
    }

    /// Start it, write `stdin` to it and wait for it. A write that fails because
    /// the program exited without reading is not an error here.
    pub fn run(mut self, stdin: impl ToString) -> Ran {
        let mut child = self
            .command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn serve");
        let _ = child.stdin.take().unwrap().write_all(stdin.to_string().as_bytes());
        let out = child.wait_with_output().expect("wait serve");
        Ran {
            status: out.status,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

impl Ran {
    /// What it printed, after checking that it exited 0.
    pub fn stdout_ok(self) -> String {
        assert!(self.status.success(), "the hook must always exit 0: {}", self.stderr);
        self.stdout
    }

    /// What it printed, after checking that it exited 0 and wrote nothing to stderr.
    pub fn stdout_clean(self) -> String {
        assert!(self.status.success(), "the hook must always exit 0: {}", self.stderr);
        assert!(self.stderr.is_empty(), "the hook must never write to stderr: {:?}", self.stderr);
        self.stdout
    }

    /// The one JSON value it printed (`Null` when it printed nothing), after checking that it exited 0.
    pub fn json_ok(self) -> serde_json::Value {
        let text = self.stdout_ok();
        if text.trim().is_empty() {
            return serde_json::Value::Null;
        }
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("hook JSON ({e}): {text}"))
    }

    /// The one JSON value it printed (`Null` when it printed nothing), after checking that it exited 0
    /// and wrote nothing to stderr.
    pub fn json_clean(self) -> serde_json::Value {
        let text = self.stdout_clean();
        if text.trim().is_empty() {
            return serde_json::Value::Null;
        }
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("hook JSON ({e}): {text}"))
    }

    /// The `additionalContext` of what it printed (empty when it printed nothing), after checking that it exited 0.
    pub fn context_ok(self) -> String {
        self.json_ok()["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_string()
    }
}

/// The stdout of one `serve hook` run. The hook must always exit 0 and never write to stderr.
pub fn run_hook(db: &Path, payload: &str) -> String {
    hook(db).run(payload).stdout_clean()
}
