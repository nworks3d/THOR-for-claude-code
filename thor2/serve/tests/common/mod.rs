//! What the integration tests of `serve` share: a sandbox home folder for every
//! program they start, so no result depends on the real home folder, the real
//! Claude Code files or the real git configuration of whoever runs the tests.
//!
//! This file holds only the sandbox. A test file adds the helper it needs by
//! declaring the sibling file: `#[path = "common/serve_bin.rs"] mod serve_bin;`
//! (the `serve` program), `hook.rs` (the runner of `serve hook`),
//! `write_payload.rs`, `bash_payload.rs`, `prompt_payload.rs`, `stop_payload.rs` (the hook
//! payload builders), `not_blocked.rs`, `git.rs` (a git command in the
//! sandbox) and `source_walk.rs` (the Rust files of a folder). One file per
//! helper, so a test file compiles only the helpers it uses.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Sets on `command` the variables a program reads to find the home folder, the
/// Claude Code files, the git configuration or the scheduled-task list pointed
/// at an empty folder inside the build's own temporary folder. A test that needs
/// one of them different sets it on the command after this.
pub fn apply_sandbox(command: &mut Command) {
    let home = sandbox_home();
    command
        .env("USERPROFILE", home)
        .env("HOME", home)
        .env("APPDATA", home.join("AppData").join("Roaming"))
        .env("LOCALAPPDATA", home.join("AppData").join("Local"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local").join("share"))
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("THOR_SCHTASKS_XML", home.join("no-scheduled-tasks.xml"));
    for inherited in ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_ENTRYPOINT", "THOR_COPY", "THOR_MACHINE_ID"] {
        command.env_remove(inherited);
    }
}

/// The sandbox home folder: empty, shared by every test of one test binary, and
/// never inside the real home folder. Its git configuration names a committer
/// and sets no hooks path, so a repository made in a test never runs the shared
/// hooks of the machine.
fn sandbox_home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("serve-test-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).expect("create the sandbox home folder");
        let gitconfig = "[user]\n\tname = test\n\temail = test@example.invalid\n[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n";
        std::fs::write(home.join("gitconfig"), gitconfig).expect("write the sandbox git configuration");
        home
    })
}
