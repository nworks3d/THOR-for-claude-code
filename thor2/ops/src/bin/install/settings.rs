use super::*;

/// `install --set-temp-folder <folder|off>` and `--set-tools-folder <folder|off>`:
/// write the two folder names into `work-folders.json` beside the memory, and
/// nothing else. Every value is checked before anything is written, so a
/// refusal changes nothing.
pub(crate) fn set_work_folders_only(db: Option<PathBuf>, temp: Option<&str>, tools: Option<&str>) -> ExitCode {
    use serve::work_folders::{check_folder, path, set_temp_folder, set_tools_folder};
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-temp-folder <full path of the folder> --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    // None = switch off, Some = the checked folder.
    let mut chosen: Vec<(&str, Option<String>)> = Vec::new();
    for (flag, value) in [("--set-temp-folder", temp), ("--set-tools-folder", tools)] {
        let Some(value) = value else { continue };
        if value.trim().eq_ignore_ascii_case("off") {
            chosen.push((flag, None));
            continue;
        }
        match check_folder(value) {
            Ok(folder) => chosen.push((flag, Some(folder))),
            Err(why) => {
                eprintln!("REFUSED: {flag}: {why} Nothing was changed.");
                return ExitCode::FAILURE;
            }
        }
    }
    let file = path(&db);
    for (flag, folder) in &chosen {
        let written = match *flag {
            "--set-temp-folder" => set_temp_folder(&db, folder.as_deref()),
            _ => set_tools_folder(&db, folder.as_deref()),
        };
        if let Err(e) = written {
            eprintln!("could not write {}: {e}. Nothing more was changed.", file.display());
            return ExitCode::FAILURE;
        }
        match (*flag, folder) {
            ("--set-temp-folder", Some(folder)) => {
                let days = serve::work_folders::settings(&db).temp_max_age_days;
                println!("+ temp-until-live folder set to {folder} (written in {}).", file.display());
                println!("  At the start of a session THOR now tells your assistant, at most once a day, which production folders in it say \"STATUS: live\" (they may be deleted) and which are older than {days} days. THOR only reads the folder: it never deletes, moves or changes anything in it.");
                println!("  What each production folder needs: a name like 2026-10-20_shop_banner (date, repository, subject) and a STATUS.txt whose first line starts with \"STATUS:\". When the production is finished, change that line to \"STATUS: live\".");
                println!("  To change the {days} days, open {} in a text editor and change the number after \"temp_max_age_days\".", file.display());
                println!("  To switch this off again: install --set-temp-folder off --db \"{}\"", db.display());
            }
            ("--set-temp-folder", None) => println!("+ temp-until-live folder switched off: THOR no longer looks at it. Nothing in the folder was touched."),
            (_, Some(folder)) => {
                println!("+ tools folder set to {folder} (written in {}).", file.display());
                println!("  Every session now starts with a list of the helper tools in it, one line per sub-folder, taken from the first line of the README.txt (or README.md) in that sub-folder. Nobody has to keep the list: it is built from the folders.");
                println!("  A new reusable helper gets its own sub-folder there with a README.txt whose first line says in one sentence what it does. Script files written outside any git repository during a session are asked about once, 30 minutes after they were last changed: keep a useful one in the tools folder (a new version replaces the old tool), delete a throwaway one, and tell the owner about anything usable or in doubt (it is deleted only after the owner's own yes). THOR only reads the folder and deletes nothing.");
                println!("  To switch this off again: install --set-tools-folder off --db \"{}\"", db.display());
            }
            (_, None) => println!("+ tools folder switched off: no list, no check, no question about leftover scripts. Nothing in the folder was touched."),
        }
    }
    ExitCode::SUCCESS
}

