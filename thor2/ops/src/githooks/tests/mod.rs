use super::*;

use std::path::PathBuf;
use std::process::{Command, Output};

mod dispatchers;
mod media_gate;
mod repository_hooks;

const EXE: &str = "C:/fake/codeindex.exe";

const ROOT: &str = "C:/fake/codeindex";

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// What a command wrote to stderr: where a refusal explains itself.
fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

/// A throwaway git repository wired to the generated dispatchers, the way
/// the installer wires a real one. The machine's own git configuration,
/// global ignore file and home folder are kept out of the way, so a result
/// does not depend on whose computer runs the test.
struct GateRepo {
    root: tempfile::TempDir,
}

impl GateRepo {
    fn new() -> Self {
        let me = Self { root: tempfile::tempdir().unwrap() };
        fs::create_dir_all(me.home()).unwrap();
        fs::write(me.home().join("gitconfig"), "").unwrap();
        fs::write(me.home().join("ignore"), "").unwrap();
        install_git_hooks(&me.hooks(), EXE, ROOT).unwrap();
        fs::create_dir_all(me.repo()).unwrap();
        me.git_ok(&["init", "--quiet"]);
        me.git_ok(&["config", "core.hooksPath", &slashes(&me.hooks())]);
        me.git_ok(&["config", "core.excludesFile", &slashes(&me.home().join("ignore"))]);
        me.git_ok(&["config", "core.autocrlf", "false"]);
        me.git_ok(&["config", "commit.gpgsign", "false"]);
        me.git_ok(&["config", "user.email", "gate-test@example.invalid"]);
        me.git_ok(&["config", "user.name", "media gate test"]);
        me
    }

    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    fn hooks(&self) -> PathBuf {
        self.root.path().join("hooks")
    }

    fn repo(&self) -> PathBuf {
        self.root.path().join("repo")
    }

    fn git(&self, args: &[&str]) -> Output {
        Command::new("git")
            .current_dir(self.repo())
            .args(args)
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("XDG_CONFIG_HOME", self.home())
            .env("GIT_CONFIG_GLOBAL", self.home().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .output()
            .expect("git must be on PATH")
    }

    fn git_ok(&self, args: &[&str]) {
        let out = self.git(args);
        assert!(out.status.success(), "git {args:?} failed: {}", stderr_of(&out));
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.repo().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Stage everything, the way `git add -A` or `git add .` does.
    fn stage_all(&self) {
        self.git_ok(&["add", "-A"]);
    }

    fn commit(&self, message: &str) -> Output {
        self.git(&["commit", "--quiet", "-m", message])
    }

    fn set(&self, key: &str, value: &str) {
        self.git_ok(&["config", key, value]);
    }

    fn has_commit(&self) -> bool {
        self.git(&["rev-parse", "-q", "--verify", "HEAD"]).status.success()
    }

    /// Put a hook of the repository's own in `.git/hooks/pre-commit`.
    fn own_pre_commit(&self, body: &str) {
        write_hook(&self.repo().join(".git").join("hooks").join("pre-commit"), body);
    }
}

/// Write a hook script at `hook`, executable where that matters.
fn write_hook(hook: &Path, body: &str) {
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(hook, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn assert_refused(out: &Output) {
    assert!(!out.status.success(), "the commit should have been refused");
    assert!(
        !stderr_of(out).contains("no-verify"),
        "the refusal must not teach how to skip the check: {}",
        stderr_of(out)
    );
}
