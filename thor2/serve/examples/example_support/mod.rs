//! What the store-census examples share. An example includes it with
//! `#[path = "example_support/mod.rs"] mod example_support;` (a directory example, one level
//! down, with `#[path = "../example_support/mod.rs"]`). It lives in a directory without a
//! `main.rs`, so cargo does not build it as an example of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Print `message` and end the run with a non-zero exit code. An example that cannot measure
/// anything never prints an empty result that looks like a measurement.
pub fn die(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

/// Every directory under `checkouts` that resolves to a project, keyed by its project key (the
/// same resolution `ops::health::decay_line` uses). A directory that cannot be read, or one
/// with no project in it, ends the run: the census would otherwise run on nothing.
pub fn checkout_roots(checkouts: &Path) -> BTreeMap<String, PathBuf> {
    let entries = std::fs::read_dir(checkouts)
        .unwrap_or_else(|e| die(&format!("cannot read the checkouts directory {}: {e}", checkouts.display())));
    let mut roots = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(key) = serve::project::resolve_project(&path) {
                roots.insert(key, path);
            }
        }
    }
    if roots.is_empty() {
        die(&format!("no directory under {} resolves to a project", checkouts.display()));
    }
    roots
}
