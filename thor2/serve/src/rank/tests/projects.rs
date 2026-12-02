use super::*;

/// Why: measured on the live store.
/// Session start scoped by project; this surface did not. The store holds
/// 136 moment-bound rules owned by one business project against 66 for
/// another and 74 global, so every action in every project drew from the
/// whole pile and four slots decided the rest. Caught in the act: writing
/// a Dockerfile for a NAS drew rules about a website's dev directory, an
/// admin HTTP route and a production database wipe. Each rule correct,
/// none of them about the work in hand.
#[test]
fn another_projects_rule_never_reaches_this_projects_moment() {
    let hits = select(&[owned_by("other", Some("acme-shop"))], &in_project(Some("thor")));
    assert!(hits.is_empty(), "a rule owned by another project must not fire here");
}

#[test]
fn this_projects_own_rule_still_fires() {
    let hits = select(&[owned_by("mine", Some("thor"))], &in_project(Some("thor")));
    assert_eq!(hits.len(), 1, "a rule owned by this project must still fire");
}

/// A global rule belongs to every project - that is what "no project of
/// its own" means, and scoping must never quietly retire the global tier.
#[test]
fn a_global_rule_fires_in_every_project_and_with_no_project_at_all() {
    assert_eq!(select(&[owned_by("g", None)], &in_project(Some("thor"))).len(), 1);
    assert_eq!(select(&[owned_by("g", None)], &in_project(Some("anything-else"))).len(), 1);
    assert_eq!(select(&[owned_by("g", None)], &in_project(None)).len(), 1);
}

/// When the project cannot be resolved at all, serve the global tier and
/// nothing else. Under-serving is the safe direction here: a rule that
/// does not apply teaches the reader to skim past the whole block.
#[test]
fn an_unresolvable_project_gets_the_global_tier_only() {
    let candidates = vec![owned_by("g", None), owned_by("owned", Some("acme-shop"))];
    let hits = select(&candidates, &in_project(None));
    let ids: Vec<&str> = hits.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["g"]);
}

// -------------------------------------------------- root-aware reach
//
// Why: measured in a real session: a
// Rule scoped to a project, anchored at a repo-relative "README.md",
// reached a foreign clone's own README.md sitting entirely outside the
// project - `binding_matches` compared by bare suffix
// (`model::normalize::target_matches`) with no notion of a root at all.
// See `absent_guard::scoped_target_matches`'s own doc comment for the
// three rules `select` now applies through it, and that function's own
// test module for the unit-level cases (docs/README.md, Dir containment,
// absolute anchors, no root resolved).
//
// THE FIXTURE DEFECT THIS ALSO FIXES: two of the three tests below used
// to build `input.root`/`input.targets` from a hand-typed Windows
// literal (`PathBuf::from("C:/repo")`, `"C:/elsewhere/scratch/
// README.md"`), which is only actually rooted per `Path::has_root`/
// `PathBuf::join` on Windows - "thor2 / linux (default)" went red on
// commit 0c9aea8 over exactly this. See `scoped_target_matches_tests`'s
// own module comment in `absent_guard.rs` for the full mechanism; every
// root/target path below now comes from a real `tempfile::tempdir()`
// instead.

#[test]
fn a_project_scoped_relative_path_anchor_never_reaches_a_file_outside_the_session_root() {
    let root = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("scratch").join("README.md");
    let mut c = owned_by("readme-rule", Some("acme-shop"));
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }];
    let mut input = in_project(Some("acme-shop"));
    input.root = Some(root.path().to_path_buf());
    input.targets = vec![(TargetKind::Path, foreign_file.to_string_lossy().into_owned())];
    assert!(
        select(&[c], &input).is_empty(),
        "a project-scoped, repo-relative anchor must not reach a file outside its own project root"
    );
}

/// The same rule still reaches the exact file inside its own root - the
/// fix narrows reach, it does not blind the rule to its own project.
#[test]
fn a_project_scoped_relative_path_anchor_still_reaches_the_exact_file_inside_the_session_root() {
    let root = tempfile::tempdir().unwrap();
    let mut c = owned_by("readme-rule", Some("acme-shop"));
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }];
    let mut input = in_project(Some("acme-shop"));
    input.root = Some(root.path().to_path_buf());
    input.targets = vec![(TargetKind::Path, root.path().join("README.md").to_string_lossy().into_owned())];
    assert_eq!(select(&[c], &input).len(), 1, "the rule must still reach its own project's own file");
}

/// A GLOBAL rule's relative anchor keeps its old, root-blind suffix reach
/// outside the session root - there is no root to resolve it against,
/// and a global rule about "README.md" is meant everywhere, not only
/// inside one checkout.
#[test]
fn a_global_relative_path_anchor_still_reaches_a_file_outside_the_session_root() {
    let root = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("scratch").join("README.md");
    let mut c = owned_by("readme-rule", None);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }];
    let mut input = in_project(Some("acme-shop"));
    input.root = Some(root.path().to_path_buf());
    input.targets = vec![(TargetKind::Path, foreign_file.to_string_lossy().into_owned())];
    assert_eq!(select(&[c], &input).len(), 1, "a global rule must keep reaching outside the session root");
}

// --------------------------------------------------------- eligibility
