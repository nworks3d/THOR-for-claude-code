//! Git run in a sandbox, never under the machine's own git configuration.

use crate::sandbox::Sandbox;
use std::path::Path;
use std::process::Output;

impl Sandbox {
    /// `git -C dir args`, in this sandbox's home folder.
    pub fn git(&self, dir: &Path, args: &[&str]) -> Output {
        self.command("git").arg("-C").arg(dir).args(args).output().expect("git must be on PATH")
    }

    /// `git -C dir args`, which must succeed; the text it printed.
    pub fn git_ok(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.git(dir, args);
        assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}
