//! `sync pull`: refresh a COPY of the memory (see `thor_core::copy_mode`) from
//! the backup's git clone, without touching the main machine or the NAS.
//!
//! The source is the backup the main machine already keeps: a git repository
//! holding the event log as `<subdir>/events-NNNN.jsonl`, one JSON object per
//! line in exactly the shipped form (`ShippedEvent`). The copy machine keeps a
//! clone of it, fetches, and applies only the events its own chain is missing
//! through `EventStore::ingest_batch` - the same checked path the replica
//! receiver uses, so every event must continue the copy's hash chain or the
//! whole batch is refused.
//!
//! SAFE BY CONSTRUCTION
//! - The copy is never edited in place: the pull works on a staged copy of the
//!   store file (`<db>.pulling`) and swaps it in with two renames only when
//!   the staged chain tip equals the source's last event, hash included.
//! - The swap is refused (the old copy stays) if anything holds the live copy
//!   open, if a stale `-wal` sits beside it, or if a rename fails.
//! - A store that exists and carries no copy marker is NEVER replaced: the
//!   pull cannot be pointed at a main store by mistake.
//! - Every failure is recorded in the marker (`last_error`) and leaves the old
//!   copy in use: fail open, one line.
//!
//! SELECTIVE COPY. When the marker holds a selection (`scopes`,
//! `include_global`), the copy is not the whole log but a filtered derivative
//! with its own hash chain (see `copy_filter`): the events of every other
//! project, the personal library and the session text in refusals never reach
//! the copy file. Such a copy is built again from the source whenever the
//! source moves (its chain differs from the source's, so it cannot be
//! continued), always on a staged file that replaces the old copy in one
//! swap. The source is read in place (a plain folder) or, when it is an
//! address or a bare repository, cloned into a scratch folder that is deleted
//! when the pull ends, so no copy of the whole memory stays on this machine.

use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thor_core::backup::segment_files;
use thor_core::copy_mode::{self, Marker, Selection};
use thor_core::event_store::{EventStore, IngestOutcome, ShippedEvent};
use thor_core::sidecar::named_after;



#[cfg(test)]
mod tests;

/// Events applied per atomic batch.
const CHUNK: usize = 2000;

/// A staged copy younger than this means another pull is still running.
const STAGE_FRESH_SECS: u64 = 600;

/// How long `git` may take before the pull gives up and keeps the old copy.
const GIT_TIMEOUT: Duration = Duration::from_secs(90);

/// What to pull from, and how.
#[derive(Debug, Clone, Default)]
pub struct PullOptions {
    /// The git clone of the backup. Default: the marker's `repo`.
    pub repo: Option<PathBuf>,
    /// The folder in the clone holding the segments. Default: marker, else `thor2`.
    pub subdir: Option<String>,
    /// The remote to fetch from. Default: the clone's own upstream.
    pub remote: Option<String>,
    /// Skip `git` entirely and read the clone as it is (tests, offline).
    pub no_fetch: bool,
    /// Rebuild the copy from the first event instead of continuing it.
    pub rebuild: bool,
    /// SELECTIVE COPY: the project scopes to hold. Replaces the remembered selection.
    pub scopes: Vec<String>,
    /// SELECTIVE COPY: also hold the items that belong to no project.
    pub include_global: bool,
    /// Hold the whole memory again (clears the remembered selection).
    pub whole: bool,
}

#[derive(Debug, PartialEq)]
pub enum PullOutcome {
    /// The copy already holds everything the source has.
    UpToDate { tip: i64 },
    /// A fresher copy was swapped in.
    Updated { from_tip: i64, to_tip: i64, applied: usize },
}

fn remove_store_files(db: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(named_after(db, suffix));
    }
}

/// The one next step when a copy and its backup no longer fit together: build
/// the copy again from the backup, with `--rebuild`.
fn rebuild_step(db: &Path) -> String {
    format!("Next step: run sync pull --rebuild --db \"{}\" to build the copy again from the backup; nothing on the main machine changes.", db.display())
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    crate::git_run::run(Some(repo), args, Some(GIT_TIMEOUT))
}

/// The seq on the last line of a segment, read from its tail.
fn last_seq_of(path: &Path) -> Result<i64> {
    Ok(last_event_of(path)?.seq)
}

/// The first tail window read for the last event of a segment: a few events long, so one read
/// usually holds the whole last line; the window doubles until it does.
const FIRST_TAIL_WINDOW_BYTES: u64 = 64 * 1024;

