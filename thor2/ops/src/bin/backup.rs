//! Off-site backup of the event log into a git clone.
//!
//! The backup IS the log, exported as canonical append-only JSONL (see
//! `thor_core::backup`), cut into numbered segments (`events-0001.jsonl`, ...)
//! so no single file reaches the size GitHub refuses. This binary is only the
//! CLI around it: it opens the store, names the subdirectory to write into,
//! and prints what happened. A failed attempt is remembered
//! (`ops::backup_state`) so the next session starts do not retry for an hour
//! and `doctor` can say the off-site copy is stale.
//!
//! The subdirectory defaults to `thor2` (`ops::backup_state::BACKUP_SUBDIR`), so the segments
//! of this store's hash chain never share a file with another chain in the same repository.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use thor_core::backup;
use thor_core::event_store::EventStore;

#[derive(Parser)]
#[command(
    name = "backup",
    version = env!("CARGO_PKG_VERSION"),
    about = "Export the event log into a git clone, then commit and push it"
)]
struct Cli {
    /// Path to the store to back up, or - with --restore-from - the FRESH store
    /// to rebuild into.
    #[arg(long, value_parser = thor_core::app_data::parse_db_path)]
    db: PathBuf,
    /// Path to an existing git clone (it needs a remote to push to).
    /// Required for a backup; ignored when restoring.
    #[arg(long)]
    repo: Option<PathBuf>,
    /// The name of the remote to push to. Without it, a remote called `nas` is
    /// used when the clone has one (the private backup lives on the NAS), else
    /// the remote the branch already follows, else `origin`.
    #[arg(long)]
    remote: Option<String>,
    /// Rebuild a store from an exported log instead of backing one up: point it
    /// at the `thor2` folder of this repo (it reads every events-NNNN.jsonl in
    /// order). An old single `events.jsonl` still works.
    ///
    /// Restores only into a store that does not exist yet or is empty, and
    /// verifies every replayed hash against the recorded one, so a log that was
    /// tampered with fails loudly instead of quietly becoming your memory.
    #[arg(long = "restore-from")]
    restore_from: Option<PathBuf>,
    /// Directory inside the repo to write into. One plain name, no slashes.
    #[arg(long, default_value = ops::backup_state::BACKUP_SUBDIR)]
    subdir: String,
    /// Back up even if the last one was recent. Without this, a run inside the
    /// debounce window prints why it did nothing and exits 0 - that is a hook
    /// behaving, not a failure.
    #[arg(long)]
    force: bool,
    /// After the usual line, print one more line, `outcome: <word>`, that a program starting this
    /// one can read (`thor_core::backup::BackupResult::from_word`).
    #[arg(long)]
    outcome: bool,
    /// For the SessionStart hook: print nothing when all is well, so a person does not see the
    /// backup's status lines at every start of a conversation. A failure is still printed to
    /// the error output and recorded where the session start reads it (`backup-state.json`).
    #[arg(long)]
    quiet: bool,
}

/// Print one status line, unless this is the quiet hook form.
fn say(cli: &Cli, line: impl std::fmt::Display) {
    if !cli.quiet {
        println!("{line}");
    }
}

