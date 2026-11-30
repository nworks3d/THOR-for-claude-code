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
use crate::install::{backup_once, command_words, flatten_word};
use serde_json::Value;
use serve::missing_programs::hook_command_line;
use std::path::{Path, PathBuf};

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
    /// The files THOR's install touched, found where Claude Code keeps them (4.8,
    /// `serve::claude_dirs`): in the folder `config_dir` names when it is set and not
    /// empty, else under `home`. `settings` and `claude_json` are the files a person
    /// named by hand (`--settings`, `--mcp-json`); they win. `None` when a file is
    /// neither named nor findable (no home folder at all).
    ///
    /// Until 4.8 the uninstall was told the home folder's files, and on a machine
    /// with `CLAUDE_CONFIG_DIR` set it looked in `~/.claude` for hooks that the
    /// install had put elsewhere, found nothing to remove and said so.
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

fn git_command() -> std::process::Command {
    without_console_window(std::process::Command::new("git"))
}

#[cfg(windows)]
fn without_console_window(mut command: std::process::Command) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

#[cfg(not(windows))]
fn without_console_window(command: std::process::Command) -> std::process::Command {
    command
}

impl GitHooksPath for RealGit {
    fn current(&self) -> Option<String> {
        git_command()
            .args(["config", "--global", "--get", "core.hooksPath"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    }
    fn unset(&self) -> bool {
        git_command().args(["config", "--global", "--unset", "core.hooksPath"]).status().is_ok_and(|s| s.success())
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
}

impl PhaseOneReport {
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
        if self.nothing_to_remove() {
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
    let root: Value = serde_json::from_str(thor_core::json_config::strip_bom(&raw))
        .map_err(|e| anyhow::anyhow!("{} is not valid JSON ({e}) - refusing to touch it", path.display()))?;
    anyhow::ensure!(root.is_object(), "{} does not hold a JSON object at the top level - refusing to touch it", path.display());
    Ok(Some((raw, root)))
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
                // The path as written, never the flattened (lowercased) spelling used to compare.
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
    let Some((raw, mut root)) = read_json_object(settings)? else { return Ok(0) };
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
        return Ok(0);
    }
    let text = thor_core::json_config::with_bom(
        serde_json::to_string_pretty(&root)? + "\n",
        raw.starts_with(thor_core::json_config::BOM),
    );
    // The result must parse again before it replaces anything.
    serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&text))
        .map_err(|e| anyhow::anyhow!("the rewritten settings would not parse ({e}); nothing was changed"))?;
    backup_once(settings, &raw)?;
    crate::install::write_in_one_piece(settings, text)?;
    let after = std::fs::read_to_string(settings)?;
    if serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&after)).is_err() {
        crate::install::write_in_one_piece(settings, raw)?;
        anyhow::bail!("the settings file did not parse after the change; the original was put back");
    }
    Ok(removed)
}

/// Remove the `thor` entry of `mcpServers` when it is THOR's own program
/// (`mcp`). Another server, or a `thor` entry that runs something else, stays.
pub fn remove_thor_tool_server(claude_json: &Path) -> anyhow::Result<bool> {
    let Some((raw, mut root)) = read_json_object(claude_json)? else { return Ok(false) };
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
        return Ok(false);
    }
    root["mcpServers"].as_object_mut().expect("checked above").remove("thor");
    let text = thor_core::json_config::with_bom(
        serde_json::to_string_pretty(&root)? + "\n",
        raw.starts_with(thor_core::json_config::BOM),
    );
    serde_json::from_str::<Value>(thor_core::json_config::strip_bom(&text))?;
    backup_once(claude_json, &raw)?;
    crate::install::write_in_one_piece(claude_json, text)?;
    Ok(true)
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
        let ours = std::fs::read_to_string(path).map(|t| t.to_lowercase().contains("thor")).unwrap_or(false);
        if ours && std::fs::remove_file(path).is_ok() {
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
            use std::os::windows::process::CommandExt;
            let out = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath } | ForEach-Object { $_.ExecutablePath }",
                ])
                .creation_flags(0x0800_0000)
                .output();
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
    /// The folder of the programs, for the assistant to delete itself.
    pub program_folder: PathBuf,
}

