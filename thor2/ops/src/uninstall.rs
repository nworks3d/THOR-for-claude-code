//! `install --uninstall`: take THOR out again, in two phases, run by the
//! assistant itself so the person types nothing.
//!
//! WHAT IS NEVER TOUCHED. THOR removes only what THOR put there. It never
//! removes, and never offers to remove, git, Python, Microsoft's Visual C++
//! runtime or any other program: Claude Code itself uses Git for Windows, and
//! an uninstall script that also took git out (it happened) leaves the person
//! without a working Claude Code. Foreign hooks, foreign tool servers and a git
//! hooks folder somebody else set are left exactly as they are.
//!
//! PHASE 1 (`phase_one`, Claude Code may be running): THOR's own hook entries
//! (every event, shell form and exec form, the backup hook too), the `thor`
//! tool server, the /thor-eval command file THOR wrote, and git's global
//! `core.hooksPath` but only when it points at THOR's own githooks folder.
//!
//! PHASE 2 (`phase_two`, after Claude Code was closed and opened again so it
//! no longer runs a THOR program): refuses while a program from THOR's folder
//! is running, removes the `.bak` copies THOR's install made, and keeps the
//! memory unless the person said to delete it. A program cannot delete its own
//! folder while it runs, so it ends by naming that folder for the assistant.

use crate::githooks::{decide_hooks_path, HooksPathOutcome};
use crate::install::{command_words, edit_config_file, flatten_word, Edit};
use serde_json::Value;
use serve::missing_programs::hook_command_line;
use std::path::{Path, PathBuf};



#[cfg(test)]
mod tests;

/// Where THOR's pieces live for one uninstall.
#[derive(Debug, Clone)]
pub struct Targets {
    /// Claude Code's settings file (holds the hooks).
    pub settings: PathBuf,
    /// Claude Code's tool-server file (`~/.claude.json`, or `.claude.json` in the
    /// folder `CLAUDE_CONFIG_DIR` names).
    pub claude_json: PathBuf,
    /// The /thor-eval command file, when the home folder is known.
    pub eval_command: Option<PathBuf>,
    /// The memory file; its folder also holds THOR's githooks folder.
    pub db: PathBuf,
}

impl Targets {
    /// The files THOR's install touched, found where Claude Code keeps them
    /// (`serve::claude_dirs`): in the folder `config_dir` names when it is set and not
    /// empty, else under `home`. `settings` and `claude_json` are the files a person
    /// named by hand (`--settings`, `--mcp-json`); they win. `None` when a file is
    /// neither named nor findable (no home folder at all).
    ///
    pub fn found(
        config_dir: Option<&std::ffi::OsStr>,
        home: Option<&std::ffi::OsStr>,
        settings: Option<PathBuf>,
        claude_json: Option<PathBuf>,
        db: PathBuf,
    ) -> Option<Targets> {
        Some(Targets {
            settings: settings.or_else(|| serve::claude_dirs::settings_file_from(config_dir, home))?,
            claude_json: claude_json.or_else(|| serve::claude_dirs::state_file_from(config_dir, home))?,
            eval_command: serve::claude_dirs::eval_command_file_from(config_dir, home),
            db,
        })
    }

    /// `found`, from the environment.
    pub fn found_in_environment(settings: Option<PathBuf>, claude_json: Option<PathBuf>, db: PathBuf) -> Option<Targets> {
        Targets::found(serve::claude_dirs::config_dir_var().as_deref(), serve::claude_dirs::home_from_env().as_deref(), settings, claude_json, db)
    }
}

/// Git's global `core.hooksPath`, behind a seam so a test never touches the
/// machine's real configuration.
pub trait GitHooksPath {
    fn current(&self) -> Option<String>;
    fn unset(&self) -> bool;
}

/// The real thing: the `git` program, started without a window.
pub struct RealGit;

impl GitHooksPath for RealGit {
    fn current(&self) -> Option<String> {
        crate::githooks::global_hooks_path()
    }
    fn unset(&self) -> bool {
        crate::githooks::unset_global_hooks_path()
    }
}