/// The last event of a segment, read from its tail.
fn last_event_of(path: &Path) -> Result<ShippedEvent> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut window = FIRST_TAIL_WINDOW_BYTES;
    loop {
        let start = len.saturating_sub(window);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let text = String::from_utf8_lossy(&tail);
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        // A window that starts mid-line has a broken first line: only trust the
        // last line when it is the whole file or a later line.
        if let Some(last) = lines.next_back() {
            if let Ok(e) = serde_json::from_str::<ShippedEvent>(last) {
                return Ok(e);
            }
        }
        if start == 0 {
            bail!("no readable event in {}", path.display());
        }
        window = window.saturating_mul(4);
    }
}

/// The copy's own tip, or (0, "") for a copy that does not exist yet.
fn copy_tip(db: &Path) -> Result<(i64, String)> {
    if !db.is_file() {
        return Ok((0, String::new()));
    }
    let store = EventStore::open_read_only(db).context("the current copy cannot be opened")?;
    Ok(store.contiguous_tip()?)
}

/// Pull once. Does not write the marker file; `pull` does that around it. On
/// success it records in `marker` what the copy was built from.
fn pull_inner(db: &Path, repo: &Path, subdir: &str, opts: &PullOptions, marker: &mut Marker, selection: &Selection) -> Result<PullOutcome> {
    if selection.is_active() {
        return pull_selective(db, repo, subdir, opts, marker, selection);
    }
    pull_whole(db, repo, subdir, opts, marker)
}

/// The whole-memory copy: continue the copy's chain with what the source added.
fn pull_whole(db: &Path, repo: &Path, subdir: &str, opts: &PullOptions, marker: &mut Marker) -> Result<PullOutcome> {
    // A copy that was selective has a chain of its own: it cannot be continued.
    let rebuild = opts.rebuild || !marker.built_selection.is_empty();
    let whole = Selection::default();
    let Some(source) = open_source(db, repo, subdir, opts, marker, &whole)? else {
        return Ok(PullOutcome::UpToDate { tip: if db.is_file() { copy_tip(db)?.0 } else { 0 } });
    };
    let dir = source.root.join(subdir);
    install_rulebook(db, &dir);
    let segments = segment_files(&dir).with_context(|| format!("no backup segments in {}", dir.display()))?;
    if segments.is_empty() {
        bail!("no events-NNNN.jsonl in {}", dir.display());
    }
    let (tip, tip_hash) = if rebuild { (0, String::new()) } else { copy_tip(db)? };
    let source_event = last_event_of(segments.last().expect("checked non-empty"))?;
    let source_last = source_event.seq;
    // A copy is a prefix of its source. One that is AHEAD of it, or that ends in
    // another event than the source holds at the same place, is not "up to
    // date": the source went back (the main memory was restored from an older
    // backup) and the copy holds what the main memory no longer has. A source
    // no longer than the copy is only up to date when its last event is the copy's.
    if !rebuild && source_last < tip {
        bail!(
            "this copy is ahead of its backup (the copy is at event {tip}, the backup at {source_last}): the main memory was probably restored from an older backup. {}",
            rebuild_step(db)
        );
    }
    if !rebuild && source_last == tip && tip > 0 && source_event.this_hash != tip_hash {
        bail!(
            "this copy and its backup are both at event {tip} but hold different history: the main memory was probably restored from an older backup and has grown again. {}",
            rebuild_step(db)
        );
    }
    if source_last <= tip && !rebuild {
        marker.source_seq = source_last;
        marker.source_hash = source_event.this_hash;
        marker.source_commit = source.commit.clone();
        return Ok(PullOutcome::UpToDate { tip });
    }

    // Stage: a private copy of the store file, or a fresh store.
    let (staged, _claim) = begin_stage(db)?;
    let result = stage_and_swap(db, &staged, &segments, tip, &tip_hash, rebuild);
    remove_store_files(&staged);
    if result.is_ok() {
        marker.built_selection.clear();
        marker.source_seq = source_last;
        marker.source_hash = source_event.this_hash;
        marker.source_commit = source.commit.clone();
    }
    result
}

/// What one pull holds while it works on the staged copy: a claim file made exclusively, so two
/// pulls that start at the same moment cannot both stage. It is removed when the pull ends.
struct StageClaim(PathBuf);

