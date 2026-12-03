//! Real git in a test, cut off from the machine it runs on: its own global
//! configuration (a committer, no signing, no hooks folder, a fixed first
//! branch) and no system configuration. Without this the owner's global
//! `core.hooksPath`, signing or URL rewrites would run inside every fixture
//! repository.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

/// Point `command` at the isolated git configuration. Only the environment of
/// the command changes; the process's own environment is left alone.
pub fn apply(command: &mut Command) {
    let folder = sandbox_folder();
    command.env("GIT_CONFIG_GLOBAL", folder.join("gitconfig")).env("GIT_CONFIG_NOSYSTEM", "1");
}

/// A `git` command with the isolated configuration.
pub fn command() -> Command {
    let mut command = Command::new("git");
    apply(&mut command);
    command
}

/// Run `git -C <dir> <args>` and return everything it printed, whatever its exit status.
pub fn output(dir: &Path, args: &[&str]) -> Output {
    command().arg("-C").arg(dir).args(args).output().expect("git must be on PATH")
}

/// Run `git -C <dir> <args>` and return its trimmed stdout; a failing git panics with its stderr.
pub fn run(dir: &Path, args: &[&str]) -> String {
    let out = output(dir, args);
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// `git init` in `dir`, which must already exist.
pub fn init(dir: &Path) {
    run(dir, &["init", "-q"]);
}

/// Write the isolated settings into the repository's own configuration, so a
/// program under test that runs git there without this sandbox's environment
/// (production code does) still meets no hooks, no signing and a known committer.
pub fn isolate(dir: &Path) {
    let hooks = sandbox_folder().join("no-hooks");
    run(dir, &["config", "core.hooksPath", &slashes(&hooks)]);
    run(dir, &["config", "commit.gpgsign", "false"]);
    run(dir, &["config", "user.name", "test"]);
    run(dir, &["config", "user.email", "test@example.invalid"]);
}

/// A path with forward slashes, the spelling a git configuration file accepts on every system.
fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The folder that holds the isolated configuration and its empty hooks folder:
/// beside the running test program (inside the build folder, so a clean build
/// removes it), one per test program.
fn sandbox_folder() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let program = std::env::current_exe().expect("the path of the test program");
        let stem = program.file_stem().expect("a test program has a name").to_string_lossy().into_owned();
        let folder = program.parent().expect("a test program has a folder").join(format!("git-sandbox-{stem}"));
        let hooks = folder.join("no-hooks");
        std::fs::create_dir_all(&hooks).expect("create the git sandbox folder");
        let config = format!(
            "[user]\n\tname = test\n\temail = test@example.invalid\n[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n[core]\n\thooksPath = {}\n",
            slashes(&hooks)
        );
        std::fs::write(folder.join("gitconfig"), config).expect("write the git sandbox configuration");
        folder
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sandbox_sets_a_committer_no_signing_and_an_empty_hooks_folder() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        assert_eq!(run(dir.path(), &["config", "user.email"]), "test@example.invalid");
        assert_eq!(run(dir.path(), &["config", "commit.gpgsign"]), "false");
        assert_eq!(run(dir.path(), &["symbolic-ref", "--short", "HEAD"]), "main");
        let hooks = run(dir.path(), &["config", "core.hooksPath"]);
        assert!(std::fs::read_dir(hooks).unwrap().next().is_none(), "the hooks folder must stay empty");
    }
}