/// What phase 1 did, in the order the plain lines are printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhaseOneReport {
    pub hooks_removed: usize,
    pub tool_server_removed: bool,
    pub eval_command_removed: bool,
    /// The commands folder the routine sat in was empty afterwards and was removed too.
    pub commands_folder_removed: bool,
    /// `Some(path)` when git's hooks folder was THOR's and was cleared.
    pub git_hooks_path_cleared: Option<String>,
    /// `Some(path)` when git's hooks folder is somebody else's and was left.
    pub git_hooks_path_left: Option<String>,
    /// What could not be removed, each with its reason.
    pub problems: Vec<String>,
}

impl PhaseOneReport {
    /// Whether something THOR owns could not be removed.
    pub fn has_problems(&self) -> bool {
        !self.problems.is_empty()
    }

    pub fn nothing_to_remove(&self) -> bool {
        self.hooks_removed == 0
            && !self.tool_server_removed
            && !self.eval_command_removed
            && self.git_hooks_path_cleared.is_none()
    }

    /// The plain lines for the person, ending with the one next step.
    pub fn plain_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.hooks_removed > 0 {
            lines.push(format!("+ removed THOR's {} connection(s) from Claude Code's settings (nothing else there was touched)", self.hooks_removed));
        }
        if self.tool_server_removed {
            lines.push("+ removed the note-saving connection of THOR from Claude Code".to_string());
        }
        if self.eval_command_removed {
            lines.push("+ removed the /thor-eval command".to_string());
        }
        if self.commands_folder_removed {
            lines.push("+ removed the empty commands folder it sat in".to_string());
        }
        if let Some(path) = &self.git_hooks_path_cleared {
            lines.push(format!("+ told git to stop using THOR's helper folder ({path}); git itself stays installed"));
        }
        if let Some(path) = &self.git_hooks_path_left {
            lines.push(format!("= git's helper folder ({path}) is not THOR's, so it was left alone"));
        }
        for problem in &self.problems {
            lines.push(format!("! {problem}"));
        }
        if self.nothing_to_remove() && self.problems.is_empty() {
            lines.push("= nothing of THOR was left in Claude Code's settings".to_string());
        }
        lines.push("Next step: close Claude Code completely and open it again, then say: finish removing THOR.".to_string());
        lines
    }
}

fn read_json_object(path: &Path) -> anyhow::Result<Option<(String, Value)>> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(path)?;
    let root = parse_object(path, &raw)?;
    Ok(Some((raw, root)))
}

/// `raw` (the text of `path`) as a JSON object, or the plain reason it is not one.
fn parse_object(path: &Path, raw: &str) -> anyhow::Result<Value> {
    let root: Value = serde_json::from_str(thor_core::json_config::strip_bom(raw))
        .map_err(|e| anyhow::anyhow!("{} is not valid JSON ({e}) - refusing to touch it", path.display()))?;
    anyhow::ensure!(root.is_object(), "{} does not hold a JSON object at the top level - refusing to touch it", path.display());
    Ok(root)
}

/// Whether one hook entry is THOR's own: the program is `serve` (its last
/// word `hook`) or `backup`, in shell form or in exec form. With a `db` it
/// must also name that memory (in any spelling of the path); with `None` it
/// is THOR's whatever memory it names, which is what an uninstall removes.
fn is_thors_hook(hook: &Value, db: Option<&str>) -> bool {
    if hook.get("type").and_then(Value::as_str) != Some("command") {
        return false;
    }
    let Some(line) = hook_command_line(hook) else { return false };
    let words = command_words(&line);
    let Some(program) = words.first() else { return false };
    let stem = Path::new(program).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_lowercase();
    let wanted = db.map(flatten_word);
    let names_db = words.windows(2).any(|pair| pair[0] == "--db" && wanted.as_ref().is_none_or(|w| pair[1] == *w));
    match stem.as_str() {
        "serve" => names_db && words.last().is_some_and(|w| w == "hook"),
        "backup" => names_db,
        _ => false,
    }
}

