use super::*;

pub(crate) fn run(cli: Cli) -> ExitCode {
    if cli.uninstall {
        return uninstall_main(&cli);
    }
    if cli.tidy || cli.tidy_undo {
        return tidy_main(&cli);
    }
    if cli.register_root {
        return register_only(cli.db, cli.per_machine, cli.ask_main);
    }
    if let (Some(machine), Some(root), Some(key)) = (cli.register_machine_root.as_deref(), cli.root_path.as_deref(), cli.project.as_deref()) {
        return register_machine_only(cli.db, key, &root.display().to_string(), machine);
    }
    if let Some(word) = cli.set_mode.as_deref() {
        return set_mode_only(cli.db, word);
    }
    if let Some(word) = cli.set_plan.as_deref() {
        return set_plan_only(cli.db, word);
    }
    if let Some(word) = cli.set_weekly_check.as_deref() {
        return set_weekly_check_only(cli.db, word);
    }
    if let Some(word) = cli.set_recording.as_deref() {
        return set_recording_only(cli.db, word);
    }
    if let Some(word) = cli.set_language.as_deref() {
        return set_language_only(cli.db, word);
    }
    if let Some(word) = cli.set_helpers.as_deref() {
        return set_helpers_only(cli.db, word);
    }
    if let Some(word) = cli.set_starter_rules.as_deref() {
        return set_starter_rules_only(cli.db, word);
    }
    if let Some(word) = cli.set_changelog_flow.as_deref() {
        return set_changelog_flow_only(cli.db, word);
    }
    if let Some(word) = cli.set_connections.as_deref() {
        return set_connections_only(cli.db.clone(), cli.settings.clone(), cli.serve_exe.clone(), cli.move_to_this_store, word);
    }
    if let Some(word) = cli.set_git_hooks.as_deref() {
        return set_git_hooks_only(cli.db.clone(), cli.serve_exe.clone(), cli.code_index_root.clone(), word);
    }
    if let Some(word) = cli.set_reply_rules.as_deref() {
        return set_reply_rules_only(cli.db.clone(), word);
    }
    if cli.set_temp_folder.is_some() || cli.set_tools_folder.is_some() {
        return set_work_folders_only(cli.db, cli.set_temp_folder.as_deref(), cli.set_tools_folder.as_deref());
    }
    if let Some(word) = cli.set_maintainer_project.as_deref() {
        return set_maintainer_project_only(cli.db, word);
    }
    if let Some(word) = cli.set_backup.as_deref() {
        return set_backup_only(cli.db, cli.settings.clone(), word);
    }

    // SECOND MACHINE: a read-only copy, not a memory of its own. The value may
    // come from the environment, which is how the one-line download passes it on.
    if let Some(source) = cli.copy_from.clone().or_else(|| env_value("THOR_COPY_FROM")) {
        return copy_install(&cli, source);
    }
    if !cli.scopes.is_empty() || cli.include_global || cli.whole_memory {
        eprintln!("--scope, --include-global and --whole-memory only work together with --copy-from <the backup>. Nothing was changed.");
        return ExitCode::FAILURE;
    }

    let data_dir = default_data_dir();
    let serve_exe = match cli.serve_exe.or_else(|| sibling("serve")) {
        Some(p) => p,
        None => {
            eprintln!("could not work out where `serve` is - name it with --serve-exe");
            return ExitCode::FAILURE;
        }
    };
    // Filtered on existence on purpose: `sibling` returns a path whether or
    // not the file is there, and registering a tool server that points at a
    // binary that is not present is the same silent half-install the serve
    // check below refuses - the agent would simply never be able to write,
    // with nothing saying why. A missing binary here becomes `None`, which the
    // old-version match turns into a loud refusal, not a dead registration.
    let mcp_exe = cli.mcp_exe.or_else(|| sibling("mcp")).filter(|p| p.exists());
    let db = match cli.db.or_else(|| data_dir.as_ref().map(|d| thor_core::app_data::resolve(&d.join("thor.db")))) {
        Some(p) => p,
        None => {
            eprintln!("could not work out where to keep the memory - name it with --db");
            return ExitCode::FAILURE;
        }
    };
    let code_index_root = cli
        .code_index_root
        .or_else(|| db.parent().map(|d| d.join("codeindex")));
    // This folder is filed under the spelling an existing project already has
    // (case, spaces and hyphens do not open a second project). The code index
    // below keeps the folder's own name: the git hook finds it by that name.
    serve::project::load_known_scopes(&db);

    // The two files this command WRITES to. Defaulted to Claude Code's own
    // per-user locations (see default_settings_path / default_user_mcp_path)
    // rather than demanded as absolute paths a newcomer has no way to know -
    // which was the actual reported blocker. Both writers back up first and
    // only ever add, so a well-known default keeps the safety and drops the
    // friction.
    let settings = match cli.settings.clone().or_else(default_settings_path) {
        Some(p) => p,
        None => {
            eprintln!("could not find your home directory to place settings.json - name it with --settings");
            return ExitCode::FAILURE;
        }
    };
    let mcp_target: Option<PathBuf> = if cli.no_mcp {
        None
    } else {
        match cli.mcp_json.clone().or_else(default_user_mcp_path) {
            Some(p) => Some(p),
            None => {
                eprintln!(
                    "could not find your home directory to place the MCP config - name it with \
                     --mcp-json, or pass --no-mcp to install a read-only memory on purpose"
                );
                return ExitCode::FAILURE;
            }
        }
    };
    // A SECOND COPY NEVER TAKES OVER A REGISTRATION (Z3, D3), and the check
    // runs here, before this run writes anything at all - settings, hooks,
    // the marker, the code index or the store - so "Nothing was changed" in
    // the refusal is literally true. A project already registered at another
    // folder that still exists is refused; see `ops::install::register_root`.
    let mut here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut project = cli.project.clone();
    // `--topic` turns the plain folder this is run from (or the topic it sits
    // in) into one project, named after the folder. Inside a git repository
    // there is nothing to turn: the repository already is the project.
    if cli.topic && serve::project::git_root(&here).is_none() {
        match topic_of(&here) {
            Ok((dir, key)) => {
                here = dir;
                project = Some(key);
            }
            Err(refusal) => {
                eprintln!("{refusal}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(key) = project.clone().or_else(|| serve::project::resolve_project(&here)) {
        let top = serve::project::git_root(&here).unwrap_or_else(|| here.clone());
        let checked = if cli.topic { check_registration_at(&db, &top, &key) } else { check_registration(&db, &here, &key) };
        if let Err(refusal) = checked {
            eprintln!("{refusal}");
            return ExitCode::FAILURE;
        }
    }

    // A hook pointing at a binary that is not there fails OPEN: the agent
    // carries on and the memory simply never speaks again. Nothing reports
    // that afterwards, and THIS is the only moment it is still visible - so it
    // is a refusal, not a warning.
    //
    // A warning stood here. It went to stderr in the middle
    // of a wall of "+ done" lines, which is precisely where an install that
    // did not work hides: a newcomer reads the successes, restarts the agent,
    // and owns a memory that will never speak to them. An installer that can
    // see the failure and completes anyway is the same silent-failure class
    // this whole system exists to refuse.
    if !serve_exe.exists() {
        eprintln!(
            "NOTHING WAS SET UP: the file {} is missing, and THOR cannot work without it. THOR is several small \
             programs that must stay together in ONE folder: the assistant runs the install command again, which \
             downloads and unpacks the whole set into one folder (install is never copied on its own). (For developers: build with `cargo build \
             --release --features semantic` in thor2, or name the real file with --serve-exe.)",
            serve_exe.display()
        );
        return ExitCode::FAILURE;
    }
    // A file that is there but cannot be started is the same failure one step
    // later: every hook would fail open. Asked once, with `--version`, which
    // writes nothing.
    if let Some(problem) = ops::install::launch_problem(&serve_exe) {
        eprintln!("NOTHING WAS SET UP - refusing to write hooks that call a program that does not start. {problem}");
        return ExitCode::FAILURE;
    }

    // One THOR per computer account, refused BEFORE anything is written, so
    // "Nothing was changed" is literally true.
    if !ops::choices::is_off(&db, ops::choices::Choice::Connections) {
        if let Some(refusal) = other_memory_refusal(&settings, &db, cli.move_to_this_store) {
            eprintln!("{refusal}");
            return ExitCode::FAILURE;
        }
    }

    // ~/.claude may not exist yet on a machine where Claude Code has never run, and
    // install_hooks writes the file in it. Made only after every refusal above, so
    // "Nothing was changed" stays true; install_hooks reports the real error if this fails.
    if let Some(parent) = settings.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("! could not make the folder {}: {e}", parent.display());
        }
    }

    println!("Setting THOR up. It only changes the places listed here.");
    println!();
    println!("memory:       {}  (everything THOR remembers is kept in this one file)", db.display());
    println!("Claude Code:  {}  (a backup copy is made first)", settings.display());
    match (&mcp_target, &mcp_exe) {
        (Some(p), Some(_)) => println!("note-saving:  {}  (a backup copy is made first)", p.display()),
        (Some(_), None) => println!("note-saving:  the program that saves notes was not found - see below"),
        (None, _) => println!("note-saving:  off on purpose (--no-mcp): your assistant can read the memory but not add to it"),
    }
    println!();

    // 1. The store. First, because every later step points at it, and because
    // the health check refuses to run without one.
    // WHY CLAUDE CODE MUST BE RESTARTED, collected as the run goes: it loads
    // its hooks and its tool servers only when it starts, and the tool server
    // picks its code index once at its start. A run that changed none of
    // those, on a machine that was set up before, needs no restart.
    let mut restart_because: Vec<&str> = Vec::new();
    let mut code_read_now = false;
    let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let paths = ops::questionnaire::Paths {
        installer: std::env::current_exe().ok(),
        db: Some(absolute(&db)),
        settings: Some(absolute(&settings)),
        tool_server_file: mcp_target.as_deref().map(absolute),
    };
    match ensure_store(&db) {
        Ok(StoreOutcome::Created) => {
            restart_because.push("this is the first install");
            println!("+ created a memory at {}", db.display());
            // Only ever on a store this run created. A brand new memory is
            // empty, and an agent with nothing in front of it writes notes in
            // shapes that never come back - which fails silently on both
            // sides. Seeding an EXISTING memory would be pushing four notes
            // into someone's real work uninvited, so that never happens.
            match seed_working_contract_at(&db, default_user_mcp_path().as_deref(), &paths) {
                Ok(seeded) => {
                    // The numbered first-session list is a lookup item, not a note.
                    let stored = seeded.iter().filter(|s| s.stored && s.id != ops::questionnaire::LOOKUP_ID).count();
                    println!("+ put {stored} starting notes in it. They teach your assistant how to write notes that come back when needed, and give it a few good working habits.");
                    if seeded.iter().any(|s| s.stored && s.id == ops::questionnaire::LOOKUP_ID) {
                        println!("+ put the numbered list of everything this install set up in it too: your assistant shows it to you in your first session, and you answer by number (nothing waits for you).");
                    }
                    say_which_starting_notes_were_refused(&db, &seeded);
                    println!("  You never have to read them. Any of them can be changed or deleted later: just ask your assistant.");
                }
                Err(e) => println!("  ! could not write the starting notes: {e} - the next install run tries again"),
            }
            // The loose files that exist right now (paths only): a later "nothing to
            // order" is not believed for files that vanished behind the tidy step's back.
            if let Some(home) = serve::claude_dirs::home_dir() {
                if let Err(e) = serve::inventory::snapshot_loose_now(&db, &home) {
                    println!("  ! could not note the loose files that exist now ({e}); the tidy step may ask about files that vanished later");
                }
            }
        }
        Ok(StoreOutcome::AlreadyThere) => {
            // A starting note an earlier run could not store is tried again. Only
            // those: a memory that was complete is never seeded again.
            let owed = ops::install::seeding_owed(&db).unwrap_or_else(|e| {
                println!("  ! {e}");
                Vec::new()
            });
            if owed.is_empty() {
                println!("= your memory was already there; nothing in it was touched");
            } else {
                println!("= your memory was already there; {} starting note(s) an earlier run could not store are tried again now", owed.len());
                match ops::install::retry_owed_seeding(&db, default_user_mcp_path().as_deref(), &paths) {
                    Ok(seeded) => {
                        let stored = seeded.iter().filter(|s| s.stored).count();
                        println!("+ put {stored} of them in the memory");
                        say_which_starting_notes_were_refused(&db, &seeded);
                    }
                    Err(e) => println!("  ! could not write the starting notes: {e} - the next install run tries again"),
                }
            }
        }
        Err(e) => {
            eprintln!("install refused: could not create the memory: {e}");
            return ExitCode::FAILURE;
        }
    }

    // 1a. The mode of the bug nudge: THOR finds some of its own bugs and offers
    // one per session to the agent to be written up for the public THOR
    // repository (`serve::thor_bugs`). The default is `release` on every
    // build; only `install --set-mode test` makes the owner's test mode,
    // which publishes nothing. A mode already set is kept.
    // Whatever an earlier build left as a candidate is closed by this install:
    // only new evidence from this build may raise one (`retire_old_evidence`).
    let retired = serve::thor_bugs::retire_old_evidence_at(&db);
    if retired > 0 {
        println!("= {retired} older bug candidate(s) closed: they came from an earlier build");
    }
    match ops::install::settle_mode(&db, None) {
        Ok((mode, how)) => {
            let word = serve::thor_bugs::mode_word(mode);
            match how {
                ops::install::ModeHow::Kept => println!("= bug nudge mode already '{word}' (left untouched)"),
                ops::install::ModeHow::Default => println!(
                    "+ bug nudge mode 'release': if THOR finds a bug in itself, your assistant may offer to report it to the makers - it shows you the exact text first, and nothing is sent without your yes"
                ),
                ops::install::ModeHow::Told => println!("+ bug nudge mode '{word}'"),
                ops::install::ModeHow::Off => println!("= bug reporting is switched off (your choice); left that way"),
            }
        }
        Err(e) => println!("  ! could not write the bug nudge mode: {e}"),
    }

    // 1a-2. The plan: read from Claude Code's own file, never guessed silently.
    // The first-session questions confirm it with the user (numbered item 1).
    let claude_json = default_user_mcp_path();
    let plan_before = serve::plan::read(&db);
    match serve::plan::settle(&db, claude_json.as_deref()) {
        // A second run that finds the same plan on record changes nothing and says so.
        Ok((plan, source, _)) if plan_before == Some((plan, source)) => {
            println!("= plan already '{}' ({}); left alone", plan.word(), source.word())
        }
        Ok((plan, source, found)) => match (source, found.tier_found) {
            (serve::plan::PlanSource::Detected, true) => println!(
                "+ plan: Claude Code says your plan is {} (the first-session questions ask you to confirm it; on a smaller plan THOR's weekly check never runs more than once a week)",
                if plan == serve::plan::Plan::Max { "Max" } else { "Pro or smaller" }
            ),
            (serve::plan::PlanSource::Detected, false) => println!(
                "+ plan: Claude Code's settings do not say which plan you have, so THOR assumes a smaller one (the cheap weekly check); the first-session questions ask you"
            ),
            _ => println!("= plan already '{}' ({}); left alone", plan.word(), source.word()),
        },
        Err(e) => println!("  ! could not write the plan: {e}"),
    }

    // 1b. The response-guard rulebook beside it: what gives the `Stop` hook
    // something to actually check. Checked on THIS run regardless of
    // whether the store above was just created or was already there - a
    // store from before this rulebook existed has exactly the same missing
    // file, and deserves the same fix. Never overwrites one already there.
    if ops::choices::is_off(&db, ops::choices::Choice::ReplyRules) {
        println!("{}", ops::choices::respected_line(ops::choices::Choice::ReplyRules));
    } else {
        match seed_response_rulebook(&db) {
            Ok(report) => match report.outcome {
                RulebookOutcome::Written => {
                    println!("+ added a small file that keeps your assistant's replies tidy: {}", report.path.display())
                }
                RulebookOutcome::AlreadyThere => {
                    println!("= the reply-tidying file was already there ({}); left alone", report.path.display())
                }
            },
            Err(e) => println!("  ! could not write the reply-tidying file: {e}"),
        }
    }

    // 1c. The end-of-session evaluation command. THOR holds a turn open for a
    // verdict on one served note at a time; this is how that debt gets
    // settled in bulk. Written regardless of --no-mcp (see
    // seed_eval_command's own doc comment for why). A copy that is already
    // there is brought up to date; one the owner changed is saved first.
    match serve::claude_dirs::eval_command_file() {
        Some(path) => {
            let bin_dir = serve_exe.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
            match seed_eval_command(&path, &bin_dir, &db) {
                Ok(report) => match report.outcome {
                    EvalCommandOutcome::Written => println!(
                        "+ added the command /thor-eval for your assistant (optional: type it at the end of a work session to tidy the memory): {}",
                        report.path.display()
                    ),
                    EvalCommandOutcome::AlreadyThere => {
                        println!("= the /thor-eval command was already there and is up to date ({})", report.path.display())
                    }
                    EvalCommandOutcome::Refreshed => println!(
                        "+ updated the /thor-eval command to the one that belongs to these programs; you had not changed the old one, so nothing was lost ({})",
                        report.path.display()
                    ),
                    EvalCommandOutcome::RefreshedKeepingCopy => {
                        let copy = report.backup.as_ref().map(|b| b.display().to_string()).unwrap_or_default();
                        println!(
                            "+ updated the /thor-eval command to the one that belongs to these programs ({}). The old one differed from what THOR wrote, so it was saved as {copy} - any changes you made yourself are in that file",
                            report.path.display()
                        )
                    }
                },
                Err(e) => println!("  ! could not add the /thor-eval command: {e}"),
            }
        }
        None => println!("  ! could not find your home folder to place the /thor-eval command"),
    }

    // 2. The hooks: what lets the memory speak at all. Not when the person
    // said no to them (`install --set-connections off`), and not beside the
    // hooks of ANOTHER memory (one THOR per computer account).
    let connections_off = ops::choices::is_off(&db, ops::choices::Choice::Connections);
    if connections_off {
        println!("{}", ops::choices::respected_line(ops::choices::Choice::Connections));
    } else if cli.move_to_this_store {
        match ops::uninstall::remove_thor_hooks(&settings) {
            Ok(n) if n > 0 => println!("+ took THOR's {n} old connection(s) out of Claude Code's settings, so they can point at this memory"),
            Ok(_) => {}
            Err(e) => {
                eprintln!("NOTHING WAS CHANGED: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let specs = standard_hooks(&serve_exe.display().to_string(), &db.display().to_string());
    match if connections_off { None } else { Some(install_hooks(&settings, &specs)) } {
        None => {}
        Some(Ok(report)) => {
            let changed = report.results.iter().filter(|(_, o)| *o != HookOutcome::AlreadyPresent).count();
            if changed > 0 {
                restart_because.push("THOR's connections in Claude Code's settings changed");
            }
            if changed == 0 {
                println!("= THOR was already connected to Claude Code");
            } else {
                println!("+ connected THOR to Claude Code ({changed} of {} connections), so your memory speaks up by itself", report.results.len());
            }
            let upgraded = report.results.iter().filter(|(_, o)| *o == HookOutcome::Upgraded).count();
            if upgraded > 0 {
                println!("  rewrote {upgraded} older connection(s) in the form Windows can always start, with no shell in between; close Claude Code completely and open it again for that to take effect");
            }
            for old in &report.replaced {
                println!("  replaced an older connection of THOR's that pointed somewhere else, so there is only one set: {old}");
            }
            if let Some(p) = report.backup_path.as_ref().filter(|_| changed > 0) {
                println!("  your previous Claude Code settings were saved as {}", p.display());
            }
        }
        Some(Err(e)) => {
            eprintln!("NOTHING WAS CONNECTED to Claude Code: {e}");
            eprintln!("Your memory file was created. Fix the problem named above, then run install again.");
            return ExitCode::FAILURE;
        }
    }

    // 2b. A backup connection wired by an earlier install keeps its own
    // program, memory and folder; it is only rewritten in place in the form
    // Windows can always start (on Windows without Git Bash a shell-form line
    // never runs, so the daily copy would silently stop). Nothing is added.
    //
    // A reinstall from another program folder also MOVES the backup's connection
    // to this folder's backup program (same memory, same backup folder): left
    // pointing at the old folder it would fail silently, and the copies stop.
    if let Ok(existing) = ops::backup_setup::backup_hooks_for(&settings, &db) {
        let here = sibling("backup").filter(|p| p.exists());
        let specs: Vec<HookSpec> = existing
            .into_iter()
            .take(1)
            .map(|command| {
                let command = match (&here, ops::backup_setup::repo_of_command(&command)) {
                    (Some(exe), Some(repo)) => {
                        ops::backup_setup::hook_spec(&exe.display().to_string(), &db.display().to_string(), &repo).command
                    }
                    _ => command,
                };
                HookSpec { event: "SessionStart", matcher: None, command }
            })
            .collect();
        if !specs.is_empty() {
            match install_hooks(&settings, &specs) {
                Ok(report) if report.results.iter().any(|(_, o)| *o == HookOutcome::Replaced) => {
                    restart_because.push("the backup's connection in Claude Code's settings changed");
                    println!("+ moved the backup's connection to this folder's backup program, so the daily copy keeps running");
                }
                Ok(report) if report.results.iter().any(|(_, o)| *o == HookOutcome::Upgraded) => {
                    restart_because.push("the backup's connection in Claude Code's settings changed");
                    println!("  rewrote the backup's connection in the form Windows can always start; close Claude Code completely and open it again for that to take effect");
                }
                Ok(_) => {}
                Err(e) => println!("  ! could not check the backup's connection: {e}"),
            }
        }
    }

    // 3. The git hooks: what keeps the code index from drifting. Only when we
    // know where the indexes live - without an index root there is nothing for
    // a refresh to update, and wiring a machine-wide git setting for nothing is
    // exactly the kind of surprise this installer must not spring.
    // Someone who only keeps notes about a topic may never have installed git,
    // and does not need it: say so, instead of reporting a failed git command.
    if ops::choices::is_off(&db, ops::choices::Choice::GitHooks) {
        println!("{}", ops::choices::respected_line(ops::choices::Choice::GitHooks));
    } else {
        if let Err(why) = wire_git_hooks(&db, &serve_exe, code_index_root.as_deref()) {
            println!("! {why} - skipped the git helpers");
        }
    }

    // 4. The tool server: what lets the agent write back.
    match (&mcp_target, &mcp_exe) {
        (Some(path), Some(exe)) => {
            let mut args = vec!["--db".to_string(), db.display().to_string()];
            if let Some(root) = &code_index_root {
                args.push("--code-index-root".to_string());
                args.push(root.display().to_string());
            }
            match install_tool_server(path, "thor", &exe.display().to_string(), &args) {
                Ok(report) => match report.outcome {
                    ServerOutcome::Added => {
                        restart_because.push("the note-saving program was registered");
                        println!("+ gave your assistant a way to save notes (registered in {})", path.display())
                    }
                    ServerOutcome::AlreadyPresent => println!("= your assistant could already save notes"),
                    ServerOutcome::Replaced => {
                        restart_because.push("the note-saving program was registered");
                        println!("+ gave your assistant a way to save notes (registered in {})", path.display());
                        if let Some(old) = &report.replaced {
                            println!("  this replaced an older one that pointed at {old}");
                        }
                        if let Some(p) = &report.backup_path {
                            println!("  the previous file was saved as {}", p.display());
                        }
                    }
                },
                Err(e) => {
                    eprintln!("THOR is connected to Claude Code, but giving your assistant a way to save notes failed: {e}");
                    eprintln!("Fix the problem named above, then run install again.");
                    return ExitCode::FAILURE;
                }
            }
        }
        (Some(_), None) => {
            eprintln!("The program that lets your assistant save notes (mcp) is missing next to the installer, so your assistant could only read the memory, never add to it. Unpack the whole download into one folder and run install from there again. (To install a read-only memory on purpose: add --no-mcp.)");
            return ExitCode::FAILURE;
        }
        (None, _) => {
            println!("- note-saving was left off (--no-mcp)");
            println!("  your assistant will be able to READ the memory but never add to it");
        }
    }

    // 5. The project scope: the marker only with --project, the code index
    // either way.
    //
    // GIVING A FOLDER ITS OWN MEMORY IS ONE ACTION. on a
    // fresh project the owner asked an agent to scope: it had to find three
    // separate things - the marker file that binds this folder to the key, a
    // first fact carrying that key so the scope exists at all, and a code
    // index under the same key so the post-commit hook has something to
    // refresh. Nothing named them together, and the marker was only found
    // because the owner pointed at another repository that had one. Three
    // steps nobody can discover is a step that gets skipped.
    //
    // Why: in a sandboxed first run
    // that followed the setup page literally. Both the marker write and the
    // code index must not live only behind `if let Some(key) = &cli.project`, but
    // the setup page tells a newcomer to leave that flag off most of the
    // time now, because a folder is already named after its own project (see
    // `serve::project::resolve_project`). Leaving it off therefore wrote no
    // marker AND built no index, with nothing printed either way: a stranger
    // followed the page, restarted their agent, and searching the code
    // answered nothing - the exact silent-failure shape this project refuses
    // everywhere else. Fixed by resolving the name through the same function
    // every other surface uses whenever `--project` is absent, and indexing
    // under it regardless. The flag keeps its two jobs and gains no third:
    // it writes the marker that overrides the folder-derived name, and it
    // still refuses to change a name that is already there.
    if let Some(key) = &project {
        match write_project_marker(&here, key) {
            Ok(MarkerOutcome::Written) => println!("+ this folder now has its own memory, under {key:?}"),
            Ok(MarkerOutcome::AlreadyThere) => println!("= this folder already has its own memory, under {key:?}"),
            Err(e) => {
                eprintln!("everything else is installed, but giving this folder its own memory was refused: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let key_here = project.or_else(|| serve::project::resolve_project(&here));
    // The code index is named by the folder itself, not by the project it is
    // filed under: the git hook that refreshes it has no memory to ask.
    let index_key = serve::project::folder_own_name(&here).or_else(|| key_here.clone()).unwrap_or_default();
    // A plain folder has no code to read and no commits to follow: it is
    // registered as the topic it is, and that is all there is to do.
    let is_plain = serve::project::git_root(&here).is_none();
    match key_here {
        Some(key) if is_plain => match record_topic_opened(&db, &here, &key) {
            Ok(RegisterOutcome::Created { .. } | RegisterOutcome::CreatedUnderRootRecord { .. } | RegisterOutcome::Registered { .. }) => {
                println!("+ '{key}' is now a topic: what you tell your assistant while working in this folder is remembered for this topic only");
                println!("  (this folder is not a programming project, so there is no code to search; your assistant reads your files itself)");
            }
            Ok(RegisterOutcome::AlreadyHere { .. }) => println!("= '{key}' was already set up as a topic here"),
            Ok(RegisterOutcome::Moved { from, to }) => {
                println!("+ the topic '{key}' moved from {from} to {to} (the old folder is gone)")
            }
            Err(e) => println!("  ! could not set up this topic: {e}"),
        },
        Some(key) => match code_index_root.as_deref().map(|r| build_project_index(r, &index_key, &here)).transpose() {
            Ok(Some(Some(files))) => {
                // Not a reason to restart Claude Code: only its connections, the
                // note-saving program and the programs themselves are loaded at
                // its start. Searching the code of THIS folder starts answering
                // the next time Claude Code is opened in it.
                println!("+ read this project's code, {files} file(s), so it can be searched and kept fresh after a commit, a merge or pull, a rebase and a branch switch");
                println!("  searching this project's code starts working the next time Claude Code is opened in this folder");
                code_read_now = true;
                // Immediately after the read succeeds: opens the project in
                // the memory itself, so the very first `remember` filed under
                // it is never refused as an unknown collection (see
                // `record_project_opened`'s own doc comment for the defect
                // this closes). Idempotent - a rerun that hits this same
                // branch (the code index was rebuilt, but the record already
                // exists) writes nothing more.
                print_record_outcome(&db, &here, &key, record_project_opened(&db, &here, &key, files));
            }
            Ok(Some(None)) => {
                println!("= this project's code was already read; a commit, a merge or pull, a rebase and a branch switch each keep it fresh");
                // THE UPGRADE GAP THIS CLOSES: an owner who installed before
                // `record_project_opened` existed (or any run that finds a
                // sidecar but lost the record some other way) hits this
                // branch on every later install, forever - the sidecar is
                // already built, so the fresh-build branch above, the only
                // other place that calls `record_project_opened`, never
                // fires again to close it. Closed the same way here, from
                // the sidecar's own file count rather than a fresh build's
                // stats, and just as idempotent: once recorded, a repeat of
                // THIS branch prints "already recorded" and writes nothing
                // more (see `record_project_opened`'s own doc comment).
                if let Some(root) = code_index_root.as_deref() {
                    match existing_index_file_count(root, &index_key) {
                        Ok(files) => print_record_outcome(&db, &here, &key, record_project_opened(&db, &here, &key, files)),
                        Err(e) => println!("  ! could not read the existing code index to record this project: {e}"),
                    }
                }
            }
            Ok(None) => {}
            Err(e) => println!("- the code here could not be read ({e}) - the memory works, code search does not"),
        },
        None => {
            let installer = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "install".to_string());
            println!("- no topic set up in this folder. That is fine: THOR already works everywhere.");
            println!("  To give one folder (one subject, like 'Kitchen renovation') its own memory, the assistant runs this inside that folder:  \"{installer}\" --topic");
        }
    }

    println!();
    for line in restart_lines(&restart_because, code_read_now) {
        println!("{line}");
    }
    // For the assistant, not for the person: they never run anything themselves.
    let bin_dir = serve_exe.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    println!("FOR THE ASSISTANT (not for the person to read out or run): afterwards, check the setup yourself with THOR's health check, the program doctor in {} with --db {} added. Read its first lines to the person in your own words.", bin_dir.display(), db.display());
    ExitCode::SUCCESS
}
