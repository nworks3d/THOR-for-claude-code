//! One git command in the sandbox: its own global configuration, no shared hooks.

use std::path::Path;

/// Run `git -C <dir> <args>` and return its trimmed stdout; a failing git panics with its stderr.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    crate::common::apply_sandbox(&mut command);
    let out = command.arg("-C").arg(dir).args(args).output().expect("git must be on PATH");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}