impl Drop for StageClaim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// How many seconds ago `path` was last written, `u64::MAX` when that cannot be told.
fn age_secs(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    Some(meta.modified().ok().and_then(|m| m.elapsed().ok()).map(|d| d.as_secs()).unwrap_or(u64::MAX))
}

/// Claim the staged copy of `db` and clear the way for a new one. Refused while another pull
/// holds the claim or left a staged copy younger than `STAGE_FRESH_SECS`; what a pull that died
/// left behind is removed.
fn begin_stage(db: &Path) -> Result<(PathBuf, StageClaim)> {
    let staged = named_after(db, ".pulling");
    let claim_path = named_after(db, ".pulling.claim");
    let claim = loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&claim_path) {
            Ok(_) => break StageClaim(claim_path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match age_secs(&claim_path) {
                Some(age) if age < STAGE_FRESH_SECS => bail!("another pull is still running (its claim is {age} seconds old)"),
                // A claim left by a pull that died; the next round claims it afresh.
                _ => {
                    let _ = std::fs::remove_file(&claim_path);
                }
            },
            Err(e) => return Err(e).context("the claim on the staged copy could not be made"),
        }
    };
    if let Some(age) = age_secs(&staged).filter(|age| *age < STAGE_FRESH_SECS) {
        bail!("another pull is still running (a staged copy is {age} seconds old)");
    }
    remove_store_files(&staged);
    Ok((staged, claim))
}

/// Refuse to swap in a staged copy that left a write-ahead log behind: it would belong to the wrong file.
fn ensure_wal_merged(staged: &Path) -> Result<()> {
    let wal = named_after(staged, "-wal");
    if std::fs::metadata(&wal).map(|m| m.len() > 0).unwrap_or(false) {
        bail!("the staged copy left an unmerged write-ahead log; keeping the old copy");
    }
    Ok(())
}

/// What a pull reads the source from.
struct Source {
    /// The folder that holds `<subdir>`.
    root: PathBuf,
    /// The backup's commit when it was fetched from an address.
    commit: String,
    /// A scratch clone to delete when the pull ends.
    scratch: Option<PathBuf>,
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(scratch) = &self.scratch {
            remove_tree(scratch);
        }
    }
}

/// Delete a folder tree, including the read-only files git leaves in it.
// The Windows read-only attribute is cleared here; clippy's concern is the world-writable mode bit on Unix.
#[allow(clippy::permissions_set_readonly_false)]
fn remove_tree(path: &Path) {
    fn writable(path: &Path) {
        let Ok(entries) = std::fs::read_dir(path) else { return };
        for entry in entries.flatten() {
            let child = entry.path();
            if let Ok(meta) = entry.metadata() {
                let mut permissions = meta.permissions();
                permissions.set_readonly(false);
                let _ = std::fs::set_permissions(&child, permissions);
            }
            if child.is_dir() {
                writable(&child);
            }
        }
    }
    if std::fs::remove_dir_all(path).is_ok() {
        return;
    }
    writable(path);
    let _ = std::fs::remove_dir_all(path);
}

/// The scratch folder a pull clones an address into, beside the copy.
fn scratch_path(db: &Path) -> PathBuf {
    named_after(db, ".source")
}