/// Bring the personal library back from `folder/library.jsonl`, when the backup holds one and
/// no library file is beside the store yet. A failure is said and never fails the restore of
/// the log, which is already done.
fn restore_library(db: &std::path::Path, folder: &std::path::Path) {
    let source = folder.join("library.jsonl");
    if !source.is_file() {
        return;
    }
    let path = library::default_path(db);
    if path.exists() {
        println!("library: {} is already there and was left as it is", path.display());
        return;
    }
    let restored = std::fs::read_to_string(&source)
        .map_err(|e| e.to_string())
        .and_then(|text| library::Library::open(&path).and_then(|lib| lib.import_jsonl(&text)));
    match restored {
        Ok(n) => println!("library: restored {n} line(s)"),
        Err(e) => eprintln!("library: NOT restored ({e}) - its lines are still in {}", source.display()),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    // Restore mode, checked first: it is the one path that must work when the
    // live store is gone, so it never opens an existing store.
    if let Some(from) = &cli.restore_from {
        let mut store = match EventStore::new(&cli.db) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot create the store at {}: {e}", cli.db.display());
                return ExitCode::FAILURE;
            }
        };
        return match backup::restore_path(&mut store, from) {
            Ok(n) => {
                println!("restored {n} events into {}", cli.db.display());
                // The backup carries the personal library and the reply rulebook beside the
                // log, and a dead disk takes those too: they come back with it, not
                // the log alone. Neither ever replaces a file that is already there.
                let folder = if from.is_dir() { from.clone() } else { from.parent().map(PathBuf::from).unwrap_or_default() };
                restore_library(&cli.db, &folder);
                match ops::pull::restore_rulebook(&cli.db, &folder) {
                    Ok(true) => println!("reply rulebook: restored"),
                    Ok(false) => {}
                    Err(e) => eprintln!("reply rulebook: NOT restored ({e})"),
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("restore failed: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let store = match EventStore::open_existing(&cli.db) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("cannot open the store at {}: {e}", cli.db.display());
            return ExitCode::FAILURE;
        }
    };
    let Some(repo) = cli.repo.clone() else {
        eprintln!("--repo is required to back up (or pass --restore-from to rebuild a store instead)");
        return ExitCode::FAILURE;
    };
    if !repo.join(".git").exists() {
        eprintln!(
            "{} is not a git clone (no .git) - point --repo at a clone that already has an origin",
            repo.display()
        );
        return ExitCode::FAILURE;
    }

    // A backup is a write and a declaration, so it fails loudly.
    // The personal library (recipes, books, a training log) travels with the event log: it is
    // written before the export below, so both land in the same commit, and a debounced run that
    // commits nothing leaves a fresh file for the next one.
    let now = ops::backup_state::now_unix();
    // After a failed attempt, wait before trying again instead of paying the
    // same failure at every session start. Exit 0: the hook behaved; `doctor`
    // is where the failure is named.
    if !cli.force {
        if let Some(left) = ops::backup_state::backoff_left_at(&cli.db, now) {
            say(
                &cli,
                format!(
                    "backup: the last attempt failed, next try in {} min (run with --force to try now; doctor names the reason)",
                    left.div_ceil(60)
                ),
            );
            return ExitCode::SUCCESS;
        }
    }
    let library_path = library::default_path(&cli.db);
    if library_path.exists() {
        let out_dir = repo.join(&cli.subdir);
        match std::fs::create_dir_all(&out_dir)
            .map_err(|e| e.to_string())
            .and_then(|()| library::Library::open(&library_path))
            .and_then(|lib| {
                let mut f = std::fs::File::create(out_dir.join("library.jsonl")).map_err(|e| e.to_string())?;
                lib.export_jsonl(&mut f)
            }) {
            Ok(n) => say(&cli, format!("library: {n} line(s) exported")),
            // Never let this stop the event-log backup: half a backup beats
            // none, and the failure is printed rather than swallowed.
            Err(e) => eprintln!("library: NOT exported ({e}) - the event log backup still runs"),
        }
    }

    // The owner's reply rulebook travels too, so a copy made from this backup
    // tidies replies the same way. Plain file copy; a failure never stops the backup.
    match ops::pull::carry_rulebook(&cli.db, &repo.join(&cli.subdir)) {
        Ok(true) => say(&cli, "reply rulebook: carried in the backup"),
        Ok(false) => {}
        Err(e) => eprintln!("reply rulebook: NOT carried ({e}) - the event log backup still runs"),
    }

    // Where this run pushes, named once so the result and the doctor can say it.
    //
    // A repository with no remote at all is a deliberate local copy
    // (`install --set-backup local`): it names no remote, and the copy stays on
    // this machine.
    let local_only = !backup::has_remotes(&repo);
    let (remote_name, address) = if local_only {
        (String::new(), String::new())
    } else {
        match backup::resolve_target(&repo, cli.remote.as_deref()) {
            Ok(target) => match backup::remote_url(&repo, &target.remote) {
                Some(address) => (target.remote, address),
                None => return failed(&cli, &repo, "", "", &format!("the address of remote {} could not be read", target.remote), now),
            },
            Err(e) => return failed(&cli, &repo, "", "", &e.to_string(), now),
        }
    };
    let requested = (!local_only).then_some(remote_name.as_str());
    match backup::backup_to_remote(&store, &repo, &cli.subdir, cli.force, requested) {
        Ok(done) => {
            // A run that was skipped sent nothing: the time of the last copy stays.
            if let Err(e) = ops::backup_state::record_success_for(&cli.db, &repo, &remote_name, &address, ops::backup_state::now_unix(), done.result.ran()) {
                eprintln!("WARNING: the backup went well, but its state could not be saved ({e}); doctor may name the copy as old");
            }
            if local_only {
                say(&cli, &done);
            } else {
                say(&cli, format!("{done} (to {remote_name})"));
            }
            if cli.outcome {
                println!("outcome: {}", done.result.word());
            }
            // The person who only ever reads this one line (this binary runs
            // far more often than `doctor` does) still learns the copy on
            // the NAS has gone stale - see `ops::health::ship_line`'s own
            // doc comment for why it prints nothing at all when this machine
            // was never the one doing the shipping.
            if let Some(ship) = ops::health::ship_line(&cli.db) {
                say(&cli, ship);
            }
            ExitCode::SUCCESS
        }
        Err(e) => failed(&cli, &repo, &remote_name, &address, &e.to_string(), now),
    }
}

/// Say that the backup failed and remember why (`ops::backup_state`), so the next starts wait and doctor names it.
fn failed(cli: &Cli, repo: &std::path::Path, remote: &str, address: &str, reason: &str, now: u64) -> ExitCode {
    if let Err(e) = ops::backup_state::record_failure_for(&cli.db, repo, remote, address, reason, now) {
        eprintln!("WARNING: the failure could not be saved either ({e}); the next start tries again at once");
    }
    eprintln!("backup failed: {reason}");
    ExitCode::FAILURE
}
