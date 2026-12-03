//! The Rust source files of a folder, for the tests that read the code itself.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// The crates of the workspace, by folder name.
pub const WORKSPACE_CRATES: [&str; 8] = ["core", "intent", "model", "serve", "codeindex", "library", "mcp", "ops"];

/// Every `.rs` file under `dir`, nested folders included (a `target` folder is skipped), in a stable order.
pub fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect(dir, &mut found);
    found.sort();
    found
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == "target") {
            continue;
        }
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}
