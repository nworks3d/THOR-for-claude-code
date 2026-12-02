use super::*;

/// Read `on` or `off` for a switch, or say plainly what is allowed (exit 2).
pub(crate) fn on_off(word: &str, what: &str, flag: &str) -> Result<bool, ExitCode> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        other => {
            eprintln!("{what} is 'on' or 'off', not '{other}'. Example: install {flag} off --db <your memory>. Nothing was changed.");
            Err(ExitCode::from(2))
        }
    }
}

/// The memory a switch changes: named with --db and really there.
pub(crate) fn switch_db(db: Option<PathBuf>, flag: &str, word: &str) -> Result<PathBuf, ExitCode> {
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install {flag} {word} --db <your memory>");
        return Err(ExitCode::from(2));
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return Err(ExitCode::FAILURE);
    }
    Ok(db)
}

/// `install --set-connections on|off`: THOR's four entries in Claude Code's
/// settings file, and the recorded choice, and nothing else.
pub(crate) fn set_connections_only(db: Option<PathBuf>, settings: Option<PathBuf>, serve_exe: Option<PathBuf>, move_here: bool, word: &str) -> ExitCode {
    use ops::choices::{set, Choice};
    let on = match on_off(word, "the connection with Claude Code", "--set-connections") {
        Ok(on) => on,
        Err(code) => return code,
    };
    let db = match switch_db(db, "--set-connections", word) {
        Ok(db) => db,
        Err(code) => return code,
    };
    let Some(settings) = settings.or_else(default_settings_path) else {
        eprintln!("could not find your home folder to place Claude Code's settings - name the file with --settings. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    if !on {
        match ops::uninstall::remove_thor_connections(&settings) {
            Ok(n) => println!("+ removed {n} of THOR's connection(s) from Claude Code's settings (nothing else there was touched, and the daily safety copy keeps running)"),
            Err(e) => {
                eprintln!("NOTHING WAS CHANGED: {e}");
                return ExitCode::FAILURE;
            }
        }
        if let Err(e) = set(&db, Choice::Connections, false) {
            eprintln!("the connections were removed, but your no could not be recorded: {e}");
            return ExitCode::FAILURE;
        }
        println!("+ recorded your no: a later install leaves the connections off. To switch them on again the assistant runs install --set-connections on");
        println!("Close Claude Code completely and open it again for this to take effect.");
        return ExitCode::SUCCESS;
    }
    let Some(serve_exe) = serve_exe.or_else(|| sibling("serve")).filter(|p| p.exists()) else {
        eprintln!("NOTHING WAS CHANGED: the program `serve` is not next to the installer. Unpack the whole download into one folder and run install from there.");
        return ExitCode::FAILURE;
    };
    if let Some(problem) = ops::install::launch_problem(&serve_exe) {
        eprintln!("NOTHING WAS CHANGED: {problem}");
        return ExitCode::FAILURE;
    }
    if let Some(refusal) = other_memory_refusal(&settings, &db, move_here) {
        eprintln!("{refusal}");
        return ExitCode::FAILURE;
    }
    if move_here {
        if let Err(e) = ops::uninstall::remove_thor_connections(&settings) {
            eprintln!("NOTHING WAS CHANGED: {e}");
            return ExitCode::FAILURE;
        }
    }
    let specs = standard_hooks(&serve_exe.display().to_string(), &db.display().to_string());
    match install_hooks(&settings, &specs) {
        Ok(report) => {
            let changed = report.results.iter().filter(|(_, o)| *o != HookOutcome::AlreadyPresent).count();
            if changed == 0 {
                println!("= THOR was already connected to Claude Code");
            } else {
                println!("+ connected THOR to Claude Code ({changed} of {} connections)", report.results.len());
            }
        }
        Err(e) => {
            eprintln!("NOTHING WAS CONNECTED to Claude Code: {e}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(e) = set(&db, Choice::Connections, true) {
        eprintln!("the connections are on, but the record of your earlier no could not be cleared: {e}");
        return ExitCode::FAILURE;
    }
    println!("Close Claude Code completely and open it again for this to take effect.");
    ExitCode::SUCCESS
}

/// One THOR per computer account: when Claude Code is already connected to
/// ANOTHER memory that still exists, say so plainly (and the switch that moves
/// the connection), unless the person asked to move. `None` when the way is free.
pub(crate) fn other_memory_refusal(settings: &Path, db: &Path, move_here: bool) -> Option<String> {
    if move_here {
        return None;
    }
    let mine = db.display().to_string().replace('\\', "/").to_lowercase();
    let other = ops::uninstall::connected_memories(settings)
        .ok()?
        .into_iter()
        .find(|m| m.replace('\\', "/").to_lowercase() != mine && Path::new(m).exists())?;
    Some(format!(
        "REFUSED: Claude Code is already connected to another THOR memory ({other}), and one computer account has one. A second set of connections would make both speak at once. To use the memory {} instead, run this again with --move-to-this-store added: it moves the four connections here and the other memory is left as it is. Nothing was changed.",
        db.display()
    ))
}

/// `install --set-git-hooks on|off`.
pub(crate) fn set_git_hooks_only(db: Option<PathBuf>, serve_exe: Option<PathBuf>, code_index_root: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::choices::{set, Choice};
    let on = match on_off(word, "THOR's helpers in git", "--set-git-hooks") {
        Ok(on) => on,
        Err(code) => return code,
    };
    let db = match switch_db(db, "--set-git-hooks", word) {
        Ok(db) => db,
        Err(code) => return code,
    };
    if on {
        let Some(serve_exe) = serve_exe.or_else(|| sibling("serve")).filter(|p| p.exists()) else {
            eprintln!("NOTHING WAS CHANGED: the program `serve` is not next to the installer. Unpack the whole download into one folder and run install from there.");
            return ExitCode::FAILURE;
        };
        let root = code_index_root.or_else(|| db.parent().map(|d| d.join("codeindex")));
        if let Err(e) = set(&db, Choice::GitHooks, true) {
            eprintln!("the record of your earlier no could not be cleared: {e}. Nothing was changed.");
            return ExitCode::FAILURE;
        }
        return match wire_git_hooks(&db, &serve_exe, root.as_deref()) {
            Ok(GitHooksWired::Done) => ExitCode::SUCCESS,
            Ok(GitHooksWired::NotWired) => {
                eprintln!("THE HELPERS WERE NOT WIRED (see the line above): your earlier no is cleared, but git does not use THOR's helpers yet.");
                ExitCode::FAILURE
            }
            Err(why) => {
                eprintln!("THE HELPERS WERE NOT WIRED: {why}. Your earlier no is cleared, but git does not use THOR's helpers yet.");
                ExitCode::FAILURE
            }
        };
    }
    let git = ops::uninstall::RealGit;
    let current = <ops::uninstall::RealGit as ops::uninstall::GitHooksPath>::current(&git);
    match current {
        Some(path) if ops::uninstall::hooks_path_is_thors(Some(&path), &db) => {
            if <ops::uninstall::RealGit as ops::uninstall::GitHooksPath>::unset(&git) {
                println!("+ told git to stop using THOR's helper folder ({path}); git itself stays as it was");
            } else {
                eprintln!("NOTHING WAS CHANGED: git would not let go of THOR's helper folder ({path}).");
                return ExitCode::FAILURE;
            }
        }
        Some(path) => println!("= git's helper folder ({path}) is not THOR's, so it was left alone"),
        None => println!("= git was not using THOR's helpers"),
    }
    if let Err(e) = set(&db, Choice::GitHooks, false) {
        eprintln!("git was changed, but your no could not be recorded: {e}");
        return ExitCode::FAILURE;
    }
    println!("+ recorded your no: a later install leaves them off. The code of a project is no longer refreshed after a commit, and git no longer stops video files or files above 25 MB. To switch them on again the assistant runs install --set-git-hooks on");
    ExitCode::SUCCESS
}

/// `install --set-reply-rules on|off`: the reply rulebook as a whole.
pub(crate) fn set_reply_rules_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::choices::{set, Choice};
    let on = match on_off(word, "the reply rules", "--set-reply-rules") {
        Ok(on) => on,
        Err(code) => return code,
    };
    let db = match switch_db(db, "--set-reply-rules", word) {
        Ok(db) => db,
        Err(code) => return code,
    };
    let rulebook = serve::respond::default_rulebook_path(&db);
    let aside = rulebook.with_file_name("guard-response-rulebook.json.off");
    if on {
        if let Err(e) = set(&db, Choice::ReplyRules, true) {
            eprintln!("the record of your earlier no could not be cleared: {e}. Nothing was changed.");
            return ExitCode::FAILURE;
        }
        if !rulebook.exists() && aside.exists() {
            if let Err(e) = std::fs::rename(&aside, &rulebook) {
                eprintln!("could not put the reply rules back: {e}");
                return ExitCode::FAILURE;
            }
            println!("+ put your reply rules back as you had them");
        } else {
            match seed_response_rulebook(&db) {
                Ok(report) if report.outcome == RulebookOutcome::Written => println!("+ added the reply rules: {}", report.path.display()),
                Ok(_) => println!("= the reply rules were already there"),
                Err(e) => {
                    eprintln!("could not add the reply rules: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        return ExitCode::SUCCESS;
    }
    if rulebook.exists() {
        let _ = std::fs::remove_file(&aside);
        if let Err(e) = std::fs::rename(&rulebook, &aside) {
            eprintln!("NOTHING WAS CHANGED: could not set the reply rules aside: {e}");
            return ExitCode::FAILURE;
        }
        println!("+ set the reply rules aside (your changes in them are kept in {})", aside.display());
    } else {
        println!("= there was no reply rules file");
    }
    if let Err(e) = set(&db, Choice::ReplyRules, false) {
        eprintln!("the rules were set aside, but your no could not be recorded: {e}");
        return ExitCode::FAILURE;
    }
    println!("+ recorded your no: a later install leaves the reply rules off. To switch them on again the assistant runs install --set-reply-rules on");
    ExitCode::SUCCESS
}

/// `install --set-helpers on|off`: store or retract the five notes about helper
/// assistants (the two of helper-agent mode and the three of the starting set
/// that are about helpers) and nothing else.
pub(crate) fn set_helpers_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::install::{set_helpers, HelperChange};
    let on = match word {
        "on" => true,
        "off" => false,
        other => {
            eprintln!("helper-agent mode is 'on' or 'off', not '{other}'. Example: install --set-helpers on --db <your memory>");
            return ExitCode::from(2);
        }
    };
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-helpers {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    let changes = match set_helpers(&db, on) {
        Ok(changes) => changes,
        Err(e) => {
            eprintln!("could not change helper-agent mode: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut refused = false;
    for (id, change) in &changes {
        match change {
            HelperChange::Stored => println!("+ stored the note '{id}'"),
            HelperChange::Restored => println!("+ stored the note '{id}' again (it had been switched off before)"),
            HelperChange::Retracted => println!("+ retracted the note '{id}' (history still shows it)"),
            HelperChange::AlreadyOn => println!("= the note '{id}' was already on"),
            HelperChange::AlreadyOff => println!("= the note '{id}' was already off"),
            HelperChange::Refused(why) => {
                refused = true;
                eprintln!("! could not change the note '{id}': {why}");
            }
        }
    }
    if refused {
        return ExitCode::FAILURE;
    }
    if on {
        println!("helper-agent mode is on for {}: your assistant is reminded of it right before it starts a helper agent. Switch it off again with: install --set-helpers off --db \"{}\"", db.display(), db.display());
    } else {
        println!("helper-agent mode is off for {}", db.display());
    }
    ExitCode::SUCCESS
}

/// `install --set-starter-rules on|off`: store or retract the starter work
/// rules (`ops::install::starter_rule_notes`) and nothing else.
pub(crate) fn set_starter_rules_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::install::{set_starter_rules, HelperChange};
    let on = match on_off(word, "the starter work rules", "--set-starter-rules") {
        Ok(on) => on,
        Err(code) => return code,
    };
    let db = match switch_db(db, "--set-starter-rules", word) {
        Ok(db) => db,
        Err(code) => return code,
    };
    let changes = match set_starter_rules(&db, on) {
        Ok(changes) => changes,
        Err(e) => {
            eprintln!("could not change the starter work rules: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut refused = false;
    let (mut stored, mut retracted, mut unchanged) = (0, 0, 0);
    for (id, change) in &changes {
        match change {
            HelperChange::Stored | HelperChange::Restored => stored += 1,
            HelperChange::Retracted => retracted += 1,
            HelperChange::AlreadyOn | HelperChange::AlreadyOff => unchanged += 1,
            HelperChange::Refused(why) => {
                refused = true;
                eprintln!("! could not change the note '{id}': {why}");
            }
        }
    }
    if refused {
        return ExitCode::FAILURE;
    }
    if on {
        println!("+ the starter work rules are on for {}: {stored} note(s) stored, {unchanged} were already there. Switch them off again with: install --set-starter-rules off --db \"{}\"", db.display(), db.display());
    } else {
        println!("+ the starter work rules are off for {}: {retracted} note(s) retracted (history still shows them), {unchanged} were already off. The notes THOR needs, the helper notes and the changelog notes stay. Switch them on again with: install --set-starter-rules on --db \"{}\"", db.display(), db.display());
    }
    ExitCode::SUCCESS
}

/// The question about a changelog and version numbers, printed for the
/// assistant when a git project gets its memory for the first time and has no
/// answer on record. Never at a folder that is not a code project.
pub(crate) fn print_changelog_question(db: &Path, key: &str, here: &Path) {
    if serve::project::git_root(here).is_none() || serve::changelog_flow::answer(db, key).is_some() {
        return;
    }
    // During the FIRST install the welcome carries the question (proposal 4),
    // so the assistant is not told to ask it now: the question stays pending
    // (no answer on record), and the safety net at the first commit stays.
    let first_session_pending = thor_core::event_store::EventStore::open_existing(db)
        .ok()
        .is_some_and(|store| model::store::show(&store, model::store::SETUP_NOTE_ID).is_ok());
    if first_session_pending {
        println!("+ the question about a changelog and version numbers for '{key}' is part of the welcome in the first session (proposal 4); nothing to ask now");
        return;
    }
    let intro = format!("+ ONE QUESTION FOR THE PERSON about '{key}' (asked once for this project):");
    println!("{}", serve::changelog_flow::ask_block(&intro, &serve::changelog_flow::install_command(), db));
}

/// `install --set-changelog-flow on|off`, from inside a code project: record
/// the answer for that project, and on `on` make sure its notes are in the memory.
pub(crate) fn set_changelog_flow_only(db: Option<PathBuf>, word: &str) -> ExitCode {
    use ops::install::{set_changelog_flow, FlowNoteChange};
    use serve::changelog_flow::Change;
    let on = match word {
        "on" => true,
        "off" => false,
        other => {
            eprintln!("the changelog flow is 'on' or 'off', not '{other}'. Example: install --set-changelog-flow on --db <your memory>");
            return ExitCode::from(2);
        }
    };
    let Some(db) = db else {
        eprintln!("name the memory to set this for: install --set-changelog-flow {word} --db <your memory>");
        return ExitCode::from(2);
    };
    if !db.is_file() {
        eprintln!(
            "REFUSED: there is no memory at {} - check the path given with --db (the one your assistant's hooks name). Nothing was changed.",
            db.display()
        );
        return ExitCode::FAILURE;
    }
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    serve::project::load_known_scopes(&db);
    let Some(top) = serve::project::git_root(&here) else {
        eprintln!("REFUSED: run this from inside the code project (a git folder) it is about. A folder that is not a code project is never asked. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let Some(key) = serve::project::resolve_project(&top) else {
        eprintln!("REFUSED: this folder has no project name to record the answer under. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let (change, notes) = match set_changelog_flow(&db, &key, on) {
        Ok(done) => done,
        Err(e) => {
            eprintln!("could not record the answer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut refused = false;
    for (id, note) in &notes {
        match note {
            FlowNoteChange::Stored => println!("+ stored the note '{id}'"),
            FlowNoteChange::Refreshed => println!("+ rewrote the note '{id}' to the changelog flow (it still had the old starter text)"),
            FlowNoteChange::AlreadyThere => println!("= the note '{id}' was already there"),
            FlowNoteChange::LeftAlone(why) => println!("= left the note '{id}' as it is: {why}"),
            FlowNoteChange::Refused(why) => {
                refused = true;
                eprintln!("! could not store the note '{id}': {why}");
            }
        }
    }
    if refused {
        return ExitCode::FAILURE;
    }
    let again = match change {
        Change::Unchanged => " (this was already the answer; nothing changed)",
        _ => "",
    };
    if on {
        println!("changelog and version numbers are ON for '{key}'{again}: your assistant is reminded of the flow at a commit, a tag and a release. If the project has no CHANGELOG.md, create one ('# Changelog' and an 'Unreleased' section, nothing invented); if it has no version number, propose 0.1.0 to the person. Switch it off with: install --set-changelog-flow off --db \"{}\"", db.display());
    } else {
        println!("changelog and version numbers are OFF for '{key}'{again}: the flow notes are not shown in this project and it is never asked about again. Other projects are not affected. Switch it on later with: install --set-changelog-flow on --db \"{}\"", db.display());
    }
    ExitCode::SUCCESS
}
