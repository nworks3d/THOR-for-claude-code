use super::*;
use std::fs;
use std::process::Command;

mod build_and_refresh;
mod git_verdict;
mod provenance;
mod search;

/// A throwaway git repository under a tempdir, with a helper to commit
/// whatever is currently on disk. Never touches the real owner repos;
/// every fixture is created fresh here.
struct TestRepo {
    dir: tempfile::TempDir,
}

impl TestRepo {
    fn init() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .output()
                .expect("git must be on PATH for these tests");
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["init", "--quiet"]);
        run(&["config", "user.email", "test@example.invalid"]);
        run(&["config", "user.name", "codeindex tests"]);
        TestRepo { dir }
    }

    fn write(&self, rel_path: &str, content: &str) {
        let full = self.dir.path().join(rel_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full, content).unwrap();
    }

    fn write_bytes(&self, rel_path: &str, content: &[u8]) {
        let full = self.dir.path().join(rel_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full, content).unwrap();
    }

    fn remove(&self, rel_path: &str) {
        fs::remove_file(self.dir.path().join(rel_path)).unwrap();
    }

    fn commit(&self, message: &str) -> String {
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(self.dir.path())
                .args(args)
                .output()
                .expect("git must be on PATH for these tests");
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["add", "-A"]);
        run(&["commit", "--quiet", "-m", message]);
        let out = Command::new("git")
            .arg("-C")
            .arg(self.dir.path())
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
}