/// How many of THOR's hook entries the settings file holds, whatever memory
/// each one names.
pub fn thor_hooks_in(settings: &Path) -> anyhow::Result<usize> {
    let Some((_, root)) = read_json_object(settings)? else { return Ok(0) };
    let mut count = 0;
    for groups in root.get("hooks").and_then(Value::as_object).into_iter().flat_map(|h| h.values()) {
        for group in groups.as_array().into_iter().flatten() {
            count += group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|h| is_thors_hook(h, None)).count();
        }
    }
    Ok(count)
}

/// The memories THOR's `serve ... hook` entries in the settings file name
/// (each path as written, without repeats). One THOR per machine account: a
/// second memory would add a second set of hooks, so the installer looks here
/// first.
pub fn connected_memories(settings: &Path) -> anyhow::Result<Vec<String>> {
    let Some((_, root)) = read_json_object(settings)? else { return Ok(Vec::new()) };
    let mut found: Vec<String> = Vec::new();
    for groups in root.get("hooks").and_then(Value::as_object).into_iter().flat_map(|h| h.values()) {
        for group in groups.as_array().into_iter().flatten() {
            for hook in group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|h| is_thors_hook(h, None)) {
                let Some(line) = hook_command_line(hook) else { continue };
                // The path as written, never the flattened (lowercased) spelling that is compared.
                let words = crate::install::raw_command_words(&line);
                if let Some(db) = words.windows(2).find(|pair| pair[0] == "--db").map(|pair| pair[1].clone()) {
                    if !found.iter().any(|f| flatten_word(f) == flatten_word(&db)) {
                        found.push(db);
                    }
                }
            }
        }
    }
    Ok(found)
}

/// Remove THOR's hook entries (every event, whatever memory each one names)
/// and nothing else. A group that
/// held only THOR's entries goes; a group with anything else keeps it. The
/// file is saved as `<name>.bak` first (only when no backup exists yet), must
/// parse before and after, and is not rewritten at all when there is nothing
/// to remove. Returns how many entries went.
pub fn remove_thor_hooks(settings: &Path) -> anyhow::Result<usize> {
    remove_hooks(settings, false)
}

/// Remove only the four entries that connect THOR to Claude Code (`serve ... hook`), whatever
/// memory each names. The daily safety copy's entry (`backup`) is a separate choice and stays.
pub fn remove_thor_connections(settings: &Path) -> anyhow::Result<usize> {
    remove_hooks(settings, true)
}

/// Whether a hook entry of THOR's is one of the four connections (the `serve` program).
fn is_connection_entry(hook: &Value) -> bool {
    let Some(line) = hook_command_line(hook) else { return false };
    let words = command_words(&line);
    words.first().is_some_and(|p| Path::new(p).file_stem().and_then(|s| s.to_str()).unwrap_or_default().eq_ignore_ascii_case("serve"))
}

fn remove_hooks(settings: &Path, connections_only: bool) -> anyhow::Result<usize> {
    let (removed, _) = edit_config_file(settings, |raw| {
        let Some(raw) = raw else { return Ok(Edit::Keep(0)) };
        let root = parse_object(settings, raw)?;
        remove_hooks_from(raw, root, connections_only)
    })?;
    Ok(removed)
}

