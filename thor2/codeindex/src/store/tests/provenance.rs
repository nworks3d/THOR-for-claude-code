use super::*;

// ---- provenance on every answer -----------------------

#[test]
fn a_stale_index_says_so_instead_of_looking_current() {
    let repo = TestRepo::init();
    repo.write("a.txt", "version one");
    let first_commit = repo.commit("v1");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    repo.write("a.txt", "version two");
    let second_commit = repo.commit("v2");
    assert_ne!(first_commit, second_commit);

    // the index was never refreshed after the second commit
    let answer = search(&store, repo.path(), "version", 10).unwrap();
    assert_eq!(answer.provenance.indexed_commit, first_commit);
    assert_eq!(answer.provenance.current_commit, Ok(second_commit));
    assert_eq!(
        answer.provenance.files_differ,
        Some(1),
        "exactly a.txt differs between the two commits"
    );
}

#[test]
fn a_clean_matching_working_copy_reports_zero_drift() {
    let repo = TestRepo::init();
    repo.write("a.txt", "content");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let answer = search(&store, repo.path(), "content", 10).unwrap();
    assert_eq!(answer.provenance.files_differ, Some(0));
    assert_eq!(answer.provenance.uncommitted_changed, Some(0));
}

#[test]
fn uncommitted_local_edits_are_counted_separately_from_commit_lag() {
    let repo = TestRepo::init();
    repo.write("a.txt", "original");
    repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    // dirty the working tree WITHOUT committing
    repo.write("a.txt", "edited but not committed");

    let answer = search(&store, repo.path(), "original", 10).unwrap();
    assert_eq!(answer.provenance.files_differ, Some(0), "HEAD has not moved");
    assert_eq!(answer.provenance.uncommitted_changed, Some(1), "but the working tree is dirty");
}

/// The index is read from the main checkout; a question about a linked
/// worktree is measured against that worktree and says the index came from
/// the other folder, instead of reading as "the checkout matches".
#[test]
fn an_answer_about_a_linked_worktree_says_the_index_was_read_from_the_other_checkout() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one");
    let first = repo.commit("one");
    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    // The same checkout the index came from: nothing to say.
    let main = provenance(&store, repo.path()).unwrap();
    assert_eq!(main.other_checkout, None);
    assert!(!human_status(&main).contains("another checkout"), "{}", human_status(&main));

    // A linked worktree on its own branch, with one more commit.
    let holder = tempfile::tempdir().unwrap();
    let worktree = holder.path().join("side-work");
    git::run(repo.path(), &["worktree", "add", "-q", "-b", "side", &worktree.display().to_string()]);
    std::fs::write(worktree.join("b.txt"), "two").unwrap();
    git::run(&worktree, &["add", "-A"]);
    git::run(&worktree, &["commit", "-q", "-m", "two"]);

    let p = provenance(&store, &worktree).unwrap();
    let said = human_status(&p);
    let other = p.other_checkout.clone().expect("a worktree is another checkout than the one the index came from");
    // git names a folder in its long spelling, while a temp folder may be handed out in its 8.3
    // short spelling (RUNNER~1 on a CI runner), so both sides are resolved to the real folder.
    let place = |s: &str| {
        let real = std::fs::canonicalize(s).unwrap_or_else(|_| s.into());
        let flat = real.display().to_string().replace('\\', "/").to_lowercase();
        flat.trim_start_matches("//?/").to_string()
    };
    assert_eq!(place(&other.measured_at), place(&worktree.display().to_string()), "{other:?}");
    assert_eq!(place(&other.index_read_from), place(&repo.path().display().to_string()), "{other:?}");
    assert_eq!(p.indexed_commit, first, "the index itself did not move");
    assert_eq!(p.files_differ, Some(1), "measured against the worktree's own branch: {said}");
    assert!(said.contains("another checkout of this repository"), "{said}");
}

// ---- the human status string ---------------------------

#[test]
fn human_status_on_a_clean_working_copy_names_zero_of_everything() {
    let repo = TestRepo::init();
    repo.write("a.txt", "content");
    let commit = repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();
    let p = provenance(&store, repo.path()).unwrap();

    let text = human_status(&p);
    assert_eq!(
        text,
        format!(
            "Index is at commit {commit}. Your branch is at commit {commit}. 0 file(s) differ between the two. 0 file(s) in your working copy are uncommitted changes."
        )
    );
}

#[test]
fn human_status_on_a_changed_working_copy_names_the_real_counts() {
    let repo = TestRepo::init();
    repo.write("a.txt", "v1");
    let first = repo.commit("v1");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    repo.write("a.txt", "v2");
    let second = repo.commit("v2");
    repo.write("a.txt", "v3 not committed");

    let p = provenance(&store, repo.path()).unwrap();
    let text = human_status(&p);
    assert_eq!(
        text,
        format!(
            "Index is at commit {first}. Your branch is at commit {second}. 1 file(s) differ between the two. 1 file(s) in your working copy are uncommitted changes."
        )
    );
}
