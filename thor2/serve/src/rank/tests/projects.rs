use super::*;

/// The moment surface scopes by project as session start does: a rule owned
/// by another project never takes one of the four slots here.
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
// A rule scoped to a project and anchored at a repo-relative "README.md" does
// not reach a foreign clone's own README.md outside the project:
// `binding_matches` resolves the anchor against the session root through
// `absent_guard::scoped_target_matches`, whose own tests hold the unit-level
// cases (docs/README.md, Dir containment, absolute anchors, no root).
//
// Every root and target path below comes from a real `tempfile::tempdir()`,
// never a hand-typed Windows literal such as `C:/repo`, which is rooted per
// `Path::has_root` on Windows only.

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

/// The same rule still reaches the exact file inside its own root: the root
/// narrows reach, it does not blind the rule to its own project.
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

/// A GLOBAL rule's relative anchor keeps its root-blind suffix reach outside
/// the session root: there is no root to resolve it against, and a global
/// rule about "README.md" is meant everywhere, not only inside one checkout.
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