/// `install --set-maintainer-project <name>|off`: name the project that maintains
/// THOR (or remove the name) and change nothing else.
pub(crate) fn set_maintainer_project_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let Some(db) = db.filter(|d| d.is_file()) else {
        eprintln!("REFUSED: name the memory to set this for: install --set-maintainer-project <project name> --db <your memory>. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let word = word.trim();
    let name = (!word.eq_ignore_ascii_case("off")).then_some(word).filter(|w| !w.is_empty());
    if let Err(e) = serve::thor_changes::set_maintainer_override(&db, name) {
        eprintln!("could not write the maintainer project: {e}. Nothing was changed.");
        return ExitCode::FAILURE;
    }
    match name {
        Some(name) => {
            println!("+ '{name}' now counts as a project that maintains THOR. Its sessions are told about the THOR changes other projects' evaluations asked for, and can list them with `serve --db <your memory> thor-changes`.");
            println!("  To remove it again: install --set-maintainer-project off --db \"{}\"", db.display());
        }
        None => println!("+ the named maintainer project is removed. A project whose working copy holds THOR's own source still counts without a name."),
    }
    ExitCode::SUCCESS
}

/// `install --set-language <code>|off`: write the owner's chosen reply language
/// (or remove it) and nothing else.
pub(crate) fn set_language_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let word = word.trim().to_lowercase();
    let code = if word == "off" {
        None
    } else if serve::respond::language_name(&word).is_some() {
        Some(word.as_str())
    } else {
        let known: Vec<&str> = serve::respond::CHOOSABLE_LANGUAGES.iter().map(|(c, _)| *c).collect();
        eprintln!(
            "'{word}' is not a language THOR can check. Use one of: {}, or 'off'. Example: install --set-language nl --db <your memory>. Nothing was changed.",
            known.join(", ")
        );
        return ExitCode::from(2);
    };
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-language {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    match serve::plan::set_reply_language(&db, code) {
        Ok(()) => {
            match code.and_then(serve::respond::language_name) {
                Some(name) => println!(
                    "reply language set to {name} ({word}) for {}: a reply meant for you that clearly reads as another language is sent back once to be rewritten in {name}. Short replies, code and quoted text are never judged. To switch it off: install --set-language off --db \"{}\"",
                    db.display(),
                    db.display()
                ),
                None => println!(
                    "reply language check switched off for {}: no language is checked any more. Your assistant still answers in the language you write in.",
                    db.display()
                ),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("could not write the language: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `install --set-recording on|off`: write the switch and nothing else.
pub(crate) fn set_recording_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let on = match word {
        "on" => true,
        "off" => false,
        other => {
            eprintln!("recording is 'on' or 'off', not '{other}'. Example: install --set-recording off --db <your memory>");
            return ExitCode::from(2);
        }
    };
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-recording {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    match serve::plan::set_recording(&db, on) {
        Ok(()) if on => {
            println!("recording switched on for {}: real tool calls and replies are kept again, on this machine only, redacted, for 30 days", db.display());
            ExitCode::SUCCESS
        }
        Ok(()) => {
            println!(
                "recording switched off for {}: nothing new is recorded, and the weekly sweep that looks for rules which would wrongly block you says it has no data. What was already recorded is deleted by itself after 30 days.",
                db.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("could not write the switch: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `install --set-backup local|<place>|off`: wire (or remove) the one hook that
/// runs the backup, prepare the git folder, and prove it with a first copy.
pub(crate) fn set_backup_only(db: Option<PathBuf>, settings: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::backup_setup::{backup_hooks_for, default_repo, hook_spec, parse_choice, prepare_repo, prove, remove_backup_hook, Choice};
    let Some(choice) = parse_choice(word) else {
        eprintln!("say where the backup goes: install --set-backup local (on this machine), a folder or address, or off. Example: install --set-backup local --db <your memory>");
        return ExitCode::from(2);
    };
    let Some(db) = db else {
        eprintln!("name the memory to back up: install --set-backup {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    let Some(settings) = settings.or_else(default_settings_path) else {
        eprintln!("could not find your home directory to place settings.json - name it with --settings");
        return ExitCode::FAILURE;
    };
    if choice == Choice::Off {
        return match remove_backup_hook(&settings, &db) {
            Ok(0) => {
                println!("= no backup was wired for {}; nothing to remove", db.display());
                ExitCode::SUCCESS
            }
            Ok(n) => {
                println!("+ backup switched off: removed {n} backup hook from {} (a copy of the file was saved next to it). Copies already made stay where they are.", settings.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("could not switch the backup off: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(backup_exe) = sibling("backup").filter(|p| p.exists()) else {
        eprintln!("NOTHING WAS CHANGED: the backup program (backup) is missing next to the installer. THOR is several small programs that must stay together in one folder: the assistant runs the install command again, which downloads and unpacks the whole set into one folder, then runs this again.");
        return ExitCode::FAILURE;
    };
    let repo = default_repo(&db);
    let spec = hook_spec(&backup_exe.display().to_string(), &db.display().to_string(), &repo.display().to_string());
    // Another backup already wired for this memory (somebody's own, pointing
    // elsewhere) is not ours to replace or to double up beside.
    match backup_hooks_for(&settings, &db) {
        Ok(existing) if existing.iter().any(|c| !ops::install::same_spelling(c, &spec.command)) => {
            eprintln!(
                "NOTHING WAS CHANGED: a backup is already wired for this memory ({}). To choose again, remove it first with: install --set-backup off --db \"{}\"",
                existing[0],
                db.display()
            );
            return ExitCode::FAILURE;
        }
        Ok(_) => {}
        Err(e) => {
            eprintln!("NOTHING WAS CHANGED: {e}");
            return ExitCode::FAILURE;
        }
    }
    if !ops::githooks::git_available() {
        eprintln!("NOTHING WAS CHANGED: git is not installed on this computer, and the backup is a git folder. The install command installs git by itself: the assistant runs it again, then runs this again.");
        return ExitCode::FAILURE;
    }
    let place = match &choice {
        Choice::Place(place) => Some(place.as_str()),
        _ => None,
    };
    let prepared = match prepare_repo(&repo, place) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("NOTHING WAS WIRED: could not prepare the backup folder: {e}");
            return ExitCode::FAILURE;
        }
    };
    if prepared.created {
        println!("+ made the backup folder {} (a git folder)", repo.display());
    } else {
        println!("= the backup folder {} was already there", repo.display());
    }
    match &prepared.place {
        Some(address) => println!("+ copies also go to {address} (as the remote 'nas')"),
        None if prepared.dropped_remote => println!("+ the earlier place was taken away: copies now stay on this machine"),
        None => println!("= copies stay on this machine"),
    }
    if let Some(parent) = settings.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(parent);
    }
    match install_hooks(&settings, &[spec]) {
        Ok(report) if report.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent) => {
            println!("= the backup was already connected to Claude Code")
        }
        Ok(report) if report.results.iter().all(|(_, o)| *o == HookOutcome::Upgraded) => {
            println!("+ rewrote the backup's connection in the form Windows can always start; close Claude Code completely and open it again for that to take effect")
        }
        Ok(_) => println!("+ connected the backup to Claude Code: it runs when a session starts (at most one copy a day)"),
        Err(e) => {
            eprintln!("the backup folder is ready but connecting it to Claude Code failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    match prove(&backup_exe, &db, &repo) {
        Ok(line) => {
            println!("+ first copy made now, to prove it works: {}", ops::backup_setup::plain_proof(&line, &repo));
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("the first copy FAILED, so the backup is wired but not working yet: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// `install --set-weekly-check on|off`: write the switch and nothing else.
pub(crate) fn set_weekly_check_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let on = match word {
        "on" => true,
        "off" => false,
        other => {
            eprintln!("the weekly check is 'on' or 'off', not '{other}'. Example: install --set-weekly-check off --db <your memory>");
            return ExitCode::from(2);
        }
    };
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-weekly-check {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name).              Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    match serve::plan::set_weekly_check(&db, on) {
        Ok(()) => {
            println!("weekly check set to '{word}' for {}", db.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("could not write the switch: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `install --set-plan max|small`: write the plan and nothing else.
pub(crate) fn set_plan_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let Some(plan) = serve::plan::Plan::from_word(word) else {
        eprintln!("the plan is 'max' or 'small' (Pro and anything smaller), not '{word}'. Example: install --set-plan small --db <your memory>");
        return ExitCode::from(2);
    };
    let Some(db) = db else {
        eprintln!("name the memory to set the plan for: install --set-plan {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). \
             Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    // Told by the user: `confirmed` when Claude Code's file had a tier to
    // confirm, `asked` when it had none.
    let found = default_user_mcp_path().map(|p| serve::plan::detect_in(&p));
    let source = match found {
        Some(d) if d.tier_found => serve::plan::PlanSource::Confirmed,
        _ => serve::plan::PlanSource::Asked,
    };
    match serve::plan::write(&db, plan, source) {
        Ok(()) => {
            println!("plan set to '{}' ({}) for {}", plan.word(), source.word(), db.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("could not write the plan: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `install --set-mode release|test`: write the mode and nothing else.
pub(crate) fn set_mode_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    let mode = match word {
        "release" => Some(serve::bug_report::Mode::Release),
        "test" => Some(serve::bug_report::Mode::Test),
        "off" => None,
        other => {
            eprintln!("the mode is 'release', 'test' or 'off', not '{other}'. Example: install --set-mode test --db <your memory>");
            return ExitCode::from(2);
        }
    };
    let Some(db) = db else {
        eprintln!("name the memory to set the mode for: install --set-mode {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). \
             Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    let written = match mode {
        Some(mode) => serve::thor_bugs::write_mode(&db, mode),
        None => serve::thor_bugs::write_bug_reports_off(&db),
    };
    match written {
        Ok(()) => {
            println!("bug nudge mode set to '{word}' for {}", db.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("could not write the mode: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The binary named `name` sitting next to this installer, with the
/// platform's own executable suffix.
pub(crate) fn sibling(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}
