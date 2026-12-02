//! A guard against one defect class: a comment that describes a mechanism the
//! code does not have, believed by the next reader and relied on to justify a
//! change.
//!
//! The claim it pins: a comment in `model/src/store/mod.rs` once said that
//! "every serving surface builds its input with `ServeInput::add_file`, which
//! adds a Path target AND a Dir target for the same touch". `add_file` pushes one
//! target, a Path, and a crowding rule that decides a REFUSAL was built on the
//! sentence. So the code must keep not adding a Dir target, and no comment may
//! say it does.
//!
//! Nothing here checks prose in general - that is not mechanisable. The code
//! half runs `add_file` and reads the targets it produced; the prose half reads
//! every crate's source.

#[path = "common/source_walk.rs"]
mod source_walk;
use source_walk::rs_files;

use model::item::TargetKind;
use serve::input::ServeInput;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("serve/ has a parent directory (the workspace root)")
        .to_path_buf()
}

/// The code half: a touch of a file adds Path targets and no Dir target. If a
/// future change genuinely wants a Dir target per touch, this test is where that
/// decision gets made deliberately - and everything that reasons about pools
/// (`model::store::pool_rivals`, `capacity`) has to be revisited in the same commit.
#[test]
fn add_file_adds_a_path_target_and_no_directory_target() {
    let mut input = ServeInput::default();
    input.add_file("src/deep/lib.rs");

    let kinds: Vec<&TargetKind> = input.targets.iter().map(|(kind, _)| kind).collect();
    assert!(kinds.contains(&&TargetKind::Path), "add_file must add a Path target: {:?}", input.targets);
    assert!(
        !kinds.contains(&&TargetKind::Dir),
        "add_file adds a Dir target. That is a real design change, not a tidy-up: every crowding          decision in model::store assumes it does not, and a Dir-bound item is unservable at a file          touch because of it. Revisit pool_rivals and capacity in the same change, then update this          test on purpose. Targets were: {:?}",
        input.targets
    );
}

/// The prose half: no source file may claim the mechanism the test above proves
/// absent. Checked as a phrase rather than a regex over English, because the
/// exact sentence is what was copied from one file into another.
#[test]
fn no_comment_claims_a_touch_adds_a_directory_target() {
    let mut files = Vec::new();
    let root = workspace_root();
    for crate_dir in ["core", "intent", "model", "serve", "codeindex", "mcp", "ops"] {
        files.extend(rs_files(&root.join(crate_dir)));
    }
    assert!(!files.is_empty(), "the workspace crates must be readable");

    // The text is normalised first: this codebase wraps comments at about 76
    // columns, so a claim can be broken across two lines with a doc marker in
    // between, and a contiguous substring of the raw source cannot see it. The
    // markers go, the white space collapses, then the phrase is looked for.
    let banned = ["a path target and a dir target", "path target and a dir target for the same touch"];
    let mut offenders = Vec::new();
    for file in &files {
        let src = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{} must be readable: {e}", file.display()));
        // This file itself quotes the claim, on purpose, to name it.
        if file.file_name().is_some_and(|n| n == "a_comment_never_claims_what_the_code_does_not_do.rs") {
            continue;
        }
        let flat = src
            .lines()
            .map(|l| l.trim().trim_start_matches("///").trim_start_matches("//!").trim_start_matches("//").trim())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
        for phrase in banned {
            if flat.contains(phrase) {
                offenders.push(format!("{} claims: {phrase}", file.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "a comment has reintroduced the claim that a file touch adds a directory target. \
         `ServeInput::add_file` adds a Path target only, and normalize::target_matches refuses a \
         kind mismatch, so a Dir-bound item is not in that pool at all: {offenders:#?}"
    );
}
