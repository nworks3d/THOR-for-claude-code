use super::*;

/// Age in hours of the last commit reachable from local `HEAD` that touched
/// `subdir`, or None if there is none. Used only when there is no upstream
/// to measure from instead - see `last_commit_age_hours_at`.
pub(crate) fn last_commit_age_hours(repo: &Path, subdir: &str) -> Option<u64> {
    last_commit_age_hours_at(repo, subdir, "HEAD")
}

/// `last_commit_age_hours`, measured from an arbitrary `rev` instead of
/// always `HEAD` - the seam `backup_to_repo` uses to measure the debounce
/// from the upstream (what the REMOTE actually has) rather than the local
/// branch. A commit that was made locally but never pushed must not make
/// the NEXT run think a backup just landed - see this file's own doc
/// comment on the defect this closes.
pub(crate) fn last_commit_age_hours_at(repo: &Path, subdir: &str, rev: &str) -> Option<u64> {
    let pathspec = format!("{subdir}/");
    let out = run_git(repo, &["log", "-1", "--format=%ct", rev, "--", &pathspec], None, LOCAL_LIMIT).ok()?;
    let ts: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(now.saturating_sub(ts) / 3600)
}

/// Where a backup goes: one remote, one branch, and the local copy of what
/// that remote has (`tracking`, for example `refs/remotes/nas/main`), when git has one.
///
/// WHY THE REMOTE IS CHOSEN HERE AND NOT BY GIT'S "UPSTREAM". The private
/// backup moved from GitHub to the NAS. A clone that still has
/// both remotes would keep pushing to whichever one its branch tracks, which
/// is the old one. So a remote named `nas` wins by itself, with no change to
/// the hook or the scheduled task that start the backup; `--remote` names
/// another one on purpose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub remote: String,
    pub branch: String,
    pub tracking: Option<String>,
}

/// Whether the repository has any remote at all. None is a deliberate local
/// copy (`install --set-backup local`).
pub fn has_remotes(repo: &Path) -> bool {
    !remote_names(repo).is_empty()
}

/// Where `remote` points (its fetch address), for messages and for the doctor.
pub fn remote_url(repo: &Path, remote: &str) -> Option<String> {
    git_text(repo, &["remote", "get-url", remote]).filter(|u| !u.is_empty())
}

/// The checked-out branch's configured upstream, split into (remote,
/// branch) - e.g. `("origin", "main")` for a branch tracking `origin/main`,
/// but just as well `("upstream", "release/2.0")` for one tracking
/// `upstream/release/2.0` (a branch name may itself contain `/`, so only
/// the FIRST `/` splits remote from branch - a remote name never does).
/// `None` with no upstream configured.
fn upstream_remote_and_branch(repo: &Path) -> Option<(String, String)> {
    let full = git_text(repo, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])?;
    let (remote, branch) = full.split_once('/')?;
    Some((remote.to_string(), branch.to_string()))
}

/// Choose the remote and branch a backup uses.
///
/// Remote: the one asked for (`requested`, which must exist), else a remote
/// named `nas`, else the remote the checked-out branch tracks, else `origin`.
/// Branch: the tracked branch when the tracked remote is the one chosen, else
/// the checked-out branch, else `main`.
pub fn resolve_target(repo: &Path, requested: Option<&str>) -> anyhow::Result<Target> {
    let remotes = remote_names(repo);
    let upstream = upstream_remote_and_branch(repo);
    let remote = match requested {
        Some(name) => {
            anyhow::ensure!(
                remotes.iter().any(|r| r == name),
                "{} has no remote named '{name}' - add it first (git remote add {name} <address>) or leave --remote off",
                repo.display()
            );
            name.to_string()
        }
        None if remotes.iter().any(|r| r == "nas") => "nas".to_string(),
        None => upstream.as_ref().map(|(r, _)| r.clone()).unwrap_or_else(|| "origin".to_string()),
    };
    let branch = match &upstream {
        Some((r, b)) if *r == remote => b.clone(),
        _ => git_text(repo, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_else(|| "main".to_string()),
    };
    let tracking_ref = format!("refs/remotes/{remote}/{branch}");
    let has_tracking = run_git(repo, &["rev-parse", "--verify", "-q", &tracking_ref], None, LOCAL_LIMIT)
        .map(|o| o.status.success())
        .unwrap_or(false);
    Ok(Target { remote, branch, tracking: has_tracking.then_some(tracking_ref) })
}

/// How many commits local `HEAD` carries that `tracking` does not - the exact
/// count of backup commits a previous run made but could not push. `None`
/// when it cannot be determined (git failed to run at all), which callers
/// treat the same as "nothing to catch up" rather than guessing.
pub(crate) fn commits_ahead_of(repo: &Path, tracking: &str) -> Option<u64> {
    git_text(repo, &["rev-list", "--count", &format!("{tracking}..HEAD")])?.parse().ok()
}

/// `commits_ahead_of` against git's own upstream (`@{u}`); the tests use it.
#[cfg(test)]
pub(crate) fn commits_ahead_of_upstream(repo: &Path) -> Option<u64> {
    commits_ahead_of(repo, "@{u}")
}