/// Find the source of a SELECTIVE pull. A git clone is pulled (as for a whole
/// copy); a plain folder is read as it is; anything else (an address, a bare
/// repository) is cloned shallow into a scratch folder, unless its commit is
/// the one the copy was built from already (`Ok(None)`).
fn open_source(db: &Path, repo: &Path, subdir: &str, opts: &PullOptions, marker: &Marker, selection: &Selection) -> Result<Option<Source>> {
    let is_clone = repo.join(".git").exists();
    if is_clone || repo.join(subdir).is_dir() {
        if is_clone && !opts.no_fetch {
            // A backup folder made with `--set-backup local` has no remote: it
            // is the source as it is, there is nothing to fetch from. A failure
            // of git itself is not "no remote": it is reported with git's reason.
            let stale = |why: anyhow::Error| {
                anyhow::anyhow!(
                    "the backup folder {} could not be brought up to date ({why:#}). Next step: check that the place it copies from is reachable (a drive or network folder that is switched on, and you may read it), then run the same command again; it is safe to repeat",
                    repo.display()
                )
            };
            let has_remote = !git(repo, &["remote"]).map_err(stale)?.trim().is_empty();
            match opts.remote.clone().or_else(|| marker.remote.clone()) {
                Some(remote) => {
                    let branch =
                        git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).map_err(stale)?;
                    git(repo, &["pull", "--ff-only", "--quiet", &remote, &branch])
                        .map_err(stale)?;
                }
                None if has_remote => {
                    git(repo, &["pull", "--ff-only", "--quiet"]).map_err(stale)?;
                }
                None => {}
            }
        }
        return Ok(Some(Source { root: repo.to_path_buf(), commit: String::new(), scratch: None }));
    }
    if opts.no_fetch {
        bail!("{} is not a folder with backup segments, and git is not allowed to fetch it", repo.display());
    }
    let address = repo.display().to_string();
    let home = std::path::absolute(db).unwrap_or_else(|_| db.to_path_buf());
    let home = home
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let remote_head = git(&home, &["ls-remote", &address, "HEAD"]).map_err(|why| {
        let why = format!("{why:#}");
        let why = why.trim_start_matches("git ls-remote failed: ");
        anyhow::anyhow!(
            "the backup at {address} could not be reached ({why}). Next step: check the address or folder, that it is switched on and that you may read it (a sign-in may be needed), then run the same command again; it is safe to repeat"
        )
    })?;
    let commit = remote_head.split_whitespace().next().unwrap_or_default().to_string();
    if !commit.is_empty()
        && !opts.rebuild
        && db.is_file()
        && marker.source_commit == commit
        && marker.built_selection == selection.canonical()
    {
        return Ok(None);
    }
    let scratch = scratch_path(&home.join(db.file_name().unwrap_or_default()));
    remove_tree(&scratch);
    // From here on the guard deletes the scratch folder, however the pull ends.
    let source = Source {
        root: scratch.clone(),
        commit,
        scratch: Some(scratch.clone()),
    };
    git(&home, &["clone", "--quiet", "--depth", "1", &address, &scratch.display().to_string()]).map_err(|why| {
        anyhow::anyhow!(
            "the backup at {address} could not be copied ({why:#}). Next step: check that there is room on this computer and that you may read the backup, then run the same command again; it is safe to repeat"
        )
    })?;
    Ok(Some(source))
}

/// Feed every source event, in order, to `visit`, checking as it goes that the
/// source is the one unbroken hash chain it claims to be.
fn for_each_event(segments: &[PathBuf], mut visit: impl FnMut(&ShippedEvent) -> Result<()>) -> Result<()> {
    let mut expected = 1i64;
    let mut prev_hash = String::new();
    for file in segments {
        let reader = BufReader::new(std::fs::File::open(file).with_context(|| format!("cannot read {}", file.display()))?);
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let event: ShippedEvent = serde_json::from_str(&line).with_context(|| format!("unreadable line in {}", file.display()))?;
            if event.seq != expected {
                bail!("the source does not run in order: expected seq {expected}, found {}", event.seq);
            }
            let kind = thor_core::event_store::EventKind::from_name(&event.kind)
                .with_context(|| format!("unknown event kind '{}' at seq {} (this program is older than the source)", event.kind, event.seq))?;
            let canonical = thor_core::event_store::canonical_repr_parts(
                kind,
                &event.entity_id,
                event.parent_rev.as_deref().filter(|p| !p.is_empty()),
                &thor_core::event_store::canonicalize_body(&event.body),
            );
            let hash = thor_core::event_store::hash_event(&prev_hash, &canonical);
            if hash != event.this_hash {
                bail!("the source does not verify at seq {}: its recorded hash does not match its content", event.seq);
            }
            prev_hash = hash;
            expected += 1;
            visit(&event)?;
        }
    }
    Ok(())
}

