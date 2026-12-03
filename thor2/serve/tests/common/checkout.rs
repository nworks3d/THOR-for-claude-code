//! A working folder that resolves to a project.

use std::path::{Path, PathBuf};

/// `root/project`, a folder whose own marker file names `project`.
pub fn marker_checkout(root: &Path, project: &str) -> PathBuf {
    let dir = root.join(project);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".thor-project"), format!("{project}\n")).unwrap();
    dir
}
