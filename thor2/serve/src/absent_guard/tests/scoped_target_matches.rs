use super::*;

/// Why: "thor2 / linux (default)" went
/// red on commit 0c9aea8 (six tests, exit 101) while the identical suite
/// stayed green on Windows - not because `scoped_target_matches` behaves
/// differently per platform, but because these tests must not stand in
/// for "an absolute path" with a hand-typed Windows literal like
/// `Path::new("C:/repo")`. This function decides "absolute or not" via
/// `Path::has_root` and resolves a relative anchor via `PathBuf::join`,
/// both of which parse their argument against the CURRENT platform's
/// path grammar, exactly like `model::check::resolve_within_root`
/// already has to account for. `has_root()` on "C:/repo" is `true` on
/// Windows (prefix "C:" plus a root) and `false` on Linux, where a drive
/// letter means nothing and the whole string is just two ordinary
/// components, "C:" and "repo" - never rooted at all. Two consequences
/// follow purely from that one platform-dependent boolean, and both are
/// silent: (1) an item_value meant to trip the function's own
/// `has_root()` early return (an "absolute anchor") instead falls
/// through to the root-relative branch on Linux; (2) `root.join(that_
/// same_literal)` REPLACES on Windows (a genuinely absolute path always
/// does) but APPENDS on Linux (the literal is merely relative there),
/// producing a doubled path like "C:/repo/C:/repo/README.md" that exists
/// on neither platform. That doubled path still happens to start with
/// the root's own text, which trips `path_is_or_contains` into the
/// wrong branch too - the function under test was never wrong; only a
/// literal that is not a real path on every platform was. Every fixture
/// below that stands for a genuine absolute location now comes from
/// `tempfile::tempdir()`, which is native-format and actually rooted on
/// whichever platform runs the suite. `with_no_root_resolved_behaviour_
/// is_unchanged` and `a_non_path_kind_is_unaffected_by_root_or_project`
/// are untouched on purpose: both return before this function ever
/// calls `has_root()`/`join` on their literal, so it is never parsed as
/// a `Path` at all, only ever compared as an opaque string - there is no
/// platform-dependent branch left in either one to fix.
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
/// all - proven by reverting this function to a bare `target_matches`
/// call, which fails exactly this test.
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

/// Rule 2, the measured defect's own shape at this function's level: a
/// relative anchor is relative to a root the touched file is not even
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

/// "Absolute anchors compare as today" - proven two ways: (1) a project
/// root must never turn a project-scoped item's own exact, absolute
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
