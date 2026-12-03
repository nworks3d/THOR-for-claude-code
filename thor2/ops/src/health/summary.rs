use super::*;

/// The first line of every report `doctor` prints - which build produced it.
/// Called directly from `main`, like `checkouts_root_line`: it is said once, before the
/// per-component lines, and is not a component of the health check itself.
pub fn version_line() -> String {
    format!("doctor {}", env!("CARGO_PKG_VERSION"))
}

// ------------------------------------------------------ the short version
//
// The report below is written for the people who build THOR and for the assistant that
// reads it to them: dozens of lines of "teeth", "falsifier" and "crowding". Someone who set
// THOR up for a topic folder and asks "is it working?" needs to tell a healthy memory from a
// broken one. These few lines come first, say in ordinary words whether the three things
// that matter are in place, and each problem names the one next step.

/// What a hook command or a tool-server entry has to contain to count as ours:
/// the memory file's own path, compared the way the installer compares paths
/// (separators and case folded away).
pub(crate) fn folded(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// The events of `CONNECTION_EVENTS` that have no THOR hook for this memory in Claude Code's
/// settings file; all of them when the file cannot be read.
pub(crate) fn events_without_a_hook(settings: &Path, db: &Path) -> Vec<&'static str> {
    match thor_core::app_data::local_app_data() {
        Some(base) => events_without_a_hook_in(settings, db, &base),
        None => events_without_a_hook_spelled(settings, &[db.to_path_buf()]),
    }
}

/// `events_without_a_hook` for a given local app data folder: a hook that names the memory by
/// the short path the Claude desktop app shows and a `db` given as the physical path (or the
/// reverse) name the same file.
pub(crate) fn events_without_a_hook_in(settings: &Path, db: &Path, app_data: &Path) -> Vec<&'static str> {
    events_without_a_hook_spelled(settings, &thor_core::app_data::spellings_in(db, app_data))
}

/// A JSON file read and parsed, with a leading byte-order mark ignored; `None` when it is
/// missing or is not JSON.
fn read_json_file(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(thor_core::json_config::strip_bom(&text)).ok()
}

pub(crate) fn events_without_a_hook_spelled(settings: &Path, spellings: &[std::path::PathBuf]) -> Vec<&'static str> {
    let root = read_json_file(settings);
    let wanted: Vec<String> = spellings.iter().map(|s| folded(&s.display().to_string())).collect();
    let names_this_memory = |hook: &serde_json::Value| {
        let Some(command) = serve::missing_programs::hook_command_line(hook) else { return false };
        let command = folded(&command);
        wanted.iter().any(|want| command.contains(want.as_str())) && (command.contains(" hook") || command.contains(" \"hook\""))
    };
    crate::install::CONNECTION_EVENTS
        .into_iter()
        .filter(|event| {
            let groups = root.as_ref().and_then(|r| r.get("hooks")).and_then(|h| h.get(*event)).and_then(|g| g.as_array());
            !groups.into_iter().flatten().any(|group| {
                group.get("hooks").and_then(|h| h.as_array()).is_some_and(|hooks| hooks.iter().any(names_this_memory))
            })
        })
        .collect()
}

/// Whether Claude Code's tool-server file registers THOR's note-saving
/// program for this memory.
pub(crate) fn tool_server_names_this_memory(mcp_json: &Path, db: &Path) -> bool {
    let Some(root) = read_json_file(mcp_json) else { return false };
    let wanted: Vec<String> = thor_core::app_data::spellings(db).iter().map(|s| folded(&s.display().to_string())).collect();
    root.get("mcpServers")
        .and_then(|servers| servers.get("thor"))
        .and_then(|entry| entry.get("args"))
        .and_then(|args| args.as_array())
        .is_some_and(|args| args.iter().filter_map(|a| a.as_str()).any(|a| wanted.contains(&folded(a))))
}

/// What the short summary also states and doctor reads ONCE, because reading it is slow
/// (the transcripts of a week) or because the person may have named it (`--model-dir`).
#[derive(Default)]
pub struct SummaryInputs {
    /// Hooks Claude Code could not start in the last days (`HookFailures::scan`).
    pub hook_failures: HookFailures,
    /// The folder of the model for search by meaning, when the person named another one.
    pub model_dir: Option<PathBuf>,
}

