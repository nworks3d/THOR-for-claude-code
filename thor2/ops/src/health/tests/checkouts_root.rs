use super::*;

// ---------------------------------------------------- checkouts root
//
// Why: reported at the end of two separate
// sessions: "decay and crowding not measured (requires --checkouts)" -
// doctor left its two most important lines unmeasured and gave a new
// reader no way to learn the flag even existed. `resolve_checkouts_root`
// now tries to infer one from where doctor is actually standing before
// ever falling back to silence.

/// THE EXACT CASE NAMED IN THE TASK: a `.thor` marker names the repo,
/// several directories below where doctor is actually invoked from - the
/// PARENT of that repo (not the repo itself) is the inferred root, since
/// `--checkouts` has always wanted a directory of SIBLING checkouts.
#[test]
fn a_thor_marker_several_directories_up_infers_its_parent_as_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("My-Repo");
    let cwd = repo.join("src").join("deep");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(repo.join(".thor"), "My-Repo\n").unwrap();

    assert_eq!(infer_checkouts_root(&cwd).as_deref(), Some(checkouts.as_path()));
}

/// The other signal `nearest_repo_root` accepts: an ordinary `.git`
/// directory, with no THOR marker at all.
#[test]
fn a_git_root_with_no_thor_marker_also_infers_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Some-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();

    assert_eq!(infer_checkouts_root(&repo).as_deref(), Some(checkouts.as_path()));
}

/// Neither signal, all the way to the filesystem root: nothing to infer.
#[test]
fn no_marker_and_no_git_root_infers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let lonely = dir.path().join("just-a-folder");
    std::fs::create_dir_all(&lonely).unwrap();
    assert_eq!(infer_checkouts_root(&lonely), None);
}

/// THE PRECEDENCE RULE: an explicit `--checkouts` is never second-guessed
/// by inference, even when inference would have found a DIFFERENT real
/// repo right where doctor stands.
#[test]
fn an_explicit_checkouts_flag_wins_over_inference() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("dev").join("Some-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let explicit = dir.path().join("an-explicit-directory");
    std::fs::create_dir_all(&explicit).unwrap();

    let resolved = resolve_checkouts_root(Some(&explicit), &repo);
    assert_eq!(resolved, CheckoutsRoot::Explicit(explicit.clone()));
    assert_eq!(resolved.as_path(), Some(explicit.as_path()));
}

#[test]
fn no_flag_and_no_inferable_repo_resolves_to_unresolved() {
    let dir = tempfile::tempdir().unwrap();
    let lonely = dir.path().join("just-a-folder");
    std::fs::create_dir_all(&lonely).unwrap();
    assert_eq!(resolve_checkouts_root(None, &lonely), CheckoutsRoot::Unresolved);
}

/// THE SILENCE THIS REPLACES: with neither a flag nor an inferable repo,
/// the report must say so in one plain line - not go quiet the way two
/// sessions in a row found it.
#[test]
fn the_unresolved_line_says_decay_and_crowding_were_not_measured_and_how_to_fix_it() {
    let line = checkouts_root_line(&CheckoutsRoot::Unresolved);
    assert!(line.contains("NOT measured"), "{line}");
    assert!(line.contains("--checkouts"), "{line}");
}

#[test]
fn the_inferred_line_names_the_root_and_that_the_flag_overrides_it() {
    let dir = tempfile::tempdir().unwrap();
    let line = checkouts_root_line(&CheckoutsRoot::Inferred(dir.path().to_path_buf()));
    assert!(line.contains(&dir.path().display().to_string()), "{line}");
    assert!(line.contains("--checkouts"), "the line must say the flag can override this: {line}");
}

#[test]
fn the_explicit_line_names_the_root_given() {
    let dir = tempfile::tempdir().unwrap();
    let line = checkouts_root_line(&CheckoutsRoot::Explicit(dir.path().to_path_buf()));
    assert!(line.contains(&dir.path().display().to_string()), "{line}");
}
