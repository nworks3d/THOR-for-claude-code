//! WHY THIS EXISTS. CI treats every clippy remark as an error, and a new Rust brings new
//! remarks. With a moving version the gate turns red by itself, on the day of a release, for a
//! change nobody made. So every toolchain step of the two workflows names one fixed version, and
//! the release is built with the very version the tests and the lint ran on.
//!
//! This reads the repository's own workflow files (the technique of
//! `the_backfill_ships_under_the_name_users_are_told_to_type.rs`) and fails when a step moves
//! again or when the steps stop agreeing.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("ops/ sits two levels below the repository root")
        .to_path_buf()
}

/// The version each toolchain step of `workflow` names: the `toolchain:` value in the lines
/// right under its `uses:` line, or the name after the `@` when the step has none.
fn pinned_versions(workflow: &str) -> Vec<String> {
    let text = std::fs::read_to_string(repo_root().join(".github/workflows").join(workflow)).expect("the workflow must be readable");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut versions = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(reference) = line.strip_prefix("- uses: dtolnay/rust-toolchain@") else { continue };
        let named = lines[at + 1..]
            .iter()
            .take_while(|next| !next.starts_with("- "))
            .find_map(|next| next.strip_prefix("toolchain:"))
            .map(|value| value.trim().to_string());
        versions.push(named.unwrap_or_else(|| reference.to_string()));
    }
    versions
}

fn is_a_fixed_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

#[test]
fn every_toolchain_step_names_the_same_fixed_version() {
    let ci = pinned_versions("ci.yml");
    let release = pinned_versions("release.yml");
    assert_eq!(ci.len(), 1, "ci.yml has one toolchain step: {ci:?}");
    assert_eq!(release.len(), 2, "release.yml has a test job and a build job: {release:?}");
    for version in ci.iter().chain(&release) {
        assert!(is_a_fixed_version(version), "a toolchain step must name a fixed version such as 1.98.1, not '{version}'");
        assert_eq!(version, &ci[0], "every toolchain step names the same version: ci.yml {ci:?}, release.yml {release:?}");
    }
}

#[test]
fn a_moving_name_is_not_a_fixed_version() {
    for moving in ["stable", "master", "nightly", "1.98", "1.98.x", ""] {
        assert!(!is_a_fixed_version(moving), "'{moving}' moves or is no version");
    }
    assert!(is_a_fixed_version("1.98.1"));
}
