//! "Which project is this session in", resolved from a filesystem location,
//! has exactly ONE definition in the whole workspace:
//! `model::checkout::resolve_project`, defined in
//! `model/src/checkout/project.rs` and re-exported by `serve::project`.
//! Mirrors `model/tests/single_can_fire_definition.rs` and
//! `model/tests/single_normalization.rs`: the source of every crate is searched
//! for a `fn resolve_project`, with its comments removed, and a second one
//! anywhere fails the test.

#[path = "common/source_walk.rs"]
mod source_walk;
use source_walk::rs_files;
#[path = "common/uncommented.rs"]
mod uncommented;
use uncommented::without_comments;

use std::path::Path;

#[test]
fn resolve_project_is_defined_exactly_once_in_the_workspace() {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("serve/ has a parent directory (the workspace root)")
        .to_path_buf();

    let crates = ["core", "intent", "model", "serve", "codeindex", "library", "mcp", "ops"];
    let mut files = Vec::new();
    for krate in crates {
        let src = workspace_root.join(krate).join("src");
        let found = rs_files(&src);
        assert!(!found.is_empty(), "expected to find source files under {}", src.display());
        files.extend(found);
    }

    let needle = "fn resolve_project";
    let mut where_found = Vec::new();
    for file in &files {
        let count = without_comments(&std::fs::read_to_string(file).unwrap()).matches(needle).count();
        for _ in 0..count {
            let relative = file.strip_prefix(&workspace_root).unwrap();
            where_found.push(relative.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
        }
    }

    assert_eq!(
        where_found,
        ["model/src/checkout/project.rs"],
        "expected exactly one definition of the project-resolution function across every crate's source ({crates:?})"
    );
}