/// The short version of the report, in plain words: is the memory there, is
/// it connected to Claude Code, can the assistant save notes, and is the
/// folder this was run from a topic or project with its own memory. Nothing
/// here uses THOR's own vocabulary, and each problem ends in one next step.
///
/// `settings` and `mcp_json` are the files Claude Code reads (the installer's
/// defaults); `cwd` is the folder doctor was run from.
///
/// `inputs` is what doctor has read once (see `SummaryInputs`); every PROBLEM names the one next step.
pub fn plain_summary_with(db: &Path, cwd: &Path, settings: Option<&Path>, mcp_json: Option<&Path>, inputs: &SummaryInputs) -> Vec<String> {
    let _one_reading = share_one_reading_of_the_log();
    let ask = "ask your assistant to run THOR's install again, then restart Claude Code";
    let mut lines = vec!["THOR check - the short version".to_string()];

    let read = open_and_read(db);
    match &read {
        Err(StoreTrouble::Unreachable(why)) => lines.push(format!(
            "  PROBLEM: your memory file could not be reached just now ({why}). Nothing is damaged. Next step: make sure that drive or network place is switched on and connected, then run this check again."
        )),
        Err(StoreTrouble::InUse(why)) => lines.push(format!(
            "  PROBLEM: your memory file could not be opened just now: another program seems to be holding it ({why}). Nothing is damaged. Next step: wait a minute, or close the program that has it open, then run this check again."
        )),
        Err(StoreTrouble::Other(why)) => lines.push(format!("  PROBLEM: your memory file cannot be used ({why}). Do not delete anything; {ask}.")),
        Ok(events) if !chain_intact(events) => lines.push(
            "  PROBLEM: your memory file looks damaged. Do not delete it: it is kept in full and can be repaired. Show your assistant the detailed report below."
                .to_string(),
        ),
        Ok(_) => lines.push("  OK: your memory file is there and in good shape.".to_string()),
    }
    // Readable but not writable (read-only, a folder that refuses new files, a full disk): nothing
    // told from now on can be kept, and nothing else here says so.
    if serve::store_dir::cannot_be_written(db) {
        lines.push(
            "  PROBLEM: THOR cannot write to your memory right now (its file is marked read-only, or its folder is full or does not allow new files), so nothing new can be remembered. Next step: ask your assistant to look at the free space and the permissions of the folder the memory is in, then run this check again."
                .to_string(),
        );
    }
    if let Ok(events) = &read {
        let split = split_item_ids(events);
        if !split.is_empty() {
            lines.push(format!("  PROBLEM: {}", split_items_words(&split)));
        }
    }

    // EVERY pinned note taken down through a tool call (unpin, a revise that removes the
    // pin, a retract), whatever its reason, with how THOR let it through: the owner's rule
    // is only as good as his seeing what got past it. The last 30 days, five shown, the
    // rest counted.
    if let Ok(store) = open_store(db) {
        let now = serve::time::now_unix();
        let unpins = match model::store::tool_unpins(&store, 0, i64::MAX) {
            Ok(unpins) => unpins,
            Err(error) => {
                lines.push(format!("  NOTE: the pinned notes taken down in the last 30 days could not be checked: the log cannot be read ({error})"));
                Vec::new()
            }
        };
        let recent: Vec<_> = unpins
            .into_iter()
            .filter(|u| model::store::time_near_seq(&store, u.seq).is_some_and(|at| now - at < RECENT_DAYS * 86_400))
            // THOR's own setup notes are taken down by the very steps the first-session text asks for,
            // so listing them would only show a person a warning about doing what they were told.
            .filter(|u| u.id != model::store::SETUP_NOTE_ID && u.id != model::store::ORDER_NOTE_ID)
            .collect();
        for u in recent.iter().take(LISTED_AT_MOST) {
            lines.push(format!("  NOTE: {}", model::store::unpin_line(u)));
        }
        if recent.len() > LISTED_AT_MOST {
            lines.push(format!("  NOTE: {} more pinned note(s) were taken down in the last 30 days", recent.len() - LISTED_AT_MOST));
        }
    }

    // EVERY call a rule let through because the owner himself asked for the step
    // (`serve::owner_asked`): THOR proved the quoted words were his, never that they asked for
    // that very call, so he sees each one. The last 30 days, newest first, five shown.
    lines.extend(owner_asked_lines(db, serve::time::now_unix()));

    // What the person said no to is their choice, never a problem; a record that cannot be read is.
    if crate::choices::is_damaged(db) {
        lines.push(
            "  PROBLEM: the file that records what you said no to is damaged, so THOR treats every one of those as a no until it is fixed. Next step: ask your assistant to look at install-choices.json beside your memory."
                .to_string(),
        );
    }
    for choice in [crate::choices::Choice::GitHooks, crate::choices::Choice::ReplyRules] {
        if !crate::choices::is_damaged(db) && crate::choices::is_off(db, choice) {
            lines.push(format!(
                "  NOTE: you chose no for {}, so it is off. Nothing is wrong; to switch it on again, ask your assistant.",
                choice.words()
            ));
        }
    }
    let unconnected = settings.map(|s| events_without_a_hook(s, db));
    match unconnected {
        Some(missing) if missing.is_empty() => lines.push("  OK: THOR is connected to Claude Code.".to_string()),
        _ if crate::choices::is_off(db, crate::choices::Choice::Connections) => lines.push(
            "  OK: you chose not to connect THOR to Claude Code, so the memory does not speak up by itself. That is your choice, not a problem; to change it, ask your assistant to switch the connection on."
                .to_string(),
        ),
        Some(missing) if missing.len() < crate::install::CONNECTION_EVENTS.len() => lines.push(format!(
            "  PROBLEM: THOR is only partly connected to Claude Code: it is missing at these moments: {}. Next step: {ask}.",
            missing.join(", ")
        )),
        _ => lines.push(format!(
            "  PROBLEM: Claude Code does not know about THOR yet, so the memory will not speak up. Next step: {ask}."
        )),
    }

    // A copy of another machine's memory: say what it is, and that it has no
    // writer on purpose (a missing note-saving tool is then not a problem).
    let copy_summary = crate::copy_health::summary_line(db, serve::time::now_unix());
    if let Some(summary) = &copy_summary {
        lines.push(format!("  OK: {summary}. It is read-only on purpose: notes are saved on the main machine."));
    }
    match mcp_json.map(|m| tool_server_names_this_memory(m, db)) {
        Some(true) => lines.push("  OK: your assistant can save notes.".to_string()),
        _ if copy_summary.is_some() => {
            lines.push("  NOTE: your assistant reads this copy but does not save notes into it. Notes are saved on the main machine.".to_string())
        }
        _ => lines.push(format!(
            "  PROBLEM: your assistant can read the memory but cannot save notes. Next step: {ask}."
        )),
    }

    // A file THOR keeps beside the memory that could not be read lately: it was set aside and
    // started again from nothing, which `serve` does without a word.
    let aside = state_files_set_aside(db, serve::time::now_unix());
    if !aside.is_empty() {
        let shown: Vec<&str> = aside.iter().take(SET_ASIDE_NAMED).map(String::as_str).collect();
        let more = if aside.len() > SET_ASIDE_NAMED { format!(" and {} more", aside.len() - SET_ASIDE_NAMED) } else { String::new() };
        lines.push(format!(
            "  PROBLEM: {} file(s) THOR keeps beside your memory were damaged and set aside in the last {SET_ASIDE_DAYS} days: {}{more}. THOR started each one again from nothing and kept the damaged one next to it. Next step: ask your assistant to look at the kept file and say whether anything was lost.",
            aside.len(),
            shown.join(", ")
        ));
    }
    // THOR's own hook that Claude Code could not start: the memory was silent at those moments.
    if let Some(words) = inputs.hook_failures.problem_words() {
        lines.push(format!("  PROBLEM: {words}"));
    }
    // The search index against the log, in full: the open of the memory only looks at the newest
    // rows, so a hole in the middle of the index shows up here. THOR heals it by itself at the
    // next start of a conversation (once a day); until then doctor says so, with the one fix.
    if let Ok(store) = open_store(db) {
        if let Err(why) = thor_core::event_store::verify_fts_projection(store.conn()) {
            lines.push(format!(
                "  PROBLEM: the search index of the memory does not match the memory itself ({why}), so searching can miss notes. THOR repairs it by itself at the next start of a conversation. Next step if it stays: ask your assistant to run verify with --rebuild-fts."
            ));
        }
    }
    lines.push(meaning_search_line(db, inputs.model_dir.as_deref()));

    // Silent unless a ship target is known and that machine does not answer.
    if let Some(words) = serve::replica_reach::down_line(db) {
        lines.push(format!("  PROBLEM: {words}"));
    } else if let Some(words) = serve::ship_seen::problem_words(db, serve::time::now_unix()) {
        // Silent unless the last ship failed for another reason than "the other machine does not
        // answer" (that one is named above) and something still tries.
        lines.push(format!("  PROBLEM: {words}"));
    }
    // Silent unless a safety copy was set up and its last attempt failed.
    if let Some(words) = serve::backup_seen::problem_words(db, serve::time::now_unix()) {
        lines.push(format!("  PROBLEM: {words}"));
    }

    let too_broad = model::checkout::is_too_broad_folder(cwd) && !cwd.join(".git").exists();
    if too_broad {
        // Never advise setting this very folder up: the installer refuses it. Say what works.
        lines.push(
            "  NOTE: this folder is too broad to be one subject, so everything kept in it would share one memory. A folder inside it can have its own memory: ask your assistant to set up the folder of one subject."
                .to_string(),
        );
        if cwd.join(model::checkout::MARKER_FILE_NAME).exists() {
            lines.push(format!(
                "  NOTE: an older setup left a hidden file named {} in this folder. It is no longer used for the folders inside it. Removing it ends this memory for the folder itself; ask your assistant if you want that.",
                model::checkout::MARKER_FILE_NAME
            ));
        }
    } else {
    match serve::project::resolve_project(cwd) {
        Some(key) => {
            let usable = open_store(db)
                .ok()
                .is_some_and(|store| serve::project::registered_checkout(&store, Some(&key)).is_ok());
            if usable {
                lines.push(format!("  OK: this folder has its own memory, under the name '{key}'."));
            } else if copy_summary.is_some() {
                // A copy cannot record where this machine keeps the project (it has one writer).
                lines.push(format!(
                    "  NOTE: this folder is called '{key}'. Notes about the project are in this copy, but the main machine does not know yet where this machine keeps the folder, so file checks (rules that look at a file) cannot be tried here. Optional next step: ask your assistant to run THOR's install inside the folder with --register-root --per-machine added; it prints one line to run on the main machine."
                ));
            } else {
                lines.push(format!(
                    "  NOTE: this folder is called '{key}' but is not set up yet. Next step: ask your assistant to give it its own memory (it runs THOR's install inside the folder with --topic added)."
                ));
            }
        }
        None => lines.push(
            "  NOTE: this folder has no memory of its own, so what you tell your assistant here is shared with every other folder. To give one subject its own memory, ask your assistant to do it (it runs THOR's install inside that folder with --topic added)."
                .to_string(),
        ),
    }
    }

    if let Some(line) = ignored_rules_summary(db) {
        lines.push(format!("  NOTE: {line}"));
    }

    // Silent unless two project names differ only in case, spaces or hyphens.
    for line in split_scope_lines(db) {
        lines.push(format!("  NOTE: {line}"));
    }

    // Silent unless a subject holds notes and has no folder of its own.
    if let Some(line) = folderless_note(db) {
        lines.push(format!("  NOTE: {line}"));
    }

    // Silent unless the owner named a temp-until-live or tools folder AND it
    // needs a look (or cannot be reached).
    for note in work_folders_report(db).notes {
        lines.push(format!("  NOTE: {note}"));
    }

    // Silent unless a setting file the owner edits by hand differs from what the last session
    // start saw (`serve::mode_files`): a guard cannot be switched off without a line saying so.
    for line in serve::mode_files::changed_lines(db) {
        lines.push(format!("  NOTE: {}", line.trim_start_matches("[THOR] ")));
    }

    // Silent unless the installed evaluation routine is not the one these programs ship.
    if let Some(routine) = serve::claude_dirs::eval_command_file() {
        lines.extend(eval_routine_note(db, &routine));
    }

    lines.push("Everything below is the detailed report, written for your assistant. You do not need to read it.".to_string());
    lines
}