/// The settings text `remove_hooks` writes: `root` (parsed from `raw`) without THOR's entries.
fn remove_hooks_from(raw: &str, mut root: Value, connections_only: bool) -> anyhow::Result<Edit<usize>> {
    let mut removed = 0;
    if let Some(events) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        let mut emptied_events: Vec<String> = Vec::new();
        for (event, groups) in events.iter_mut() {
            let Some(groups) = groups.as_array_mut() else { continue };
            let removed_before = removed;
            // Only a group THOR emptied goes; a group somebody left empty stays.
            let mut emptied_by_us = Vec::new();
            for (i, group) in groups.iter_mut().enumerate() {
                if let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    let before = hooks.len();
                    hooks.retain(|h| !(is_thors_hook(h, None) && (!connections_only || is_connection_entry(h))));
                    removed += before - hooks.len();
                    if before > hooks.len() && hooks.is_empty() {
                        emptied_by_us.push(i);
                    }
                }
            }
            let mut index = 0;
            groups.retain(|_| {
                let keep = !emptied_by_us.contains(&index);
                index += 1;
                keep
            });
            // Switching the connections off leaves no empty list behind for an event that held only THOR's.
            if connections_only && removed > removed_before && groups.is_empty() {
                emptied_events.push(event.clone());
            }
        }
        for event in emptied_events {
            events.remove(&event);
        }
    }
    if removed == 0 {
        return Ok(Edit::Keep(0));
    }
    let text = thor_core::json_config::with_bom(
        serde_json::to_string_pretty(&root)? + "
",
        raw.starts_with(thor_core::json_config::BOM),
    );
    // The result must parse again before it replaces anything.
    serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&text))
        .map_err(|e| anyhow::anyhow!("the rewritten settings would not parse ({e}); nothing was changed"))?;
    Ok(Edit::Write { text, value: removed })
}

/// Remove the `thor` entry of `mcpServers` when it is THOR's own program
/// (`mcp`). Another server, or a `thor` entry that runs something else, stays.
pub fn remove_thor_tool_server(claude_json: &Path) -> anyhow::Result<bool> {
    let (removed, _) = edit_config_file(claude_json, |raw| {
        let Some(raw) = raw else { return Ok(Edit::Keep(false)) };
        let mut root = parse_object(claude_json, raw)?;
        let is_ours = root
            .get("mcpServers")
            .and_then(|s| s.get("thor"))
            .and_then(|e| e.get("command"))
            .and_then(Value::as_str)
            .is_some_and(|c| {
                let stem = Path::new(&c.replace('\\', "/")).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_lowercase();
                stem == "mcp"
            });
        if !is_ours {
            return Ok(Edit::Keep(false));
        }
        root["mcpServers"].as_object_mut().expect("checked above").remove("thor");
        let text = thor_core::json_config::with_bom(
            serde_json::to_string_pretty(&root)? + "
",
            raw.starts_with(thor_core::json_config::BOM),
        );
        serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&text))?;
        Ok(Edit::Write { text, value: true })
    })?;
    Ok(removed)
}

/// Whether git's global hooks folder is THOR's own githooks folder.
pub fn hooks_path_is_thors(current: Option<&str>, db: &Path) -> bool {
    let Some(dir) = db.parent().map(|d| d.join("githooks")) else { return false };
    let ours = dir.to_string_lossy().replace('\\', "/");
    if decide_hooks_path(current, &ours) == HooksPathOutcome::AlreadyOurs {
        return true;
    }
    // A hooks folder THOR made for another memory is THOR's too: it carries THOR's own header in every dispatcher.
    current.map(str::trim).filter(|c| !c.is_empty()).is_some_and(crate::githooks::is_thor_made_hooks_dir)
}

/// Phase 1. Everything it removes is THOR's own; see the module comment.
pub fn phase_one(targets: &Targets, git: &dyn GitHooksPath) -> anyhow::Result<PhaseOneReport> {
    // Both files are checked before anything is written, so a damaged file
    // stops the whole thing with nothing changed.
    read_json_object(&targets.settings)?;
    read_json_object(&targets.claude_json)?;

    let mut report = PhaseOneReport { hooks_removed: remove_thor_hooks(&targets.settings)?, ..Default::default() };
    report.tool_server_removed = remove_thor_tool_server(&targets.claude_json)?;

    if let Some(path) = targets.eval_command.as_ref().filter(|p| p.exists()) {
        let ours = std::fs::read_to_string(path)
            .map(|t| t.to_lowercase().contains("thor"))
            .unwrap_or(false);
        let removed = if ours {
            Some(std::fs::remove_file(path))
        } else {
            None
        };
        if let Some(Err(e)) = &removed {
            report.problems.push(format!(
                "the /thor-eval command ({}) could not be removed ({e})",
                path.display()
            ));
        }
        if matches!(removed, Some(Ok(()))) {
            report.eval_command_removed = true;
            // The folder THOR's routine sat in goes too, but only when nothing else is in it
            // (somebody else's command, or a folder that was never ours, stays).
            if let Some(folder) = path.parent() {
                if std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none()) && std::fs::remove_dir(folder).is_ok() {
                    report.commands_folder_removed = true;
                }
            }
        }
    }

    if let Some(current) = git.current() {
        if hooks_path_is_thors(Some(&current), &targets.db) {
            if git.unset() {
                report.git_hooks_path_cleared = Some(current);
            } else {
                report.problems.push(format!(
                    "git's helper folder ({current}) is THOR's but git would not clear it"
                ));
            }
        } else {
            report.git_hooks_path_left = Some(current);
        }
    }
    Ok(report)
}