/// The selective copy: rebuilt from the source whenever the source (or the
/// selection) changed, on a staged file, swapped in at the end.
fn pull_selective(db: &Path, repo: &Path, subdir: &str, opts: &PullOptions, marker: &mut Marker, selection: &Selection) -> Result<PullOutcome> {
    let Some(source) = open_source(db, repo, subdir, opts, marker, selection)? else {
        // The backup's commit is the one the copy was built from.
        return Ok(PullOutcome::UpToDate { tip: if db.is_file() { copy_tip(db)?.0 } else { 0 } });
    };
    let dir = source.root.join(subdir);
    // NO reply rulebook here: the owner's own reply rules name him and his
    // projects, which is exactly what a copy that holds only part of the memory
    // is chosen to leave out. Only a copy of the whole memory gets them
    // (`pull_whole`); this one keeps the small default file the setup wrote.
    let segments = segment_files(&dir).with_context(|| format!("no backup segments in {}", dir.display()))?;
    if segments.is_empty() {
        bail!("no events-NNNN.jsonl in {}", dir.display());
    }
    let source_event = last_event_of(segments.last().expect("checked non-empty"))?;
    let wanted = selection.canonical();
    let old_tip = if db.is_file() { copy_tip(db)?.0 } else { 0 };
    let unchanged = db.is_file()
        && !opts.rebuild
        && marker.built_selection == wanted
        && marker.source_seq == source_event.seq
        && marker.source_hash == source_event.this_hash;
    if unchanged {
        marker.source_commit = source.commit.clone();
        return Ok(PullOutcome::UpToDate { tip: old_tip });
    }

    let (staged, _claim) = begin_stage(db)?;
    let built = build_selective(&staged, &segments, selection);
    let result = built.and_then(|(applied, new_tip, new_hash)| {
        let current = if db.is_file() { Some(copy_tip(db)?) } else { None };
        if current.as_ref() == Some(&(new_tip, new_hash)) {
            // Nothing the selection holds has changed: the copy stays as it is.
            return Ok(PullOutcome::UpToDate { tip: old_tip });
        }
        ensure_wal_merged(&staged)?;
        swap_in(db, &staged)?;
        Ok(PullOutcome::Updated { from_tip: old_tip, to_tip: new_tip, applied })
    });
    remove_store_files(&staged);
    if result.is_ok() {
        marker.built_selection = wanted;
        marker.source_seq = source_event.seq;
        marker.source_hash = source_event.this_hash;
        marker.source_commit = source.commit.clone();
    }
    result
}

/// Build the selective copy at `staged`: returns the number of events it holds
/// and its chain tip.
fn build_selective(staged: &Path, segments: &[PathBuf], selection: &Selection) -> Result<(usize, i64, String)> {
    let mut classes = crate::copy_filter::Classes::default();
    for_each_event(segments, |event| {
        classes.observe(event);
        Ok(())
    })?;
    let mut rewriter = crate::copy_filter::Rewriter::new(classes.keep(selection));
    let mut store = EventStore::new(staged).context("the staged copy cannot be created")?;
    let mut batch: Vec<ShippedEvent> = Vec::with_capacity(CHUNK);
    let mut applied = 0usize;
    let mut flush = |store: &mut EventStore, batch: &mut Vec<ShippedEvent>| -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        match store.ingest_batch(batch)? {
            IngestOutcome::Applied { applied: n, .. } => applied += n,
            IngestOutcome::Rejected { reason, at_seq, .. } => bail!("the filtered copy does not verify (seq {at_seq}): {reason}"),
        }
        batch.clear();
        Ok(())
    };
    for_each_event(segments, |event| {
        if let Some(kept) = rewriter.rewrite(event)? {
            batch.push(kept);
            if batch.len() >= CHUNK {
                flush(&mut store, &mut batch)?;
            }
        }
        Ok(())
    })?;
    flush(&mut store, &mut batch)?;
    let (tip, hash) = store.contiguous_tip()?;
    if tip != applied as i64 {
        bail!("the filtered copy ends at seq {tip} but holds {applied} events");
    }
    Ok((applied, tip, hash))
}