impl PhaseTwoReport {
    pub fn plain_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for path in &self.backup_copies_removed {
            lines.push(format!("+ removed THOR's saved copy of a Claude Code settings file ({})", path.display()));
        }
        if !self.memory_deleted.is_empty() {
            // These are files and folders, not notes: say so, never a count of notes.
            lines.push(format!(
                "+ deleted your memory, as you asked: the memory file and the {} other file(s) and folder(s) THOR kept beside it",
                self.memory_deleted.len().saturating_sub(1)
            ));
            lines.push("= kept, if you have them: THOR's safety copies (backup-repo) and your personal library (library.db)".to_string());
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

/// The files that make up the memory and its sidecars. THOR's own data
/// folder (named `thor2`) is deleted entry by entry except `backup-repo`, the
/// person's safety copies, and the personal library (`library.db` and its
/// sidecars), which is the person's own everyday knowledge and not part of the
/// work memory; any other folder only loses the files named after the memory
/// file, THOR's tidy-step files and THOR's own state files and folders
/// (`THOR_SIDECAR_FILES`), never another file of the person's.
/// THOR's own files of the tidy step beside the memory: who owns the step, the
/// snapshot of loose files taken at the install, and the undo logs of tidy runs.
fn is_tidy_sidecar(name: &str) -> bool {
    name == "order-owner.json" || name == "loose-snapshot.json" || crate::tidy::is_undo_log_name(name)
}

/// The state files THOR writes beside the memory, by name. In THOR's own data
/// folder (`thor2`) everything goes with the memory anyway; in a folder the
/// person named themselves, exactly these go and nothing else, so an
/// uninstall removes what THOR made and never another file of theirs.
const THOR_SIDECAR_FILES: &[&str] = &[
    ".copy-evals.json",
    ".stranded-captures.jsonl",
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
    "decay-notice.stamp",
    "eval-ask-cache.json",
    "eval-command-names.txt",
    "eval-debt-state.json",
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
    "info-notice-log.json",
    "install-choices.json",
    "leftover-scripts.json",
    "leftover-scripts.lock",
    "length-reminder-sessions.json",
    "matcher-tried.json",
    "mode-files-installer.json",
    "mode-files-pending.json",
    "mode-files-seen.json",
    "next-turn-notes.json",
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
    "thor-copy.json",
    "thor-mode.json",
    "tool-server-builds.json",
    "tools-overview-cache.json",
    "turn-violations.json",
    "unpin-owner-go.json",
    "volume-log.jsonl",
    "work-folders.json",
];

/// THOR's own sub-folders beside the memory: the code index, the saved copies
/// of the /thor-eval command, the counts of what each conversation was shown,
/// and the git helper folder (only when it really is THOR's).
fn is_thor_sidecar(path: &Path, name: &str) -> bool {
    // A state file that could not be parsed is kept beside it as `<name>.corrupt`.
    let own_name = name.strip_suffix(".corrupt").unwrap_or(name);
    if THOR_SIDECAR_FILES.iter().any(|f| f.eq_ignore_ascii_case(own_name)) {
        return path.is_file();
    }
    match name {
        "codeindex" | "eval-routine-backups" | "shown-counts" => path.is_dir(),
        "githooks" => path.is_dir() && crate::githooks::is_thor_made_hooks_dir(&path.display().to_string()),
        _ => false,
    }
}

fn memory_entries(db: &Path) -> Vec<PathBuf> {
    let Some(dir) = db.parent() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let own_folder = dir.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("thor2"));
    let stem = db.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if own_folder {
                name != "backup-repo" && !name.starts_with("library.db")
            } else {
                name.starts_with(&stem) || is_tidy_sidecar(&name) || is_thor_sidecar(p, &name)
            }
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
        if backup.exists() && std::fs::remove_file(&backup).is_ok() {
            report.backup_copies_removed.push(backup);
        }
    }
    if delete_memory {
        for path in memory_entries(&targets.db) {
            let gone = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            if gone.is_ok() {
                report.memory_deleted.push(path);
            }
        }
    } else if let Some(dir) = targets.db.parent() {
        // The memory stays, but who owns the tidy step is a note about a session
        // that is over: only that file goes.
        let _ = std::fs::remove_file(dir.join("order-owner.json"));
        report.memory_kept = Some(dir.to_path_buf());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    /// THE LIST FOLLOWS THE CODE. Every state file the programs declare by name (a constant whose
    /// name ends in `FILE`, holding a `.json`, `.jsonl`, `.lock` or `.stamp` name) is one the
    /// uninstall removes. The list is kept by hand, and it missed the owner's typed prompts and
    /// five more files (found 2026-11-29): a new state file now fails this test until it is added.
    #[test]
    fn every_state_file_the_code_declares_is_removed_by_the_uninstall() {
        fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for folder in ["src", "../serve/src", "../model/src", "../core/src", "../mcp/src"] {
            sources(&here.join(folder), &mut files);
        }
        let mut declared: Vec<(String, String)> = Vec::new();
        for file in &files {
            for line in std::fs::read_to_string(file).unwrap().lines() {
                let Some((head, value)) = line.split_once(": &str = \"") else { continue };
                let Some(name) = head.trim().rsplit(' ').next() else { continue };
                let Some(value) = value.split('"').next() else { continue };
                let state_file = [".json", ".jsonl", ".lock", ".stamp"].iter().any(|ext| value.ends_with(ext));
                if head.contains("const ") && name.ends_with("FILE") && state_file {
                    declared.push((name.to_string(), value.to_string()));
                }
            }
        }
        assert!(declared.len() > 20, "the walk found the declarations: {declared:?}");
        let missing: Vec<&(String, String)> =
            declared.iter().filter(|(_, value)| !THOR_SIDECAR_FILES.contains(&value.as_str()) && !is_tidy_sidecar(value)).collect();
        assert!(missing.is_empty(), "state files the uninstall would leave behind: {missing:?}");
    }

    use super::*;
    use serde_json::json;
    use std::cell::{Cell, RefCell};

    const DB: &str = "C:\\Users\\x\\AppData\\Local\\thor2\\thor.db";

    struct FakeGit {
        current: Option<String>,
        unset_called: Cell<bool>,
    }
    impl GitHooksPath for FakeGit {
        fn current(&self) -> Option<String> {
            self.current.clone()
        }
        fn unset(&self) -> bool {
            self.unset_called.set(true);
            true
        }
    }

    struct FakeProcesses(RefCell<Vec<String>>);
    impl RunningPrograms for FakeProcesses {
        fn running_in(&self, _: &Path) -> Vec<String> {
            self.0.borrow().clone()
        }
    }

    fn foreign_shell() -> Value {
        json!({"hooks": [{"type": "command", "command": "\"C:\\\\tools\\\\other.exe\" start"}]})
    }
    fn foreign_exec() -> Value {
        json!({"matcher": "Bash", "hooks": [{"type": "command", "command": "node", "args": ["guard.js", "hook"]}]})
    }
    fn shell_thor() -> Value {
        json!({"hooks": [{"type": "command", "command": format!("\"C:\\\\thor2\\\\serve.exe\" --db \"{DB}\" hook")}]})
    }
    fn exec_thor() -> Value {
        json!({"matcher": "*", "hooks": [{"type": "command", "command": "C:\\thor2\\serve.exe", "args": ["--db", DB, "hook"], "onFailure": "continue"}]})
    }
    fn backup_thor() -> Value {
        json!({"hooks": [{"type": "command", "command": "C:\\thor2\\backup.exe", "args": ["--db", DB, "--repo", "C:\\r"]}]})
    }
    fn mixed_group() -> Value {
        // One group holding a foreign hook and a THOR hook: only ours may go.
        json!({"hooks": [foreign_shell()["hooks"][0].clone(), shell_thor()["hooks"][0].clone()]})
    }

    fn targets(dir: &Path) -> Targets {
        Targets {
            settings: dir.join("settings.json"),
            claude_json: dir.join(".claude.json"),
            eval_command: Some(dir.join("thor-eval.md")),
            db: PathBuf::from(DB),
        }
    }

    /// 4.8: the uninstall finds Claude Code's files where Claude Code keeps them.
    #[test]
    fn the_uninstall_finds_claude_codes_files_in_the_config_folder_when_one_is_set() {
        use std::ffi::OsStr;
        let db = PathBuf::from("/data/thor.db");
        let home = Some(OsStr::new("/home/ann"));
        let usual = Targets::found(None, home, None, None, db.clone()).unwrap();
        assert_eq!(usual.settings, Path::new("/home/ann/.claude/settings.json"));
        assert_eq!(usual.claude_json, Path::new("/home/ann/.claude.json"));
        assert_eq!(usual.eval_command.as_deref(), Some(Path::new("/home/ann/.claude/commands/thor-eval.md")));
        let moved = Targets::found(Some(OsStr::new("/data/cfg")), home, None, None, db.clone()).unwrap();
        assert_eq!(moved.settings, Path::new("/data/cfg/settings.json"));
        assert_eq!(moved.claude_json, Path::new("/data/cfg/.claude.json"));
        assert_eq!(moved.eval_command.as_deref(), Some(Path::new("/data/cfg/commands/thor-eval.md")));
        // A file named by hand wins over both; no home folder and no config folder finds nothing.
        let named = Targets::found(Some(OsStr::new("/data/cfg")), home, Some(PathBuf::from("/x/s.json")), None, db.clone()).unwrap();
        assert_eq!(named.settings, Path::new("/x/s.json"));
        assert_eq!(named.claude_json, Path::new("/data/cfg/.claude.json"));
        assert!(Targets::found(None, None, None, None, db).is_none());
    }

    /// 4.8, end to end: THOR's hooks in a settings file that sits in a moved config folder are
    /// found and removed (the uninstall used to look in `~/.claude` and find nothing).
    #[test]
    fn hooks_in_a_moved_config_folder_are_found_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let t = Targets::found(Some(dir.path().as_os_str()), None, None, None, PathBuf::from(DB)).unwrap();
        assert_eq!(t.settings, dir.path().join("settings.json"));
        write_settings(&t);
        let git = FakeGit { current: None, unset_called: Cell::new(false) };

        let report = phase_one(&t, &git).unwrap();

        assert_eq!(report.hooks_removed, 5, "{report:?}");
    }

