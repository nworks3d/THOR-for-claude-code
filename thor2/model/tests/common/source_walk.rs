//! The Rust sources of the workspace's crates, for the tests that grep them.
//! Each test program that declares this file uses part of it.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// The workspace folder: the parent of `model/`.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("model/ has a parent directory (the workspace root)").to_path_buf()
}

/// The crate folders named in the `members` list of the workspace's `Cargo.toml`.
pub fn workspace_members() -> Vec<String> {
    let manifest = std::fs::read_to_string(workspace_root().join("Cargo.toml")).expect("the workspace Cargo.toml is readable");
    let list = manifest
        .split("members")
        .nth(1)
        .and_then(|rest| rest.split('[').nth(1))
        .and_then(|rest| rest.split(']').next())
        .expect("the workspace Cargo.toml has a members list");
    let members: Vec<String> = list.split('"').skip(1).step_by(2).map(str::to_string).collect();
    assert!(!members.is_empty(), "the members list of the workspace Cargo.toml is empty");
    members
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every `.rs` file under `<crate>/src` of each named crate. A crate that
/// holds none (a renamed or missing folder) fails the test instead of
/// dropping out of the scan.
pub fn sources_of(crates: &[String]) -> Vec<PathBuf> {
    let root = workspace_root();
    let mut all = Vec::new();
    for name in crates {
        let mut files = Vec::new();
        collect_rs_files(&root.join(name).join("src"), &mut files);
        assert!(!files.is_empty(), "expected to find Rust sources under {name}/src in {}", root.display());
        all.extend(files);
    }
    all
}

/// The text of `file`, with its path in a panic message when it cannot be read.
pub fn read(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{} is unreadable: {e}", file.display()))
}