/// `plain_summary_with` with nothing read beforehand: no hook failures, the default model folder.
#[cfg(test)]
pub(crate) fn plain_summary(db: &Path, cwd: &Path, settings: Option<&Path>, mcp_json: Option<&Path>) -> Vec<String> {
    plain_summary_with(db, cwd, settings, mcp_json, &SummaryInputs::default())
}

/// How long a state file that was set aside stays a PROBLEM of the short summary.
pub const SET_ASIDE_DAYS: i64 = 7;

/// How many damaged files the set-aside problem line names before "and N more".
const SET_ASIDE_NAMED: usize = 3;

/// The state files THOR keeps beside the memory that could not be read and were set aside
/// as `<name>.corrupt` (`serve::store_dir::read_json_for_update`), by the name they were set
/// aside under, when the damaged file was written in the last `SET_ASIDE_DAYS` days. A file
/// that is set aside keeps the time it was last written, which for a damaged state file is
/// the time of the damage. `serve` starts such a file again from nothing without a word, so
/// nobody else tells the person that part of what THOR keeps was lost.
pub(crate) fn state_files_set_aside(db: &Path, now_unix: i64) -> Vec<String> {
    let dir = match db.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".corrupt") {
            continue;
        }
        let written = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since_epoch| since_epoch.as_secs() as i64);
        if written.is_some_and(|at| now_unix - at <= SET_ASIDE_DAYS * 86_400) {
            names.push(name);
        }
    }
    names.sort();
    names
}