    fn write_settings(t: &Targets) -> Value {
        let settings = json!({
            "theme": "dark",
            "hooks": {
                "SessionStart": [foreign_shell(), shell_thor(), backup_thor()],
                "PreToolUse": [foreign_exec(), exec_thor()],
                "UserPromptSubmit": [mixed_group()],
                "Stop": [shell_thor()]
            }
        });
        std::fs::write(&t.settings, serde_json::to_string_pretty(&settings).unwrap()).unwrap();
        settings
    }

    #[test]
    fn phase_one_removes_thors_hooks_in_both_forms_and_leaves_foreign_ones_identical() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        write_settings(&t);
        let git = FakeGit { current: None, unset_called: Cell::new(false) };

        let report = phase_one(&t, &git).unwrap();
        assert_eq!(report.hooks_removed, 5, "{report:?}");
        let now: Value = serde_json::from_str(&std::fs::read_to_string(&t.settings).unwrap()).unwrap();
        assert_eq!(now["theme"], json!("dark"));
        assert_eq!(now["hooks"]["SessionStart"], json!([foreign_shell()]));
        assert_eq!(now["hooks"]["PreToolUse"], json!([foreign_exec()]));
        assert_eq!(now["hooks"]["UserPromptSubmit"], json!([foreign_shell()]));
        assert_eq!(now["hooks"]["Stop"], json!([]), "a group that held only THOR goes");
        assert!(report.plain_lines().last().unwrap().contains("finish removing THOR"));
        assert!(dir.path().join("settings.json.bak").exists(), "the first backup is kept");

