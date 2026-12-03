use super::*;
use std::fs;
use thor_core::test_support::git;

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
        git::init(dir.path());
        git::isolate(dir.path());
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
        git::run(self.dir.path(), &["add", "-A"]);
        git::run(self.dir.path(), &["commit", "--quiet", "-m", message]);
        git::run(self.dir.path(), &["rev-parse", "HEAD"])
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
}