fn stage_and_swap(db: &Path, staged: &Path, segments: &[PathBuf], tip: i64, tip_hash: &str, rebuild: bool) -> Result<PullOutcome> {
    if db.is_file() && !rebuild {
        std::fs::copy(db, staged).context("the current copy cannot be copied to stage the pull")?;
    }
    let mut applied = 0usize;
    let (last_seq, _) = {
        let mut store = EventStore::new(staged).context("the staged copy cannot be created")?;
        let mut batch: Vec<ShippedEvent> = Vec::with_capacity(CHUNK);
        let mut last: (i64, String) = (tip, tip_hash.to_string());
        let flush = |store: &mut EventStore, batch: &mut Vec<ShippedEvent>, applied: &mut usize| -> Result<()> {
            if batch.is_empty() {
                return Ok(());
            }
            match store.ingest_batch(batch)? {
                IngestOutcome::Applied { applied: n, .. } => *applied += n,
                IngestOutcome::Rejected { reason, at_seq, .. } => {
                    // The next step comes before the detail: the marker keeps only the first 300 characters.
                    bail!("the source does not continue this copy (it breaks at seq {at_seq}). {} Detail: {reason}", rebuild_step(db))
                }
            }
            batch.clear();
            Ok(())
        };
        for file in segments {
            // A whole segment that ends before the copy's tip has nothing new.
            if tip > 0 && last_seq_of(file)? < tip {
                continue;
            }
            let reader = BufReader::new(std::fs::File::open(file).with_context(|| format!("cannot read {}", file.display()))?);
            for line in reader.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let event: ShippedEvent = serde_json::from_str(&line).with_context(|| format!("unreadable line in {}", file.display()))?;
                // The event AT the tip is sent too: the receiver checks its hash,
                // so a copy that has forked from the source is refused.
                if event.seq < tip {
                    continue;
                }
                last = (event.seq, event.this_hash.clone());
                batch.push(event);
                if batch.len() >= CHUNK {
                    flush(&mut store, &mut batch, &mut applied)?;
                }
            }
        }
        flush(&mut store, &mut batch, &mut applied)?;
        let (staged_seq, staged_hash) = store.contiguous_tip()?;
        if (staged_seq, staged_hash.as_str()) != (last.0, last.1.as_str()) {
            bail!("the staged copy ends at seq {staged_seq}, not at the source's last event {}", last.0);
        }
        last
    };
    if applied == 0 {
        return Ok(PullOutcome::UpToDate { tip });
    }
    // The staged store is closed above, which folds its log into the file; a
    // companion left behind would belong to the wrong file after the swap.
    ensure_wal_merged(staged)?;
    swap_in(db, staged)?;
    Ok(PullOutcome::Updated { from_tip: tip, to_tip: last_seq, applied })
}

