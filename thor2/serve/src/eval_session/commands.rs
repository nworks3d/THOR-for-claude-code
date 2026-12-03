use super::*;

/// The evaluation routine's command name as `install` seeds it
/// (`~/.claude/commands/thor-eval.md`).
pub const EVAL_COMMAND_NAME: &str = "thor-eval";

/// Every built-in name of the routine: the seeded one, and the name the
/// owner's own routine uses (`/t-eval`). Typing either one, or opening either
/// as a skill, is the same signal.
pub const EVAL_COMMAND_NAMES: &[&str] = &[EVAL_COMMAND_NAME, "t-eval"];

/// Where an owner who keeps the routine under yet another name lists that
/// name, one per line (a leading `/` is fine), beside the store - so opening
/// it under that name starts an evaluation too. Optional.
pub fn extra_names_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "eval-command-names.txt")
}

/// Every name that opens the evaluation routine on this machine:
/// `EVAL_COMMAND_NAMES`, plus whatever `extra_names_path` lists.
pub fn command_names(db: &Path) -> Vec<String> {
    let extra = std::fs::read_to_string(extra_names_path(db)).unwrap_or_default();
    let mut names: Vec<String> = EVAL_COMMAND_NAMES.iter().map(|n| n.to_string()).collect();
    for name in extra.lines().map(|l| l.trim().trim_start_matches('/').to_string()).filter(|l| !l.is_empty()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The retired handover sidecar (see this module's doc comment). Named only
/// so it can be deleted.
pub fn retired_handover_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "evaluation-sessions.json")
}

/// Delete the handover sidecar an older build left beside the memory, when it
/// is still there. It stays so that a store written by that build is cleaned
/// up the first time it is used. Called at every Stop; never reads the file.
/// A failure is ignored: nothing reads the file, so a copy that survives
/// changes nothing.
pub fn retire_handover_sidecar(db: &Path) {
    let path = retired_handover_path(db);
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
}

/// The bare command name at the end of a skill or command reference:
/// `/thor-eval`, `user:thor-eval` and `thor-eval` all read `thor-eval`.
pub(crate) fn command_name(raw: &str) -> &str {
    let raw = raw.trim().trim_start_matches('/');
    raw.rsplit(':').next().unwrap_or(raw)
}

pub(crate) fn is_eval_command(raw: &str, names: &[String]) -> bool {
    let name = command_name(raw);
    names.iter().any(|n| n == name)
}

/// Whether a prompt the owner typed runs the evaluation command: its first
/// word is the command itself, or Claude Code's own expansion of it names it.
/// Never a mere mention further along - "and end with /thor-eval" at the end
/// of a task is a plan for later, not the start of an evaluation.
pub fn prompt_starts_evaluation(prompt: &str, names: &[String]) -> bool {
    let first = prompt.split_whitespace().next().unwrap_or("");
    if first.starts_with('/') && is_eval_command(first, names) {
        return true;
    }
    names.iter().any(|name| prompt.contains(&format!("<command-name>/{name}</command-name>")))
}

/// Whether a tool call opens the evaluation routine: the `Skill` tool naming
/// it, or the older `SlashCommand` tool running it.
pub fn call_starts_evaluation(tool_name: &str, tool_input: Option<&serde_json::Value>, names: &[String]) -> bool {
    let field = match tool_name {
        "Skill" => "skill",
        "SlashCommand" => "command",
        _ => return false,
    };
    tool_input
        .and_then(|input| input.get(field))
        .and_then(|v| v.as_str())
        .and_then(|v| v.split_whitespace().next())
        .is_some_and(|v| is_eval_command(v, names))
}