/// The programs of THOR's folder that are running right now (file names),
/// found by asking the system. The installer itself is not counted.
pub trait RunningPrograms {
    fn running_in(&self, bin_dir: &Path) -> Vec<String>;
}

/// The real check: Windows asks PowerShell (windowless) for every running
/// program's path, other systems read `/proc`.
pub struct RealProcesses;

impl RunningPrograms for RealProcesses {
    fn running_in(&self, bin_dir: &Path) -> Vec<String> {
        let wanted = flatten_word(&bin_dir.display().to_string());
        let own = std::env::current_exe().ok().map(|p| flatten_word(&p.display().to_string()));
        let mut paths: Vec<String> = Vec::new();
        #[cfg(windows)]
        {
            let mut command = std::process::Command::new("powershell");
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath } | ForEach-Object { $_.ExecutablePath }",
            ]);
            thor_core::process::windows_powershell_own_modules(&mut command);
            let out = thor_core::process::without_console_window(&mut command).output();
            if let Ok(out) = out {
                paths.extend(String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()));
            }
        }
        #[cfg(not(windows))]
        {
            if let Ok(entries) = std::fs::read_dir("/proc") {
                for entry in entries.flatten() {
                    if let Ok(target) = std::fs::read_link(entry.path().join("exe")) {
                        paths.push(target.display().to_string());
                    }
                }
            }
        }
        let mut names: Vec<String> = paths
            .into_iter()
            .filter(|p| !p.is_empty())
            .filter(|p| {
                let flat = flatten_word(p);
                Path::new(&flat).parent().is_some_and(|d| d.to_string_lossy() == wanted.as_str()) && Some(&flat) != own.as_ref()
            })
            .filter_map(|p| Path::new(&p.replace('\\', "/")).file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

/// What phase 2 did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhaseTwoReport {
    pub backup_copies_removed: Vec<PathBuf>,
    pub memory_deleted: Vec<PathBuf>,
    pub memory_kept: Option<PathBuf>,
    /// What could not be removed, each with its reason.
    pub problems: Vec<String>,
    /// The folder of the programs, for the assistant to delete itself.
    pub program_folder: PathBuf,
}

impl PhaseTwoReport {
    /// Record one deletion under the memory: listed when it worked, a problem line when it did not.
    fn record_deletion(&mut self, path: &Path, result: std::io::Result<()>) {
        match result {
            Ok(()) => self.memory_deleted.push(path.to_path_buf()),
            Err(e) => self
                .problems
                .push(format!("{} could not be removed ({e})", path.display())),
        }
    }

    /// Whether something THOR owns could not be removed.
    pub fn has_problems(&self) -> bool {
        !self.problems.is_empty()
    }