/// The one line of the short summary about search by meaning: whether it is on, and
/// when it is not, why - and that THOR works without it. The installer never fetches the
/// model, and the notes are prepared for it only by THOR's hourly job, so on most machines
/// it is off, and this line says so.
pub fn meaning_search_words(mode: serve::semantic_paths::SearchMode, model_dir: Option<&Path>, vectors_built: bool) -> String {
    use serve::semantic_paths::SearchMode;
    match mode {
        SearchMode::CompiledOut => {
            "  NOTE: search by meaning is off: this build of THOR was made without it, so notes are found by their words only. THOR works fully without it.".to_string()
        }
        SearchMode::ModelMissing => {
            let place = model_dir.map_or_else(|| "no folder it could look in".to_string(), |dir| dir.display().to_string());
            format!(
                "  NOTE: search by meaning is off: the model file it needs is not on this computer (THOR looked in {place}), so notes are found by their words only. THOR works fully without it."
            )
        }
        SearchMode::ModelPresent if vectors_built => {
            "  OK: search by meaning is on: notes are found by what they mean, not only by their words.".to_string()
        }
        SearchMode::ModelPresent => {
            "  NOTE: search by meaning is not on yet: the model is on this computer, but no notes have been prepared for it. THOR prepares them by itself every hour, but only on a computer that sends its memory to another one. To prepare them now, ask your assistant to run THOR's vectors-refresh. Until then notes are found by their words only. THOR works fully without it."
                .to_string()
        }
    }
}

