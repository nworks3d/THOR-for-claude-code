use super::*;

/// Say which starting notes the gate refused, with its own words, and that the
/// next install run tries them again.
pub(crate) fn say_which_starting_notes_were_refused(db: &Path, seeded: &[ops::install::SeededItem]) {
    for s in seeded.iter().filter(|s| !s.stored) {
        let why = s.refusal.as_deref().unwrap_or("no reason given");
        println!("  ! {} was refused: {}", s.id, why);
        // THOR's own note refused by THOR's own gate is a bug
        // in THOR: it becomes a candidate (`serve::thor_bugs`).
        serve::thor_bugs::add(db, serve::thor_bugs::seed_refused_finding(&s.id, why));
    }
    if seeded.iter().any(|s| !s.stored) {
        println!("  The notes that did not get in are tried again the next time the install runs.");
    }
}

/// Read this project's code once, under its own key, so `search_code`,
/// `where_used` and `outline` answer here and the post-commit hook has an
/// index to refresh. `Ok(None)` when a finished read already exists: reading it
/// again would throw away the commit it is at for no gain.
///
/// A FILE IS NOT A FINISHED READ. Opening the index creates its file, and a read
/// that then fails (a project with no commit yet, git refusing the folder) would
/// leave that empty file behind: the next install would see a file, say "already
/// read", and searching the code would stay empty for ever. So a failed read removes
/// the file it made, and a file with no commit on record counts as not read yet
/// and is read again.
pub(crate) fn build_project_index(index_root: &Path, key: &str, repo: &Path) -> anyhow::Result<Option<usize>> {
    let db = index_root.join(format!("{key}.db"));
    if db.exists() {
        match codeindex::Store::open(&db).and_then(|store| store.indexed_commit()) {
            Ok(Some(_)) => return Ok(None),
            // An empty leftover: read again below.
            Ok(None) => {}
            // Cannot be told (in use, damaged): leave it exactly as it is.
            Err(e) => anyhow::bail!("the code index at {} could not be opened ({e}); close Claude Code and run the install again", db.display()),
        }
    }
    // Not a git checkout? Then there is nothing to index against a commit,
    // and saying so beats writing an index that can never be refreshed.
    anyhow::ensure!(repo.join(".git").exists(), "this folder is not a git checkout");
    std::fs::create_dir_all(index_root)?;
    let built = codeindex::Store::open(&db).and_then(|mut store| codeindex::build_full(&mut store, repo));
    match built {
        Ok(stats) => Ok(Some(stats.files_indexed)),
        Err(e) => {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let mut name = db.as_os_str().to_owned();
                name.push(suffix);
                let _ = std::fs::remove_file(name);
            }
            anyhow::bail!("{e}. Next step: once git can read this folder and it has its first commit, run the install again from inside it")
        }
    }
}

/// The file count on record in a sidecar that ALREADY exists for `key`, for
/// the branch below that finds one already built: there is no fresh
/// `BuildStats` to report there, but the sidecar itself still knows how many
/// files it holds.
/// The closing lines about restarting Claude Code. It reads THOR's connections
/// and its tool server only when it starts (and the tool server reads the code
/// index once, then), so a restart is asked for only when this run changed one
/// of those, or on the very first install; any other run says none is needed.
pub(crate) fn restart_lines(because: &[&str], code_read_now: bool) -> Vec<String> {
    if because.is_empty() {
        if code_read_now {
            // The tool server looks up the code index once, when it starts. The first line
            // must not say nothing is left to do, because the second says searching
            // starts the next time Claude Code is opened.
            return vec![
                "Done. Your notes work at once, and nothing that Claude Code loads when it starts was changed, so you do not need to restart it for them.".to_string(),
                "One more thing, only if you want your assistant to search this project's code: that starts working the next time Claude Code is opened in this folder (a new conversation there is enough).".to_string(),
            ];
        }
        return vec![
            "Done. Nothing is left for you to do: nothing that Claude Code loads when it starts was changed, so you do not need to restart it.".to_string(),
        ];
    }
    vec![
        "Done. ONE THING LEFT FOR YOU: close Claude Code completely and open it again.".to_string(),
        format!("Claude Code only learns about THOR when it starts, so until you do this nothing above is active ({}).", because.join("; ")),
    ]
}

pub(crate) fn existing_index_file_count(index_root: &Path, key: &str) -> anyhow::Result<usize> {
    let db = index_root.join(format!("{key}.db"));
    let store = codeindex::Store::open(&db).map_err(|e| anyhow::anyhow!(e))?;
    let files = store.file_count().map_err(|e| anyhow::anyhow!(e))?;
    Ok(usize::try_from(files).unwrap_or(0))
}

