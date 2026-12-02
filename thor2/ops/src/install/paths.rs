use super::*;

/// THOR's installer, as the actor its own writes carry - the only writer the
/// store lets touch a project record (`model::store::fence`).
pub(crate) fn installer() -> SystemActor {
    SystemActor::new(INSTALLER_ACTOR)
}

/// The per-user directory this installer puts a store in when it was not told
/// where to put one: `LOCALAPPDATA` / `XDG_DATA_HOME` / `HOME/.local/share`,
/// then `thor2`. Same resolution order as `serve::semantic_paths`, so a
/// machine ends up with one THOR directory rather than one per component.
///
/// Deliberately NOT next to the binaries. A store beside a `cargo build`
/// output lives in `target/`, and `cargo clean` is a command people run
/// without thinking twice about it - which would take the memory with it.
pub fn default_data_dir() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .ok()
        .or_else(|| std::env::var("HOME").ok().map(|h| Path::new(&h).join(".local").join("share")))?;
    Some(base.join("thor2"))
}

/// Claude Code's per-user settings file, where its `hooks` and `permissions`
/// live: `~/.claude/settings.json`.
///
/// WHY DEFAULTING THIS IS NOT THE "never guess a file I write to" violation it
/// looks like. That rule exists so this tool never rewrites the WRONG file.
/// This is not a guess: it is the single documented per-user location, the
/// same on every machine Claude Code runs on, and `install_hooks` only ever
/// appends to it and writes a `.bak` first. Requiring a newcomer to type a
/// path they have never needed to know was the actual reported blocker; a
/// well-known default that is printed before it is used removes it without
/// giving up the safety, which is the backup and the append-only writer, not
/// the absence of a default.
///
/// WHEN `CLAUDE_CONFIG_DIR` IS SET, Claude Code keeps it there instead:
/// `<that folder>/settings.json`; hooks written into `~/.claude` would sit in a file
/// Claude Code never reads. The rule is `serve::claude_dirs`, the one place
/// that knows where Claude Code keeps its files.
pub fn default_settings_path() -> Option<PathBuf> {
    serve::claude_dirs::settings_file()
}

/// Claude Code's per-user MCP config: `~/.claude.json`. A tool server written
/// under its top-level `mcpServers` object is available in EVERY project, which
/// is what a global THOR install wants. `install_tool_server` preserves every
/// other key in that (large, stateful) file and backs it up first.
///
/// Defaulted for the same reason as `default_settings_path`, and it matters
/// more here: leaving the MCP target unset would give a newcomer a memory the agent
/// could READ but never WRITE to - a THOR that quietly does half its job. The
/// working default makes writing-back the normal outcome instead of the one
/// you had to know to ask for.
///
/// WHEN `CLAUDE_CONFIG_DIR` IS SET this file moves into that folder as well
/// (`<folder>/.claude.json`), exactly as Claude Code's own documentation says; it
/// otherwise sits in the home folder, NOT inside `~/.claude`.
pub fn default_user_mcp_path() -> Option<PathBuf> {
    serve::claude_dirs::state_file()
}