/// `meaning_search_words` for this machine: the mode (`serve::semantic_paths`) and whether
/// the vector file beside the memory holds anything.
pub(crate) fn meaning_search_line(db: &Path, model_dir: Option<&Path>) -> String {
    let mode = serve::semantic_paths::search_mode(model_dir);
    let resolved = model_dir.map(Path::to_path_buf).or_else(serve::semantic_paths::default_model_dir);
    let vectors_built = std::fs::metadata(serve::semantic_paths::default_vectors_path(db)).is_ok_and(|meta| meta.len() > 0);
    meaning_search_words(mode, resolved.as_deref(), vectors_built)
}

/// The most project names the short summary spells out.
pub(crate) const FOLDERLESS_NAMES_SHOWN: usize = 5;

/// The one NOTE of the short summary about subjects that hold notes but have no
/// folder of their own (`serve::other_project::folderless_projects`): their notes
/// never come up by themselves. At most five names, then "and N more".
pub fn folderless_note(db: &Path) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("projects without a folder", &why)),
    };
    let found = match serve::other_project::folderless_projects(&store) {
        Ok(found) => found,
        Err(e) => return Some(not_checked("projects without a folder", &format!("{e:#}"))),
    };
    if found.is_empty() {
        return None;
    }
    let shown: Vec<String> = found.iter().take(FOLDERLESS_NAMES_SHOWN).map(|f| format!("'{}' ({})", f.project, f.notes)).collect();
    let more = match found.len().saturating_sub(FOLDERLESS_NAMES_SHOWN) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Some(format!(
        "these subjects have notes but no folder of their own, so the notes never come up by themselves: {}{more}. Next step: ask your assistant to give each a folder (it runs THOR's install inside a new folder with --topic added), or to retire the notes you no longer need.",
        shown.join(", ")
    ))
}

/// The one NOTE of the short summary about the end-of-session routine
/// (`/thor-eval`): present when a routine is installed at `routine` and the
/// installer did not write it from the template this build ships (or left no
/// record of it), absent when it did or when no routine is installed. Judged
/// by the template, never by rendered text, so no spelling of a path matters.
pub fn eval_routine_note(db: &Path, routine: &Path) -> Option<String> {
    match crate::install::eval_command_matches_these_programs(routine, db) {
        Some(false) => Some(
            "  NOTE: the evaluation routine on this machine (the /thor-eval command) is not the one these programs ship, so your assistant may misread parts of an evaluation. Next step: ask your assistant to run THOR's install again; it puts the current routine in place and keeps a changed one as a copy."
                .to_string(),
        ),
        _ => None,
    }
}

/// What `doctor` says about the two folders the owner may name
/// (`serve::work_folders`): temp-until-live and tools. Read afresh, with a time
/// limit, so a network share that is switched off costs a few seconds and a
/// sentence, never a hang. Empty when neither is named.
pub fn work_folders_report(db: &Path) -> serve::work_folders::DoctorLines {
    serve::work_folders::doctor_lines(
        db,
        serve::time::now_unix(),
        serve::work_folders::DOCTOR_READ_LIMIT,
        &serve::work_folders::READERS,
    )
}
