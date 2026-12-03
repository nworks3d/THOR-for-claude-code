use super::*;

/// Automated backup: export the log to <repo>/<subdir>/events-0001.jsonl..., then commit
/// and push (git handles the credentials). Debounced to once per DEBOUNCE_HOURS
/// unless `force`. Only ever touches `subdir` - it pulls --rebase first so it
/// never collides with anything else living in the same repo. Returns what the
/// run did; its `Display` is the human-readable status line.
///
/// `subdir` names the directory the export lives in, so two stores with
/// different hash chains never share a file in one backup repository: a second
/// chain written over the first would replace a log it does not continue.
pub fn backup_to_repo(
    store: &EventStore,
    repo: &Path,
    subdir: &str,
    force: bool,
) -> anyhow::Result<BackupOutcome> {
    backup_to_repo_sized(store, repo, subdir, force, Sizes::DEFAULT)
}

/// `backup_to_repo` pushing to the remote `requested` names (see
/// `resolve_target` for what happens when it is None).
pub fn backup_to_remote(
    store: &EventStore,
    repo: &Path,
    subdir: &str,
    force: bool,
    requested: Option<&str>,
) -> anyhow::Result<BackupOutcome> {
    backup_inner(store, repo, subdir, force, Sizes::DEFAULT, requested)
}

/// `backup_to_repo` with the segment and push sizes given - tests pass
/// kilobytes, the real run passes `Sizes::DEFAULT`.
pub fn backup_to_repo_sized(
    store: &EventStore,
    repo: &Path,
    subdir: &str,
    force: bool,
    sizes: Sizes,
) -> anyhow::Result<BackupOutcome> {
    backup_inner(store, repo, subdir, force, sizes, None)
}

pub(crate) fn backup_inner(
    store: &EventStore,
    repo: &Path,
    subdir: &str,
    force: bool,
    sizes: Sizes,
    requested: Option<&str>,
) -> anyhow::Result<BackupOutcome> {
    anyhow::ensure!(
        !subdir.is_empty()
            && !subdir.contains('/')
            && !subdir.contains('\\')
            && subdir != "..",
        "backup subdirectory must be a single plain directory name, got {subdir:?}"
    );

    // ONE BACKUP AT A TIME in one backup repository. The hourly task and the
    // backup that starts with a session can run at the same moment, and two runs
    // in one git folder stop each other at git's own index lock, which would read
    // as a failed backup. The second one says so and does nothing; the
    // outcome is `Busy`, so the program that prints it records no new copy and
    // no failure.
    let _lock = match take_run_lock(repo) {
        RunLock::Taken(lock) => Some(lock),
        RunLock::Busy { minutes } => {
            return Ok(BackupOutcome::new(
                BackupResult::Busy,
                format!("backup is already running in another process (started {minutes} min ago) - skipping this run"),
            ))
        }
        RunLock::Unavailable => None,
    };

    // A previous run may have committed and then failed to PUSH (network
    // down, the NAS asleep, whatever) - that commit is still sitting on the
    // local branch, invisible to anyone who only ever reads the remote.
    // Push it now, before anything else and regardless of the debounce
    // below: the data is only actually backed up once it leaves this
    // machine, and the debounce exists to limit how often we commit, never
    // to sit on a commit that already happened.
    // Resolved once (see `resolve_target`): a remote named `nas` wins by
    // itself, else the branch's own upstream, else `origin`/`main`.
    let target = resolve_target(repo, requested)?;
    let Target { remote, branch, tracking } = target;
    let mut pushed_note: Option<String> = None;
    if let Some(tracking) = tracking.as_deref() {
        if let Some(ahead) = commits_ahead_of(repo, tracking) {
            if ahead > 0 {
                // A local commit holding a file GitHub will never take (a
                // single-file events.jsonl) would fail every push for ever.
                let dropped = drop_unpushable_backup_commits(repo, subdir, sizes.push_limit_bytes, tracking)?;
                if dropped > 0 {
                    pushed_note = Some(format!(
                        "dropped {dropped} local backup commit(s) holding a file too big to push (the export is regenerated below)"
                    ));
                } else {
                    git_remote(repo, &["push", &remote, &branch], force)?;
                    pushed_note = Some(format!("pushed {ahead} backup commit(s) that had not reached the remote"));
                }
            }
        }
    }
    let prefix = |msg: String| match &pushed_note {
        Some(note) => format!("{note}; {msg}"),
        None => msg,
    };

    if !force {
        // The age is taken from what the REMOTE has, not the local branch - a local
        // commit that never reached the upstream must not make the NEXT run
        // think a backup just landed (see this file's own doc comment). With
        // no upstream configured at all, the local branch is all there is to
        // measure from.
        let age = match tracking.as_deref() {
            Some(tracking) => last_commit_age_hours_at(repo, subdir, tracking),
            None => last_commit_age_hours(repo, subdir),
        };
        if let Some(age) = age {
            if age < DEBOUNCE_HOURS {
                return Ok(BackupOutcome::new(BackupResult::Fresh, prefix(format!("backup is {age}h old (< {DEBOUNCE_HOURS}h) - skipping"))));
            }
        }
    }
    let out_dir = repo.join(subdir);
    std::fs::create_dir_all(&out_dir)?;
    let n = export_segments(store, &out_dir, sizes.segment_bytes)?;
    // sync with the shared repo (other backups push here too), then stage ours only
    let pathspec = format!("{subdir}/");
    // A repository with no remote at all is a deliberate local copy: there is
    // nothing to sync with and nothing to push to.
    let local_only = remote_names(repo).is_empty();
    if !local_only {
        git_remote(repo, &["pull", "--rebase", "--autostash", &remote, &branch], force)?;
    }
    git(repo, &["add", &pathspec])?;
    // nothing changed? do not make an empty commit
    let clean = run_git(repo, &["diff", "--cached", "--quiet", "--", &pathspec], None, LOCAL_LIMIT)?.status.success();
    if clean {
        return Ok(BackupOutcome::new(BackupResult::Unchanged, prefix(format!("no change since last backup ({n} events) - nothing to commit"))));
    }
    // Every time, not once at setup: a repository connected before this check
    // existed has to be fixed by its next backup, not by a reinstall.
    exempt_from_media_gate(repo)?;
    git(repo, &["commit", "-m", &format!("{subdir} backup ({n} events)")])?;
    if local_only {
        return Ok(BackupOutcome::new(
            BackupResult::Local,
            prefix(format!("committed {subdir} local backup ({n} events); no remote, so nothing left this machine")),
        ));
    }
    git_remote(repo, &["push", &remote, &branch], force)?;
    Ok(BackupOutcome::new(BackupResult::Pushed, prefix(format!("pushed {subdir} backup ({n} events)"))))
}

