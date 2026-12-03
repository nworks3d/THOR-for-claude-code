use super::*;

/// Fixtures that stand for an absolute location come from
/// `tempfile::tempdir()`, never a hand-typed literal such as
/// `Path::new("C:/repo")`: `scoped_target_matches` decides "absolute or not"
/// with `Path::has_root` and resolves a relative anchor with `PathBuf::join`,
/// and both parse their argument against the current platform's path grammar
/// (`C:/repo` is rooted on Windows and two ordinary components on Linux). The
/// tests that return before the function parses a literal compare it as an
/// opaque string and keep their literals.
///
/// Rule 1, and the consequence the function's own doc comment states
/// plainly: a relative `Path` anchor resolved against the root must
/// equal the touched file EXACTLY - never a suffix any more, so
/// "README.md" no longer also matches a same-named file sitting in a
/// DIFFERENT directory of the very same project.
#[test]
fn a_relative_path_anchor_no_longer_matches_a_same_named_file_in_a_different_directory_inside_the_root() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("docs").join("README.md");
    let exact = root.path().join("README.md");
    assert!(
        !scoped_target_matches(
            None,
            TargetKind::Path,
            "README.md",
            TargetKind::Path,
            &nested.to_string_lossy(),
            Some(root.path()),
        ),
        "docs/README.md is a DIFFERENT file from the project's own README.md"
    );
    // The one file it actually names still matches.
    assert!(scoped_target_matches(
        None,
        TargetKind::Path,
        "README.md",
        TargetKind::Path,
        &exact.to_string_lossy(),
        Some(root.path()),
    ));
}

/// Rule 1's `Dir` half. NOT a no-op case: a bare `model::normalize::
/// target_matches` never actually reached this shape either, because its
/// own Dir arm requires the TOUCHED string to start with the anchor's
/// literal text, and a real touched file always arrives as an ABSOLUTE
/// path (`C:/repo/deploy/...`), which never starts with a bare relative
/// anchor (`deploy`). Resolving both against the same root is what makes
/// a repo-relative `Dir` anchor reach a real, absolute touched file at
/// all.
#[test]
fn a_relative_dir_anchor_still_reaches_a_nested_file_inside_the_root() {
    let root = tempfile::tempdir().unwrap();
    let direct = root.path().join("deploy").join("compose.yml");
    let nested = root.path().join("deploy").join("nested").join("compose.yml");
    assert!(scoped_target_matches(
        None,
        TargetKind::Dir,
        "deploy",
        TargetKind::Path,
        &direct.to_string_lossy(),
        Some(root.path()),
    ));
    assert!(
        scoped_target_matches(
            Some("acme-shop"),
            TargetKind::Dir,
            "deploy",
            TargetKind::Path,
            &nested.to_string_lossy(),
            Some(root.path()),
        ),
        "a Dir anchor still reaches an arbitrarily nested file, project-scoped or not"
    );
}

/// Rule 2: a relative anchor is relative to a root the touched file is not even
/// in, so a PROJECT-SCOPED item can never reach it there.
#[test]
fn a_relative_anchor_on_a_project_scoped_item_never_reaches_a_file_outside_the_root() {
    let root = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("awesome-mcp-servers").join("README.md");
    assert!(!scoped_target_matches(
        Some("The-AI-memory-bible"),
        TargetKind::Path,
        "README.md",
        TargetKind::Path,
        &foreign_file.to_string_lossy(),
        Some(root.path()),
    ));
}

/// Rule 2's other half: a GLOBAL item keeps today's suffix reach outside
/// the root unchanged - there is no root to resolve it against, and a
/// global rule about "README.md" is meant everywhere, not only inside
/// one checkout.
#[test]
fn a_relative_anchor_on_a_global_item_still_reaches_outside_the_root() {
    let root = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("awesome-mcp-servers").join("README.md");
    assert!(scoped_target_matches(
        None,
        TargetKind::Path,
        "README.md",
        TargetKind::Path,
        &foreign_file.to_string_lossy(),
        Some(root.path()),
    ));
}

/// Absolute anchors compare as they always did, two ways: (1) a project
/// root never turns a project-scoped item's own exact, absolute
/// anchor into a non-match just because it sits outside that root (Rule
/// 2 is about RELATIVE anchors only, decided via `Path::has_root` before
/// project scope is even consulted); (2) the SUFFIX reach an absolute
/// anchor already had (`model::normalize::target_matches`'s own
/// documented "either direction" rule) survives untouched - neither is
/// silently narrowed to an exact-only match just because a root is now
/// known.
#[test]
fn an_absolute_anchor_outside_the_root_still_fires() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let secrets = elsewhere.path().join("secrets.txt");
    assert!(
        scoped_target_matches(
            Some("acme-shop"),
            TargetKind::Path,
            &secrets.to_string_lossy(),
            TargetKind::Path,
            &secrets.to_string_lossy(),
            Some(root.path()),
        ),
        "an absolute anchor already names one exact location; a project root must never narrow it"
    );
    let orders = elsewhere.path().join("x").join("y").join("server").join("lib").join("orders.js");
    assert!(
        scoped_target_matches(
            None,
            TargetKind::Path,
            &orders.to_string_lossy(),
            TargetKind::Path,
            "server/lib/orders.js",
            Some(root.path()),
        ),
        "the suffix reach an absolute anchor already had must survive unchanged"
    );
}

/// Rule 3: no root resolved at all, behaviour is entirely unchanged -
/// even a project-scoped item keeps its old, root-blind suffix reach,
/// because there is nothing here to tell "inside" from "outside" with.
#[test]
fn with_no_root_resolved_behaviour_is_unchanged() {
    assert!(scoped_target_matches(
        Some("The-AI-memory-bible"),
        TargetKind::Path,
        "README.md",
        TargetKind::Path,
        "C:/Users/x/scratch/awesome-mcp-servers/README.md",
        None,
    ));
}

/// A non-Path/Dir kind (Symbol, Host, Route, Project) is untouched by any
/// of this: it always falls straight through to the plain
/// `target_matches`, root or no root, scoped or not - narrowing a
/// hostname or a symbol name by "project root" would be a different,
/// unrelated feature, not this fix.
#[test]
fn a_non_path_kind_is_unaffected_by_root_or_project() {
    let root = Path::new("C:/repo");
    assert!(scoped_target_matches(
        Some("acme-shop"),
        TargetKind::Host,
        "shop.example.com",
        TargetKind::Host,
        "shop.example.com",
        Some(root),
    ));
}
