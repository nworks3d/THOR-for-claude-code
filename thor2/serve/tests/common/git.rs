//! One git command in the sandbox: its own global configuration, no shared hooks.
//! Every test program that declares this file uses a part of it.
#![allow(dead_code)]

use std::path::Path;

/// Run `git -C <dir> <args>` and return its trimmed stdout; a failing git panics with its stderr.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    crate::common::apply_sandbox(&mut command);
    let out = command.arg("-C").arg(dir).args(args).output().expect("git must be on PATH");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A real checkout `root/name` on `main` holding `file` with `content`, committed with `message`.
pub fn committed_checkout(root: &Path, name: &str, file: &str, content: &str, message: &str) -> std::path::PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join(file), content).unwrap();
    git(&dir, &["add", file]);
    git(&dir, &["commit", "-q", "-m", message]);
    dir
}