/// `install --register-root`: register the checkout this is run from, and
/// nothing else. Refuses without `--db` before anything is touched (F7): a
/// registration in the default memory, when the assistant uses another one,
/// would be a registration nobody ever reads.
pub(crate) fn register_only(db: Option<PathBuf>, per_machine: bool, ask_main: bool) -> ExitCode {
    let Some(db) = db else {
        let default = default_data_dir()
            .map(|d| d.join("thor.db").display().to_string())
            .unwrap_or_else(|| "a default memory".to_string());
        eprintln!(
            "name the memory to register in: {} - without --db it would register into {default}, which may not be \
             the memory your assistant uses",
            register_command_for(None)
        );
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks \
             name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    serve::project::load_known_scopes(&db);
    let existing = serve::project::git_root(&here)
        // A broad folder an earlier install marked is not adopted: topic_of reports it.
        .or_else(|| serve::project::plain_root(&here).filter(|top| !model::checkout::is_too_broad_folder(top)))
        .and_then(|top| serve::project::resolve_project(&top));
    let key = match existing {
        Some(key) => key,
        // Not a repository and not a marked topic yet: this IS the plain
        // folder somebody wants a memory for, so it becomes a topic. The
        // second-copy check runs before the marker is written, so a refusal
        // leaves the folder exactly as it was.
        None => {
            let (dir, key) = match topic_of(&here) {
                Ok(found) => found,
                Err(refusal) => {
                    eprintln!("{refusal}");
                    return ExitCode::FAILURE;
                }
            };
            if let Err(refusal) = check_registration_at(&db, &dir, &key) {
                eprintln!("{refusal}");
                return ExitCode::FAILURE;
            }
            if let Err(e) = write_project_marker(&dir, &key) {
                eprintln!("could not mark this folder as a topic: {e}");
                return ExitCode::FAILURE;
            }
            key
        }
    };
    let mut store = match thor_core::event_store::EventStore::open_existing(&db) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("{}", RegisterRefusal::Store(e.to_string()));
            return ExitCode::FAILURE;
        }
    };
    // A marked copy has one writer, so --per-machine there can only ask the main machine.
    let ask_main = ask_main || (per_machine && thor_core::copy_mode::is_copy(&db));
    if ask_main {
        // Validate here (is this a checkout of the project?), write nothing.
        let top = serve::project::git_root(&here).or_else(|| serve::project::plain_root(&here));
        let Some(top) = top.filter(|t| serve::project::resolve_project(t).is_some_and(|r| serve::project::same_project_name(&r, &key))) else {
            eprintln!("REFUSED: run this from inside a checkout of '{key}'. Nothing was changed.");
            return ExitCode::FAILURE;
        };
        println!(
            "This memory is a copy and has one writer, so nothing was written here. On the MAIN machine run this one \
             line (change the --db path to the main machine's memory if it differs):"
        );
        println!(
            "install{} --register-machine-root \"{}\" --project \"{key}\" --root \"{}\" --db \"{}\"",
            std::env::consts::EXE_SUFFIX,
            model::machine::current_machine_id(),
            top.display().to_string().replace('\\', "/"),
            db.display()
        );
        return ExitCode::SUCCESS;
    }
    match register_root_for(&mut store, &here, &key, None, per_machine) {
        Ok(
            RegisterOutcome::Created { root }
            | RegisterOutcome::Registered { root }
            | RegisterOutcome::CreatedUnderRootRecord { root },
        ) => {
            println!("registered '{key}' -> {root}");
            print_changelog_question(&db, &key, &here);
        }
        Ok(RegisterOutcome::AlreadyHere { root }) => {
            println!("= '{key}' is already registered here ({root}) - nothing to do")
        }
        Ok(RegisterOutcome::Moved { from, to }) => {
            println!("moved '{key}' from {from} to {to} (the old checkout is gone)")
        }
        Err(refusal) => {
            eprintln!("{refusal}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// `install --register-machine-root`: on the main machine, record the working
/// copy another machine (a laptop) keeps of `key`.
pub(crate) fn register_machine_only(db: Option<PathBuf>, key: &str, root: &str, machine: &str) -> ExitCode {
    let Some(db) = db.filter(|d| d.is_file()) else {
        eprintln!("REFUSED: name the main memory with --db (an existing thor.db). Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let mut store = match thor_core::event_store::EventStore::open_existing(&db) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("{}", RegisterRefusal::Store(e.to_string()));
            return ExitCode::FAILURE;
        }
    };
    match register_root_remote(&mut store, key, root, machine) {
        Ok(RegisterOutcome::AlreadyHere { root }) => {
            println!("= '{key}' is already registered for {machine} ({root}) - nothing to do")
        }
        Ok(RegisterOutcome::Moved { from, to }) => println!("moved '{key}' for {machine} from {from} to {to}"),
        Ok(
            RegisterOutcome::Created { root }
            | RegisterOutcome::Registered { root }
            | RegisterOutcome::CreatedUnderRootRecord { root },
        ) => println!("registered '{key}' for {machine} -> {root}"),
        Err(refusal) => {
            eprintln!("{refusal}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// The line the per-project install prints for what registering this
/// checkout did.
pub(crate) fn print_record_outcome(db: &Path, here: &Path, key: &str, outcome: Result<RegisterOutcome, RegisterRefusal>) {
    match outcome {
        Ok(RegisterOutcome::Created { root }) => {
            println!("+ recorded this project, '{key}', in the memory: notes about it can now be saved without any extra question");
            println!("+ registered its working copy: {root}");
            print_changelog_question(db, key, here);
        }
        Ok(RegisterOutcome::CreatedUnderRootRecord { root }) | Ok(RegisterOutcome::Registered { root }) => {
            println!("+ registered the working copy of '{key}': {root}");
            print_changelog_question(db, key, here);
        }
        Ok(RegisterOutcome::AlreadyHere { .. }) => println!("= project record already names this checkout"),
        Ok(RegisterOutcome::Moved { from, to }) => {
            println!("+ moved '{key}' from {from} to {to} (the old checkout is gone)")
        }
        Err(e) => println!("  ! could not record this project in the memory: {e}"),
    }
}