    pub fn plain_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for path in &self.backup_copies_removed {
            lines.push(format!("+ removed THOR's saved copy of a Claude Code settings file ({})", path.display()));
        }
        if !self.memory_deleted.is_empty() && self.problems.is_empty() {
            // These are files and folders, not notes: say so, never a count of notes.
            lines.push(format!(
                "+ deleted your memory, as you asked: the memory file and the {} other file(s) and folder(s) THOR kept beside it",
                self.memory_deleted.len().saturating_sub(1)
            ));
            lines.push("= kept, if you have them: THOR's safety copies (backup-repo) and your personal library (library.db)".to_string());
        }
        for problem in &self.problems {
            lines.push(format!("! {problem}"));
        }
        if let Some(path) = &self.memory_kept {
            lines.push(format!("= your memory was kept at {}; delete that folder yourself any time", path.display()));
        }
        lines.push(format!(
            "Last step for the assistant: delete the folder {} (with Remove-Item, to the Recycle Bin is fine); a program cannot delete the folder it runs from. git, Python and the Visual C++ runtime stay.",
            self.program_folder.display()
        ));
        lines
    }
}

/// THOR's own files of the tidy step beside the memory: who owns the step, the
/// snapshot of loose files taken at the install, and the undo logs of tidy runs.
fn is_tidy_sidecar(name: &str) -> bool {
    name == "order-owner.json" || name == "loose-snapshot.json" || crate::tidy::is_undo_log_name(name)
}

/// The state files THOR writes beside the memory, by name. An uninstall that
/// deletes the memory removes exactly these, the files named after the memory
/// file and the tidy step's files; the safety copies (`backup-repo`), the
/// personal library and every other file of the person's stay.
const THOR_SIDECAR_FILES: &[&str] = &[
    "absent-guard-blocked.json",
    "absent-guard-command-blocked.json",
    "absent-guard-stale.json",
    "backup-state.json",
    "capture-owed.json",
    "changelog-flow-asked.json",
    "changelog-flow.json",
    "compact-handback.json",
    "copy-eval.json",
    "copy-telemetry.jsonl",
    "crowding-debt-state.json",
    "debt-holders.json",
    "decay-notice.json",
    "decay-notice.stamp",
    "delivery-write-failures.json",
    "eval-ask-cache.json",
    "eval-command-names.txt",
    "eval-debt-state.json",
    "eval-pass-worker.json",
    "eval-rot-cache.json",
    "eval-routine-written.json",
    "eval-turn-marks.json",
    "evaluation-said-cursors.json",
    "evaluation-sessions.json",
    "guard-capture-mode.json",
    "guard-capture-rulebook.json",
    "guard-judge-config.json",
    "guard-response-rulebook.json",
    "guard-response-rulebook.json.off",
    "hook-panics.json",
    "ignored-rules-told.json",
    "info-notice-log.json",
    "install-choices.json",
    "leftover-scripts.json",
    "length-reminder-sessions.json",
    "matcher-tried.json",
    "mode-files-installer.json",
    "mode-files-pending.json",
    "mode-files-seen.json",
    "next-turn-notes.json",
    "reply-breach-notes.json",
    "pins-handed.json",
    "instruction-files-seen.json",
    "no-project-ask-mode.json",
    "order-waiting.json",
    "owner-prompts.jsonl",
    "real-calls-cursor.json",
    "real-calls.jsonl",
    "real-replies.jsonl",
    "session-last-seen.json",
    "session-watermark.json",
    "stale-guard-blocked.json",
    "stale-guard-held.json",
    "stale-guard-mode.json",
    "stop-budget-skips.json",
    "sweep-state.json",
    "sync-ship-state.json",
    "sync-ship-target.json",
    "thor-bug-candidates.json",
    "thor-change-done.json",
    "thor-change-listed.json",
    "thor-copy.json",
    "teeth-asked.json",
    "thor-backup.lock",
    "thor-maintainer-project.json",
    "thor-mode.json",
    "tool-server-builds.json",
    "transcript-cursors.json",
    "tools-overview-cache.json",
    "turn-violations.json",
    "unpin-owner-go.json",
    "volume-log.jsonl",
    "work-folders.json",
];

