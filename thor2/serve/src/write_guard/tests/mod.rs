use super::*;

mod file_tools_and_dotnet;
mod forms_and_replay;
mod trees_and_deletes;
mod globs_and_programs;
mod late_cases;
mod nesting;

fn guard() -> Protected {
    Protected::new(
        Some(Path::new("C:/data/store")),
        Some(Path::new("C:/tools/thor2/bin")),
        &[PathBuf::from("C:/Users/alex/.claude")],
    )
}

fn shell(command: &str) -> bool {
    let input = serde_json::json!({ "command": command });
    refusal(&guard(), "Bash", Some(&input), None).is_some()
}

fn shell_in(command: &str, cwd: &str) -> bool {
    let input = serde_json::json!({ "command": command });
    refusal(&guard(), "Bash", Some(&input), Some(cwd)).is_some()
}

/// A guard whose home variables are fixed, so the spelling tests read the same everywhere.
fn guard_with_variables() -> Protected {
    let mut g = Protected::new(
        Some(Path::new("C:/data/store")),
        Some(Path::new("C:/tools/thor2/bin")),
        &[PathBuf::from("C:/Users/alex/.claude"), PathBuf::from("C:/alt/claude")],
    );
    g.vars = [
        ("userprofile", "c:/users/alex"),
        ("home", "c:/users/alex"),
        ("homedrive", "c:"),
        ("homepath", "/users/alex"),
        ("localappdata", "c:/users/alex/appdata/local"),
        ("claude_config_dir", "c:/alt/claude"),
    ]
    .iter()
    .map(|(n, v)| (n.to_string(), v.to_string()))
    .collect();
    g
}

fn shell_as(g: &Protected, tool: &str, command: &str) -> bool {
    let input = serde_json::json!({ "command": command });
    refusal(g, tool, Some(&input), None).is_some()
}

fn locked() -> Protected {
    guard().and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"])
}

fn refused_in(g: &Protected, tool: &str, command: &str, cwd: Option<&str>) -> bool {
    refusal(g, tool, Some(&serde_json::json!({ "command": command })), cwd).is_some()
}