/// Replace the live copy with the staged one, or change nothing.
fn swap_in(db: &Path, staged: &Path) -> Result<()> {
    if !db.exists() {
        std::fs::rename(staged, db).context("the new copy could not be put in place")?;
        let _ = std::fs::remove_file(named_after(staged, "-wal"));
        let _ = std::fs::remove_file(named_after(staged, "-shm"));
        return Ok(());
    }
    // A write-ahead log beside the live copy may hold data its file does not.
    if std::fs::metadata(named_after(db, "-wal")).map(|m| m.len() > 0).unwrap_or(false) {
        bail!("the current copy has a write-ahead log beside it; leaving it alone");
    }
    let old = named_after(db, ".old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(db, &old).context("the current copy is in use; keeping it")?;
    if let Err(e) = std::fs::rename(staged, db) {
        let _ = std::fs::rename(&old, db);
        bail!("the new copy could not be put in place ({e}); the old copy is back");
    }
    let _ = std::fs::remove_file(named_after(db, "-wal"));
    let _ = std::fs::remove_file(named_after(db, "-shm"));
    let _ = std::fs::remove_file(&old);
    Ok(())
}

/// The file name of the owner's reply rulebook, in the backup and beside a store.
pub const RULEBOOK_FILE: &str = "guard-response-rulebook.json";

/// Backup side: copy the owner's reply rulebook (beside the store `db`) into
/// the backup folder `out_dir`. `Ok(false)` when there is no rulebook.
pub fn carry_rulebook(db: &Path, out_dir: &Path) -> std::io::Result<bool> {
    let source = serve::respond::default_rulebook_path(db);
    if !source.is_file() {
        return Ok(false);
    }
    std::fs::create_dir_all(out_dir)?;
    // In one piece: a copy cut off halfway would travel to every machine that pulls it.
    serve::store_dir::write_always(&out_dir.join(RULEBOOK_FILE), std::fs::read(&source)?)?;
    Ok(true)
}

/// Bring the reply rulebook back from a backup folder after a restore: copied beside the store
/// when the backup carries one and none is there yet. `Ok(true)` when it was copied.
pub fn restore_rulebook(db: &Path, backup_dir: &Path) -> std::io::Result<bool> {
    let source = backup_dir.join(RULEBOOK_FILE);
    let dest = serve::respond::default_rulebook_path(db);
    if !source.is_file() || dest.exists() {
        return Ok(false);
    }
    serve::store_dir::write_always(&dest, std::fs::read(&source)?)?;
    Ok(true)
}

/// Put the owner's reply rulebook, if the backup carries one, beside the
/// copy's store. A different file already there is kept as `<name>.bak`
/// first; an identical one is left alone. A failure is never fatal to the pull.
fn install_rulebook(db: &Path, backup_dir: &Path) {
    let source = backup_dir.join(RULEBOOK_FILE);
    let Ok(wanted) = std::fs::read(&source) else { return };
    let dest = serve::respond::default_rulebook_path(db);
    if let Ok(existing) = std::fs::read(&dest) {
        if existing == wanted {
            return;
        }
        let _ = serve::store_dir::write_always(&named_after(&dest, ".bak"), existing);
    }
    let _ = serve::store_dir::write_always(&dest, wanted);
}

/// When git refused a folder as "dubious ownership", the exact line that
/// lets this user open it, built from the path git names in its message.
pub fn safe_directory_fix(error_text: &str) -> Option<String> {
    let after = error_text.split("dubious ownership in repository at").nth(1)?;
    let path = after.split('\'').nth(1).filter(|p| !p.is_empty())?;
    Some(format!("git config --global --add safe.directory \"{path}\""))
}

/// A scope must name a project. The words that mean "no project" are the
/// general rules' switch, not a scope.
fn check_scopes(selection: &Selection) -> Result<()> {
    for scope in &selection.scopes {
        if model::normalize::normalize_project(Some(scope)).is_none() {
            bail!("'{scope}' is not a project name; to hold the items that belong to no project, add --include-global");
        }
    }
    Ok(())
}

/// Refresh the copy at `db`. Records the attempt, the new tip and any failure
/// in the copy's marker. On failure the old copy stays in use.
pub fn pull(db: &Path, opts: &PullOptions) -> Result<PullOutcome> {
    let mut marker = copy_mode::read_marker(db);
    let marked = copy_mode::marker_path(db).is_file();
    if db.is_file() && !marked {
        bail!(
            "{} is a store that is not marked as a copy (no {} beside it); a pull replaces the store, so it will not touch it",
            db.display(),
            copy_mode::MARKER
        );
    }
    let repo = opts
        .repo
        .clone()
        .or_else(|| marker.repo.clone().map(PathBuf::from))
        .context("no backup clone named: give --repo once, or put \"repo\" in the copy's marker")?;
    let subdir = opts.subdir.clone().or_else(|| marker.subdir.clone()).unwrap_or_else(|| crate::backup_state::BACKUP_SUBDIR.to_string());
    // Marked BEFORE the store exists, so no hook ever sees an unmarked copy.
    marker.repo = Some(repo.display().to_string());
    marker.subdir = Some(subdir.clone());
    if opts.remote.is_some() {
        marker.remote = opts.remote.clone();
    }
    // The selection: named now (it replaces the remembered one), else the
    // remembered one, else nothing selected - the whole memory.
    let selection = if opts.whole {
        Selection::default()
    } else if !opts.scopes.is_empty() || opts.include_global {
        Selection { scopes: opts.scopes.clone(), include_global: opts.include_global }
    } else {
        marker.selection()
    };
    check_scopes(&selection)?;
    marker.set_selection(&selection);
    marker.last_attempt_unix = thor_core::time::now_unix();
    copy_mode::write_marker(db, &marker).context("the copy marker could not be written")?;

    let selection = marker.selection();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pull_inner(db, &repo, &subdir, opts, &mut marker, &selection)))
        .unwrap_or_else(|payload| {
            let said = payload.downcast_ref::<&str>().map(|m| m.to_string()).or_else(|| payload.downcast_ref::<String>().cloned());
            Err(anyhow::anyhow!("the pull panicked{}", said.map(|m| format!(" ({m})")).unwrap_or_default()))
        });
    match &outcome {
        Ok(result) => {
            marker.last_error.clear();
            marker.checked_at_unix = thor_core::time::now_unix();
            match result {
                PullOutcome::Updated { to_tip, .. } => {
                    marker.pulled_at_unix = thor_core::time::now_unix();
                    marker.tip_seq = *to_tip;
                }
                PullOutcome::UpToDate { tip } => marker.tip_seq = *tip,
            }
        }
        Err(e) => marker.last_error = crate::text::one_line_reason(&format!("{e:#}")),
    }
    match (copy_mode::write_marker(db, &marker), outcome) {
        (Ok(()), outcome) => outcome,
        (Err(e), Ok(_)) => Err(anyhow::anyhow!("the pull finished, but the copy marker could not be written ({e}); a pull repeated now is safe")),
        (Err(e), Err(pull_error)) => Err(pull_error.context(format!("the copy marker could not be written either ({e})"))),
    }
}