/// Whether `name` is one of the state files THOR writes beside the memory, or a lock file of one
/// (`<state file>.lock`, taken while a state file is updated), or a damaged copy set aside
/// (`<state file>.corrupt`).
fn is_thor_state_file(name: &str) -> bool {
    let own_name = name.strip_suffix(".corrupt").unwrap_or(name);
    let unlocked = own_name.strip_suffix(".lock").unwrap_or(own_name);
    [own_name, unlocked].into_iter().any(|file| {
        THOR_SIDECAR_FILES.iter().any(|f| f.eq_ignore_ascii_case(file))
            || is_tidy_sidecar(file)
            // The meaning index, with its companions, the per-memory turn-violation rules and the
            // per-project progress of a started evaluation read.
            || file.starts_with("thor2-vectors.db")
            || (file.starts_with("turn-violation-rules.") && file.ends_with(".json"))
            || (file.starts_with("evaluation-said-progress-") && file.ends_with(".json"))
    })
}

/// THOR's own sub-folders beside the memory: the code index, the saved copies
/// of the /thor-eval command, the counts of what each conversation was shown, the snapshots of the instruction files a session saw,
/// and the git helper folder (only when it really is THOR's).
fn is_thor_sidecar(path: &Path, name: &str) -> bool {
    if is_thor_state_file(name) {
        return path.is_file();
    }
    match name {
        "codeindex" | "eval-routine-backups" | "shown-counts" | "instruction-files-seen" => path.is_dir(),
        "githooks" => path.is_dir() && crate::githooks::is_thor_made_hooks_dir(&path.display().to_string()),
        _ => false,
    }
}

/// What THOR wrote beside the memory: files named after the memory file, the tidy
/// step's files and THOR's own state. The folder's own name decides nothing: the
/// memory can sit next to the person's own files and THOR's programs.
fn memory_entries(db: &Path) -> Vec<PathBuf> {
    let Some(dir) = db.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let stem = db
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            name.starts_with(&stem) || is_tidy_sidecar(&name) || is_thor_sidecar(p, &name)
        })
        .collect()
}

/// Phase 2. Refuses (nothing changed) while a THOR program is running or
/// while THOR's entries are still in Claude Code's settings.
pub fn phase_two(
    targets: &Targets,
    bin_dir: &Path,
    delete_memory: bool,
    processes: &dyn RunningPrograms,
) -> anyhow::Result<PhaseTwoReport> {
    let running = processes.running_in(bin_dir);
    anyhow::ensure!(
        running.is_empty(),
        "NOTHING WAS CHANGED: THOR is still running ({}). Close Claude Code completely and open it again, then finish removing THOR.",
        running.join(", ")
    );
    anyhow::ensure!(
        thor_hooks_in(&targets.settings)? == 0,
        "NOTHING WAS CHANGED: THOR is still connected to Claude Code. Run the first removal step (install --uninstall --db <memory>) before this one."
    );

    let mut report = PhaseTwoReport { program_folder: bin_dir.to_path_buf(), ..Default::default() };
    for file in [&targets.settings, &targets.claude_json] {
        let ext = file.extension().and_then(|e| e.to_str()).map(|e| format!("{e}.bak")).unwrap_or_else(|| "bak".to_string());
        let backup = file.with_extension(ext);
        if backup.exists() {
            match std::fs::remove_file(&backup) {
                Ok(()) => report.backup_copies_removed.push(backup),
                Err(e) => report
                    .problems
                    .push(format!("{} could not be removed ({e})", backup.display())),
            }
        }
    }
    if delete_memory {
        for path in memory_entries(&targets.db) {
            let gone = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            report.record_deletion(&path, gone);
        }
    } else if let Some(dir) = targets.db.parent() {
        // The memory stays, but who owns the tidy step is a note about a session
        // that is over: only that file goes.
        let owner_file = dir.join("order-owner.json");
        for file in [serve::store_dir::lock_path_of(&owner_file), owner_file] {
            if file.exists() {
                if let Err(e) = std::fs::remove_file(&file) {
                    report.problems.push(format!("{} could not be removed ({e})", file.display()));
                }
            }
        }
        report.memory_kept = Some(dir.to_path_buf());
    }
    Ok(report)
}
