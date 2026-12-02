use super::*;
use crate::process::Finished;

/// Every program this file starts is started here, and nowhere else (a test
/// holds that). The backup runs from a hook or a scheduled task, which have no
/// console of their own, and Windows then gives each console program they start
/// (git, a dozen times per backup) a window of its own: a black box that
/// flashes in front of whatever the person was doing.
pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    crate::process::without_console_window(&mut command);
    command
}

/// How long a git command that only works on this computer may take. A
/// segment is at most 50 MB, so even `git add` of one is a matter of seconds.
pub(crate) const LOCAL_LIMIT: Duration = Duration::from_secs(60);

/// How long a git command that talks to the backup's remote may take in a run
/// nobody is waiting at by hand: the backup that starts with a session, which
/// Claude Code stops at its own time limit (a minute). A NAS that is asleep or
/// unreachable would otherwise hold that start for as long as git cares to wait,
/// which is for ever.
pub(crate) const REMOTE_LIMIT: Duration = Duration::from_secs(45);

/// The same for a run somebody asked for (`--force`, and the proof copy the
/// install makes): they are waiting for the first, big push and can wait a few
/// minutes for it.
pub(crate) const REMOTE_LIMIT_FORCED: Duration = Duration::from_secs(300);

/// Run `git -C <repo> <args>` and wait at most `limit` for it. A command that
/// takes longer is stopped and reported, never waited for. `stdin`, when given,
/// is fed to it.
pub(crate) fn run_git(repo: &Path, args: &[&str], stdin: Option<Vec<u8>>, limit: Duration) -> anyhow::Result<Output> {
    let mut git = command("git");
    git.arg("-C").arg(repo).args(args);
    match crate::process::output_within(&mut git, stdin, limit) {
        Ok(Finished::Done(output)) => Ok(output),
        Ok(Finished::TimedOut) => anyhow::bail!(
            "git {} took longer than {} seconds and was stopped (is the place the backup goes to switched on and reachable?)",
            args.iter().find(|a| !a.starts_with('-') && !a.contains('=')).copied().unwrap_or(""),
            limit.as_secs().max(1)
        ),
        Err(e) => anyhow::bail!("git could not be started ({e}); git is needed for the backup"),
    }
}

pub(crate) fn git(repo: &Path, args: &[&str]) -> anyhow::Result<()> {
    git_within(repo, args, LOCAL_LIMIT)
}

/// A git command that talks to the backup's remote (`pull`, `push`).
pub(crate) fn git_remote(repo: &Path, args: &[&str], force: bool) -> anyhow::Result<()> {
    git_within(repo, args, if force { REMOTE_LIMIT_FORCED } else { REMOTE_LIMIT })
}

fn git_within(repo: &Path, args: &[&str], limit: Duration) -> anyhow::Result<()> {
    let run = run_git(repo, args, None, limit)?;
    if !run.status.success() {
        anyhow::bail!("git {:?} failed: {}", args, failure_reason(&String::from_utf8_lossy(&run.stderr)));
    }
    Ok(())
}

/// The part of git's stderr that says why: the `error:`/`fatal:` lines (a
/// remote's refusal is buried under progress and hint lines), or everything
/// when no line says so.
fn failure_reason(stderr: &str) -> String {
    let said: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| l.contains("error:") || l.contains("fatal:") || l.contains("rejected"))
        .collect();
    if said.is_empty() {
        stderr.trim().to_string()
    } else {
        said.join(" | ")
    }
}

/// The git setting THOR's shared `pre-commit` hook (the media gate) reads to
/// know it is switched off.
pub(crate) const MEDIA_GATE_SWITCH: &str = "thor.mediagate.enabled";

/// Make sure THOR's own media gate can never stop a backup commit in `repo`.
///
/// WHY THIS EXISTS. The machine-wide `pre-commit` hook refuses any staged file
/// above 25 MiB by default, and an export segment is cut at up to
/// `SEGMENT_MAX_BYTES` (50 MB). Where the hook is wired, the first backup
/// commit that touched a full segment was refused and the backup stopped
/// for good: segments of 47.7, 47.7 and 40.5 MB were seen on the owner's PC.
/// The backup repository is THOR's own, and it holds nothing but the export, so
/// the gate has no job there.
///
/// HOW. `thor.mediagate.enabled=false` in the repository's LOCAL config only:
/// every other repository keeps the gate, and nothing here uses `--no-verify`
/// or touches `core.hooksPath`, so the dispatcher still hands control to the
/// repository's own hooks after the (now quiet) gate. Reads first and writes
/// only when the value is not already false, so calling it before every commit
/// is one cheap `git config` and a repeat run changes nothing. An install made
/// before this existed is fixed by its next backup.
pub fn exempt_from_media_gate(repo: &Path) -> anyhow::Result<()> {
    let current = git_text(repo, &["config", "--local", "--bool", "--get", MEDIA_GATE_SWITCH]);
    if current.as_deref() == Some("false") {
        return Ok(());
    }
    git(repo, &["config", "--local", MEDIA_GATE_SWITCH, "false"])
}

pub(crate) fn git_text(repo: &Path, args: &[&str]) -> Option<String> {
    let out = run_git(repo, args, None, LOCAL_LIMIT).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The names of the remotes the clone has.
pub(crate) fn remote_names(repo: &Path) -> Vec<String> {
    git_text(repo, &["remote"]).map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}