/// Replace local, never-pushed backup commits that hold an object bigger than
/// `limit` (the remote will refuse it for ever). Only when EVERY unpushed
/// commit is one of this tool's own backup commits touching nothing but
/// `subdir`; anything else is somebody's work and is reported, never
/// rewritten. Nothing on the remote changes (no force push). Returns how many
/// commits were dropped; the export is regenerated by the caller.
fn drop_unpushable_backup_commits(repo: &Path, subdir: &str, limit: u64, tracking: &str) -> anyhow::Result<usize> {
    let git_out = |args: &[&str]| -> anyhow::Result<String> {
        let out = run_git(repo, args, None, LOCAL_LIMIT)?;
        if !out.status.success() {
            anyhow::bail!("git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    // Any object in the unpushed range over the limit?
    let objects = git_out(&["rev-list", "--objects", &format!("{tracking}..HEAD")])?;
    let mut batch_in = String::new();
    for line in objects.lines() {
        if let Some(id) = line.split_whitespace().next() {
            batch_in.push_str(id);
            batch_in.push('\n');
        }
    }
    let out = run_git(repo, &["cat-file", "--batch-check=%(objectsize)"], Some(batch_in.into_bytes()), LOCAL_LIMIT)?;
    let too_big = String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| l.trim().parse::<u64>().map(|n| n > limit).unwrap_or(false));
    if !too_big {
        return Ok(0);
    }
    // Only our own export commits may be dropped.
    let subjects = git_out(&["log", "--format=%s", &format!("{tracking}..HEAD")])?;
    let names = git_out(&["diff", "--name-only", tracking, "HEAD"])?;
    let prefix = format!("{subdir} backup (");
    let own_subjects = subjects.lines().all(|s| s.starts_with(&prefix));
    let own_paths = names.lines().all(|n| n.starts_with(&format!("{subdir}/")));
    anyhow::ensure!(
        own_subjects && own_paths,
        "an unpushed commit in {} holds a file over {} bytes that the remote will refuse, and it is not one of the backup's own commits, so it was left alone - push or fix it by hand",
        repo.display(),
        limit
    );
    let count = subjects.lines().count();
    git_out(&["reset", "--soft", tracking])?;
    git_out(&["reset", "--quiet"])?;
    Ok(count)
}