        // A second run is a no-op, byte for byte.
        let before = std::fs::read(&t.settings).unwrap();
        let again = phase_one(&t, &git).unwrap();
        assert_eq!(again.hooks_removed, 0);
        assert_eq!(std::fs::read(&t.settings).unwrap(), before);
    }

    #[test]
    fn phase_one_refuses_a_settings_file_that_does_not_parse_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        std::fs::write(&t.settings, "{ not json").unwrap();
        std::fs::write(&t.claude_json, json!({"mcpServers": {"thor": {"command": "C:\\thor2\\mcp.exe"}}}).to_string()).unwrap();
        let git = FakeGit { current: None, unset_called: Cell::new(false) };
        assert!(phase_one(&t, &git).is_err());
        assert_eq!(std::fs::read_to_string(&t.settings).unwrap(), "{ not json");
        assert!(std::fs::read_to_string(&t.claude_json).unwrap().contains("thor"), "the tool server was not touched either");
    }

    #[test]
    fn phase_one_removes_the_thor_server_only_and_the_eval_command() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        let other = json!({"type": "stdio", "command": "npx", "args": ["x"]});
        std::fs::write(
            &t.claude_json,
            json!({"userID": "u", "mcpServers": {"thor": {"type": "stdio", "command": "C:\\thor2\\mcp.exe", "args": []}, "other": other}}).to_string(),
        )
        .unwrap();
        std::fs::write(t.eval_command.as_ref().unwrap(), "# THOR evaluation\n").unwrap();
        let git = FakeGit { current: None, unset_called: Cell::new(false) };

        let report = phase_one(&t, &git).unwrap();
        assert!(report.tool_server_removed && report.eval_command_removed);
        let now: Value = serde_json::from_str(&std::fs::read_to_string(&t.claude_json).unwrap()).unwrap();
        assert_eq!(now["mcpServers"], json!({"other": other}));
        assert_eq!(now["userID"], json!("u"));
        assert!(!t.eval_command.as_ref().unwrap().exists());

        let again = phase_one(&t, &git).unwrap();
        assert!(!again.tool_server_removed && !again.eval_command_removed);
    }

    #[test]
    fn a_thor_entry_that_runs_another_program_is_left_in_the_tool_server_file() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        std::fs::write(&t.claude_json, json!({"mcpServers": {"thor": {"command": "C:\\mine\\my-server.exe"}}}).to_string()).unwrap();
        assert!(!remove_thor_tool_server(&t.claude_json).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn git_hooks_path_is_cleared_only_when_it_is_thors() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        let theirs = FakeGit { current: Some("C:/their/hooks".to_string()), unset_called: Cell::new(false) };
        let report = phase_one(&t, &theirs).unwrap();
        assert!(!theirs.unset_called.get(), "somebody else's folder is never unset");
        assert_eq!(report.git_hooks_path_left.as_deref(), Some("C:/their/hooks"));

        let ours = FakeGit { current: Some("C:/Users/x/AppData/Local/thor2/githooks".to_string()), unset_called: Cell::new(false) };
        let report = phase_one(&t, &ours).unwrap();
        assert!(ours.unset_called.get());
        assert!(report.git_hooks_path_cleared.is_some());
        assert!(hooks_path_is_thors(Some("C:\\Users\\x\\AppData\\Local\\thor2\\githooks\\"), Path::new(DB)));
        assert!(!hooks_path_is_thors(None, Path::new(DB)));
    }

    fn data_dir_with_memory(dir: &Path) -> Targets {
        let data = dir.join("thor2");
        std::fs::create_dir_all(data.join("backup-repo")).unwrap();
        std::fs::write(data.join("thor.db"), b"memory").unwrap();
        std::fs::write(data.join("thor.db-wal"), b"wal").unwrap();
        std::fs::write(data.join("work-folders.json"), b"{}").unwrap();
        std::fs::write(data.join("library.db"), b"recipes").unwrap();
        std::fs::write(data.join("order-owner.json"), b"{}").unwrap();
        std::fs::write(data.join("loose-snapshot.json"), b"[]").unwrap();
        std::fs::write(data.join("tidy-2026-11-19-1.json"), b"{}").unwrap();
        let t = Targets {
            settings: dir.join("settings.json"),
            claude_json: dir.join(".claude.json"),
            eval_command: None,
            db: data.join("thor.db"),
        };
        std::fs::write(&t.settings, "{}").unwrap();
        std::fs::write(dir.join("settings.json.bak"), "{}").unwrap();
        std::fs::write(dir.join(".claude.json.bak"), "{}").unwrap();
        t
    }

    #[test]
    fn phase_two_refuses_while_a_thor_program_runs_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let t = data_dir_with_memory(dir.path());
        let running = FakeProcesses(RefCell::new(vec!["mcp.exe".to_string()]));
        let err = phase_two(&t, dir.path(), true, &running).unwrap_err().to_string();
        assert!(err.contains("NOTHING WAS CHANGED") && err.contains("mcp.exe"), "{err}");
        assert!(t.db.exists() && dir.path().join("settings.json.bak").exists());
    }

    #[test]
    fn phase_two_keeps_the_memory_without_the_flag_and_removes_the_backup_copies() {
        let dir = tempfile::tempdir().unwrap();
        let t = data_dir_with_memory(dir.path());
        let none = FakeProcesses(RefCell::new(vec![]));
        let report = phase_two(&t, dir.path(), false, &none).unwrap();
        assert!(t.db.exists(), "the memory stays without --delete-memory");
        let data = t.db.parent().unwrap();
        assert!(!data.join("order-owner.json").exists(), "only the owner file of the tidy step goes when the memory stays");
        assert!(data.join("loose-snapshot.json").exists() && data.join("tidy-2026-11-19-1.json").exists());
        assert!(report.memory_deleted.is_empty() && report.memory_kept.is_some());
        assert_eq!(report.backup_copies_removed.len(), 2);
        assert!(!dir.path().join("settings.json.bak").exists() && !dir.path().join(".claude.json.bak").exists());
        let last = report.plain_lines().pop().unwrap();
        assert!(last.contains(&dir.path().display().to_string()) && last.contains("git, Python and the Visual C++ runtime stay"), "{last}");
    }

    #[test]
    fn phase_two_deletes_the_memory_and_sidecars_only_with_the_flag_but_keeps_the_safety_copies() {
        let dir = tempfile::tempdir().unwrap();
        let t = data_dir_with_memory(dir.path());
        let none = FakeProcesses(RefCell::new(vec![]));
        let report = phase_two(&t, dir.path(), true, &none).unwrap();
        assert_eq!(report.memory_deleted.len(), 6, "{report:?}");
        let data = t.db.parent().unwrap();
        assert!(!t.db.exists() && !data.join("thor.db-wal").exists() && !data.join("work-folders.json").exists());
        for side in ["order-owner.json", "loose-snapshot.json", "tidy-2026-11-19-1.json"] {
            assert!(!data.join(side).exists(), "{side} goes with the memory");
        }
        assert!(data.join("backup-repo").exists(), "the safety copies are never deleted by this");
        assert!(data.join("library.db").exists(), "the personal library is not the work memory and stays");
    }

    #[test]
    fn phase_two_deletes_the_tidy_sidecars_in_a_folder_not_named_thor2_too() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("elsewhere");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("thor.db"), b"memory").unwrap();
        std::fs::write(data.join("order-owner.json"), b"{}").unwrap();
        std::fs::write(data.join("loose-snapshot.json"), b"[]").unwrap();
        std::fs::write(data.join("tidy-2026-11-19-1.json"), b"{}").unwrap();
        std::fs::write(data.join("notes.txt"), b"mine").unwrap();
        std::fs::write(data.join("tidy-plan-for-friday.json"), b"mine too").unwrap();
        std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
        let t = Targets { settings: dir.path().join("settings.json"), claude_json: dir.path().join(".claude.json"), eval_command: None, db: data.join("thor.db") };
        let none = FakeProcesses(RefCell::new(vec![]));
        phase_two(&t, dir.path(), true, &none).unwrap();
        for gone in ["thor.db", "order-owner.json", "loose-snapshot.json", "tidy-2026-11-19-1.json"] {
            assert!(!data.join(gone).exists(), "{gone}");
        }
        assert!(data.join("notes.txt").exists(), "a folder that is not THOR's own keeps what is not THOR's");
        assert!(data.join("tidy-plan-for-friday.json").exists(), "only THOR's exact undo log name goes, not any tidy-*.json");
        assert!(crate::tidy::is_undo_log_name("tidy-2026-11-19-12.json") && crate::tidy::is_undo_log_name("tidy-2026-11-19-1.undone.json"));
        assert!(!crate::tidy::is_undo_log_name("tidy-plan.json") && !crate::tidy::is_undo_log_name("tidy-2026-11-19-x.json") && !crate::tidy::is_undo_log_name("tidy-26-11-19-1.json"));
    }

    /// A memory in a folder the person named leaves nothing of THOR's behind:
    /// its state files and folders go with it (they did not, and seven stayed),
    /// while another file of theirs, or a folder that only has THOR's name, stays.
    #[test]
    fn phase_two_deletes_thors_state_files_in_a_folder_not_named_thor2_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("elsewhere");
        std::fs::create_dir_all(data.join("codeindex")).unwrap();
        std::fs::create_dir_all(data.join("eval-routine-backups")).unwrap();
        std::fs::create_dir_all(data.join("githooks")).unwrap();
        std::fs::create_dir_all(data.join("mine")).unwrap();
        std::fs::write(data.join("githooks").join("post-commit"), "#!/bin/sh\necho theirs\n").unwrap();
        std::fs::write(data.join("new.db"), b"memory").unwrap();
        for file in ["eval-routine-written.json", "guard-response-rulebook.json", "thor-bug-candidates.json", "thor-mode.json", "work-folders.json"] {
            std::fs::write(data.join(file), b"{}").unwrap();
        }
        std::fs::write(data.join("notes.txt"), b"mine").unwrap();
        std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
        let t = Targets { settings: dir.path().join("settings.json"), claude_json: dir.path().join(".claude.json"), eval_command: None, db: data.join("new.db") };
        let none = FakeProcesses(RefCell::new(vec![]));
        phase_two(&t, dir.path(), true, &none).unwrap();
        for gone in ["new.db", "codeindex", "eval-routine-backups", "eval-routine-written.json", "guard-response-rulebook.json", "thor-bug-candidates.json", "thor-mode.json", "work-folders.json"] {
            assert!(!data.join(gone).exists(), "{gone} is THOR's and goes");
        }
        assert!(data.join("notes.txt").exists() && data.join("mine").exists(), "what is not THOR's stays");
        assert!(data.join("githooks").exists(), "a githooks folder that is not THOR's (no THOR header) stays");
    }

    /// git's hooks folder that THOR made for ANOTHER memory is THOR's too and is
    /// cleared; one somebody else made, or a missing one, never is.
    #[test]
    fn a_hooks_folder_thor_made_for_another_memory_is_recognised_and_nothing_else_is() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other").join("githooks");
        crate::githooks::install_git_hooks(&other, "codeindex", "index").unwrap();
        let theirs = dir.path().join("theirs");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("pre-commit"), "#!/bin/sh\necho theirs\n").unwrap();
        let db = dir.path().join("mine").join("thor.db");
        assert!(hooks_path_is_thors(Some(&other.display().to_string()), &db), "another memory's THOR folder");
        assert!(!hooks_path_is_thors(Some(&theirs.display().to_string()), &db), "somebody else's folder");
        assert!(!hooks_path_is_thors(Some(&dir.path().join("gone").display().to_string()), &db), "a folder that is not there");
        // A folder that has one THOR dispatcher but not all is not trusted.
        std::fs::remove_file(other.join("pre-push")).unwrap();
        assert!(!hooks_path_is_thors(Some(&other.display().to_string()), &db));
    }

    /// The commands folder goes with THOR's routine only when nothing else is in it.
    #[test]
    fn the_commands_folder_goes_only_when_thors_routine_was_all_it_held() {
        let dir = tempfile::tempdir().unwrap();
        let git = FakeGit { current: None, unset_called: Cell::new(false) };
        let mut t = targets(dir.path());
        std::fs::write(&t.settings, "{}").unwrap();
        let alone = dir.path().join("commands-alone");
        std::fs::create_dir_all(&alone).unwrap();
        std::fs::write(alone.join("thor-eval.md"), "# THOR evaluation\n").unwrap();
        t.eval_command = Some(alone.join("thor-eval.md"));
        let report = phase_one(&t, &git).unwrap();
        assert!(report.eval_command_removed && report.commands_folder_removed && !alone.exists(), "{report:?}");
        assert!(report.plain_lines().iter().any(|l| l.contains("empty commands folder")));

        let shared = dir.path().join("commands-shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("thor-eval.md"), "# THOR evaluation\n").unwrap();
        std::fs::write(shared.join("mine.md"), "my own command").unwrap();
        t.eval_command = Some(shared.join("thor-eval.md"));
        let report = phase_one(&t, &git).unwrap();
        assert!(report.eval_command_removed && !report.commands_folder_removed, "{report:?}");
        assert!(shared.join("mine.md").exists(), "somebody else's command stays with its folder");
    }

    /// The other memory is named as it was written, never in lower case.
    #[test]
    fn the_connected_memory_is_shown_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let written = "C:\\Users\\Someone\\AppData\\Local\\Thor2\\Thor.db";
        let hook = json!({"type": "command", "command": "C:\\thor2\\serve.exe", "args": ["--db", written, "hook"]});
        std::fs::write(&settings, json!({"hooks": {"Stop": [{"hooks": [hook]}]}}).to_string()).unwrap();
        assert_eq!(connected_memories(&settings).unwrap(), vec![written.to_string()]);
    }

    /// A settings file that starts with a byte order mark is read, the hooks are
    /// removed, and the mark is still there.
    #[test]
    fn a_byte_order_mark_is_read_and_kept_when_the_hooks_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let t = targets(dir.path());
        let settings = json!({"theme": "dark", "hooks": {"Stop": [shell_thor(), foreign_exec()]}});
        std::fs::write(&t.settings, format!("\u{feff}{}", serde_json::to_string_pretty(&settings).unwrap())).unwrap();
        let git = FakeGit { current: None, unset_called: Cell::new(false) };
        let report = phase_one(&t, &git).unwrap();
        assert_eq!(report.hooks_removed, 1);
        let bytes = std::fs::read(&t.settings).unwrap();
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let now: Value = serde_json::from_str(String::from_utf8(bytes).unwrap().trim_start_matches('\u{feff}')).unwrap();
        assert_eq!(now["hooks"]["Stop"], json!([foreign_exec()]));
        assert_eq!(now["theme"], json!("dark"));
    }

    #[test]
    fn phase_two_refuses_while_thors_hooks_are_still_in_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = data_dir_with_memory(dir.path());
        t.db = PathBuf::from(DB);
        write_settings(&t);
        let none = FakeProcesses(RefCell::new(vec![]));
        let err = phase_two(&t, dir.path(), false, &none).unwrap_err().to_string();
        assert!(err.contains("still connected"), "{err}");
    }
}
