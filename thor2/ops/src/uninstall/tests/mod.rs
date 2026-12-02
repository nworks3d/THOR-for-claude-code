use super::*;
use serde_json::json;
use std::cell::{Cell, RefCell};

mod phase_one;
mod phase_two;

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
