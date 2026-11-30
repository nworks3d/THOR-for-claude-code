//! Where Claude Code keeps its files, in ONE place.
//!
//! Claude Code keeps its settings (`settings.json`), its commands folder and its
//! transcripts (`projects`) in a "config folder", and its state file
//! (`.claude.json`) in that folder too when one was chosen, else in the home
//! folder next to `.claude`, not inside it. The config folder is
//! `CLAUDE_CONFIG_DIR` when a person set it (and it is not empty), else
//! `<home>/.claude`.
//!
//! The installer, `serve plan`, the inventory, `/thor-eval` and the uninstall all
//! ask here instead of assuming `~/.claude`: on a machine with the variable set,
//! hooks written into `~/.claude` would sit in a file Claude Code never reads,
//! installed, healthy by every check, and silent.
//!
//! Every function comes in two shapes. `..._from(config_dir, home)` is pure: the two
//! environment values are handed in, so a test says what they hold and never
//! changes the environment of a process that other tests share. The short wrapper
//! without `_from` reads the real environment: `CLAUDE_CONFIG_DIR`, and the home
//! folder as everywhere else in THOR, `USERPROFILE` and then `HOME`. A value that
//! is set but empty counts as not set.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// The home folder out of the two variables that can hold it: `userprofile` first, then `home`;
/// a variable that is set but empty counts as not set.
pub fn home_from(userprofile: Option<&OsStr>, home: Option<&OsStr>) -> Option<OsString> {
    [userprofile, home].into_iter().flatten().find(|value| !value.is_empty()).map(OsStr::to_os_string)
}

/// The home folder from the environment: `USERPROFILE`, then `HOME`. The one place THOR reads
/// the home folder.
pub fn home_from_env() -> Option<OsString> {
    home_from(std::env::var_os("USERPROFILE").as_deref(), std::env::var_os("HOME").as_deref())
}

/// `home_from_env` as a path.
pub fn home_dir() -> Option<PathBuf> {
    home_from_env().map(PathBuf::from)
}

/// `CLAUDE_CONFIG_DIR` from the environment, when it is set and not empty.
pub fn config_dir_var() -> Option<OsString> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty())
}

/// Claude Code's config folder: `config_dir` when it is set and not empty, else
/// `<home>/.claude`. `None` when neither is known.
pub fn config_dir_from(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    match config_dir.filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => home.filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join(".claude")),
    }
}

/// `config_dir_from`, from the environment.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(config_dir_var().as_deref(), home_from_env().as_deref())
}

/// Claude Code's state file: `<config folder>/.claude.json` when a folder was chosen
/// (`config_dir` set and not empty), else `<home>/.claude.json` - next to `.claude`,
/// not inside it. It holds the user-level tool servers and the plan.
pub fn state_file_from(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    match config_dir.filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir).join(".claude.json")),
        None => home.filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join(".claude.json")),
    }
}

/// `state_file_from`, from the environment.
pub fn state_file() -> Option<PathBuf> {
    state_file_from(config_dir_var().as_deref(), home_from_env().as_deref())
}

/// Claude Code's per-user settings file, where its hooks live: `<config folder>/settings.json`.
pub fn settings_file_from(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    config_dir_from(config_dir, home).map(|dir| dir.join("settings.json"))
}

/// `settings_file_from`, from the environment.
pub fn settings_file() -> Option<PathBuf> {
    settings_file_from(config_dir_var().as_deref(), home_from_env().as_deref())
}

/// Where Claude Code keeps its transcripts: `<config folder>/projects`.
pub fn projects_dir_from(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    config_dir_from(config_dir, home).map(|dir| dir.join("projects"))
}

/// `projects_dir_from`, from the environment.
pub fn projects_dir() -> Option<PathBuf> {
    projects_dir_from(config_dir_var().as_deref(), home_from_env().as_deref())
}

/// The owner's end-of-session routine, usable as `/thor-eval`:
/// `<config folder>/commands/thor-eval.md`.
pub fn eval_command_file_from(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    config_dir_from(config_dir, home).map(|dir| dir.join("commands").join("thor-eval.md"))
}

/// `eval_command_file_from`, from the environment.
pub fn eval_command_file() -> Option<PathBuf> {
    eval_command_file_from(config_dir_var().as_deref(), home_from_env().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(text: &str) -> Option<&OsStr> {
        Some(OsStr::new(text))
    }

    /// Where Claude Code keeps its files depends on `CLAUDE_CONFIG_DIR`.
    #[test]
    fn claude_codes_files_follow_claude_config_dir_and_otherwise_sit_in_the_home_folder() {
        let home = os("/home/ann");
        // Not set, or set to nothing: the usual places.
        for unset in [None, os("")] {
            assert_eq!(config_dir_from(unset, home), Some(PathBuf::from("/home/ann/.claude")));
            assert_eq!(settings_file_from(unset, home), Some(PathBuf::from("/home/ann/.claude/settings.json")));
            assert_eq!(state_file_from(unset, home), Some(PathBuf::from("/home/ann/.claude.json")), "next to .claude, not inside it");
            assert_eq!(projects_dir_from(unset, home), Some(PathBuf::from("/home/ann/.claude/projects")));
            assert_eq!(eval_command_file_from(unset, home), Some(PathBuf::from("/home/ann/.claude/commands/thor-eval.md")));
        }
        // Set: everything moves into that folder, and the state file keeps its leading dot.
        let set = os("/data/claude-config");
        assert_eq!(config_dir_from(set, home), Some(PathBuf::from("/data/claude-config")));
        assert_eq!(settings_file_from(set, home), Some(PathBuf::from("/data/claude-config/settings.json")));
        assert_eq!(state_file_from(set, home), Some(PathBuf::from("/data/claude-config/.claude.json")));
        assert_eq!(projects_dir_from(set, home), Some(PathBuf::from("/data/claude-config/projects")));
        assert_eq!(eval_command_file_from(set, home), Some(PathBuf::from("/data/claude-config/commands/thor-eval.md")));
    }

    #[test]
    fn the_home_folder_is_the_first_variable_that_holds_something() {
        assert_eq!(home_from(os("C:/Users/ann"), os("/home/ann")), Some(OsString::from("C:/Users/ann")));
        assert_eq!(home_from(os(""), os("/home/ann")), Some(OsString::from("/home/ann")), "an empty USERPROFILE is not set");
        assert_eq!(home_from(None, os("/home/ann")), Some(OsString::from("/home/ann")));
        assert_eq!(home_from(os(""), os("")), None);
        assert_eq!(home_from(None, None), None);
    }

    #[test]
    fn a_set_folder_needs_no_home_and_an_unset_one_needs_it() {
        let set = os("/data/claude-config");
        assert_eq!(settings_file_from(set, None), Some(PathBuf::from("/data/claude-config/settings.json")));
        assert_eq!(state_file_from(set, None), Some(PathBuf::from("/data/claude-config/.claude.json")));
        assert_eq!(config_dir_from(None, None), None);
        assert_eq!(settings_file_from(None, None), None);
        assert_eq!(state_file_from(None, None), None);
        // An empty home folder is no home folder: nothing is built from "".
        assert_eq!(config_dir_from(None, os("")), None);
        assert_eq!(state_file_from(os(""), os("")), None);
    }
}
