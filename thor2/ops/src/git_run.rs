//! Running `git` for the commands that set up or pull from a backup: windowless, never asking
//! for a password, with git's own reason when it fails.

use anyhow::{bail, Result};
use std::path::Path;
use std::time::Duration;

/// Run `git` (in `dir` when given) and return what it printed. `limit` stops a git that hangs on
/// a share that does not answer; `None` waits as long as git takes (a first push of a long log).
/// A failure carries git's own reason: its first "fatal:" line, else its last line, so a caller
/// can recognise a refusal such as "dubious ownership".
pub fn run(dir: Option<&Path>, args: &[&str], limit: Option<Duration>) -> Result<String> {
    let mut command = std::process::Command::new("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    command.args(args).env("GIT_TERMINAL_PROMPT", "0");
    let first_word = args.first().copied().unwrap_or("");
    let output = crate::limited::output_within(&mut command, limit).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => anyhow::anyhow!("git {first_word} took longer than {} seconds", limit.map(|l| l.as_secs()).unwrap_or_default()),
        _ => anyhow::anyhow!("git could not be started ({e}); git is needed, and the install command installs it"),
    })?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&output.stderr);
    let why = err
        .lines()
        .find_map(|l| l.trim().strip_prefix("fatal:").map(|r| r.trim().to_string()))
        .or_else(|| err.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()))
        .unwrap_or_else(|| "no reason given".to_string());
    bail!("git {first_word} failed: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_s_own_reason_is_kept_and_the_output_comes_back_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        if run(None, &["--version"], None).is_err() {
            return; // no git on this machine
        }
        assert!(run(None, &["--version"], None).unwrap().starts_with("git version"));
        let err = run(Some(dir.path()), &["rev-parse", "--git-dir"], Some(Duration::from_secs(30))).unwrap_err().to_string();
        assert!(err.starts_with("git rev-parse failed: ") && err.contains("not a git repository"), "{err}");
    }
}
