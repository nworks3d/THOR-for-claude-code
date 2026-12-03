use super::*;

/// An address or a bare repository is cloned into a scratch folder that is
/// gone again when the pull ends.
#[test]
fn a_bare_repository_is_read_through_a_scratch_clone_that_is_deleted() {
    let mut w = mixed_world();
    if !run_git(&w.repo, &["init", "-q", "-b", "main"]) {
        return; // no git on this machine
    }
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup one"]));
    let bare = w._dir.path().join("backup.git");
    let cloned = Command::new("git").arg("clone").arg("-q").arg("--bare").arg(&w.repo).arg(&bare).status().unwrap();
    assert!(cloned.success());
    let options = PullOptions { repo: Some(bare.clone()), scopes: vec!["alpha".into()], include_global: true, ..Default::default() };
    pull(&w.copy, &options).unwrap();
    assert_eq!(ids_in(&w.copy), vec!["alpha-one", "alpha-two", "general-one"]);
    assert!(!named_after(&w.copy, ".source").exists(), "no copy of the whole memory stays on this machine");
    let commit = copy_mode::read_marker(&w.copy).source_commit;
    assert!(!commit.is_empty(), "the commit it was built from is remembered");

    // The same commit again: nothing is downloaded and nothing changes.
    let bytes = std::fs::read(&w.copy).unwrap();
    let again = pull(&w.copy, &PullOptions { repo: Some(bare.clone()), ..Default::default() }).unwrap();
    assert!(matches!(again, PullOutcome::UpToDate { .. }), "{again:?}");
    assert!(bytes == std::fs::read(&w.copy).unwrap());

    // A new backup commit is picked up (pushed into the bare repository).
    model::store::declare(&mut w.main, "s", "s", "s", &scoped("alpha-five", Some("alpha"), "a fifth alpha rule about nightly jobs")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup two"]));
    assert!(run_git(&w.repo, &["push", "-q", &bare.display().to_string(), "main"]));
    pull(&w.copy, &PullOptions { repo: Some(bare), ..Default::default() }).unwrap();
    assert!(ids_in(&w.copy).contains(&"alpha-five".to_string()));
    assert!(!named_after(&w.copy, ".source").exists());
}

/// The whole-memory copy can also be fed from a plain folder (a share on a
/// NAS) or a bare repository, without keeping a clone of its own.
#[test]
fn a_whole_copy_reads_a_plain_folder_and_a_bare_repository_without_a_clone() {
    let mut w = mixed_world();
    let from_folder = PullOptions { repo: Some(w.repo.clone()), ..Default::default() };
    pull(&w.copy, &from_folder).unwrap();
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap(), "a folder with no git in it is read as it is");

    if !run_git(&w.repo, &["init", "-q", "-b", "main"]) {
        return;
    }
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup one"]));
    let bare = w._dir.path().join("backup.git");
    assert!(Command::new("git").arg("clone").arg("-q").arg("--bare").arg(&w.repo).arg(&bare).status().unwrap().success());
    let other = w._dir.path().join("laptop").join("second.db");
    let from_bare = PullOptions { repo: Some(bare.clone()), ..Default::default() };
    pull(&other, &from_bare).unwrap();
    assert_eq!(tip_of(&other), w.main.contiguous_tip().unwrap());
    assert!(!named_after(&other, ".source").exists());

    model::store::declare(&mut w.main, "s", "s", "s", &scoped("late", None, "a late general rule about release notes")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup two"]));
    assert!(run_git(&w.repo, &["push", "-q", &bare.display().to_string(), "main"]));
    let outcome = pull(&other, &from_bare).unwrap();
    assert!(matches!(outcome, PullOutcome::Updated { applied: 1, .. }), "only the new event is applied: {outcome:?}");
    assert_eq!(tip_of(&other), w.main.contiguous_tip().unwrap());
}

#[test]
fn the_last_seq_is_read_from_the_tail() {
    let w = world(30);
    let last = segment_files(&w.repo.join("thor2")).unwrap().pop().unwrap();
    assert_eq!(last_seq_of(&last).unwrap(), w.main.contiguous_tip().unwrap().0);
}

#[test]
fn git_s_dubious_ownership_refusal_becomes_the_exact_safe_directory_line() {
    let text = "git ls-remote failed: detected dubious ownership in repository at 'D:/nas/backup.git'";
    assert_eq!(
        safe_directory_fix(text).as_deref(),
        Some("git config --global --add safe.directory \"D:/nas/backup.git\"")
    );
    assert_eq!(safe_directory_fix("git clone failed: repository not found"), None);
}

#[test]
fn the_owners_reply_rulebook_follows_the_backup_into_the_copy_and_the_old_one_is_kept() {
    let w = world(3);
    let main_db = w._dir.path().join("main.db");
    std::fs::write(main_db.parent().unwrap().join(RULEBOOK_FILE), "[\"owner rules\"]").unwrap();
    assert!(carry_rulebook(&main_db, &w.repo.join("thor2")).unwrap());
    assert!(!carry_rulebook(&w._dir.path().join("elsewhere").join("x.db"), &w.repo.join("thor2")).unwrap());

    let beside = serve::respond::default_rulebook_path(&w.copy);
    std::fs::write(&beside, "[\"default\"]").unwrap();
    pull(&w.copy, &opts(&w)).unwrap();
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "[\"owner rules\"]");
    assert_eq!(std::fs::read_to_string(named_after(&beside, ".bak")).unwrap(), "[\"default\"]", "the file that was there is kept");

    // An identical file is left alone: no churn in the.bak.
    std::fs::write(named_after(&beside, ".bak"), "marker").unwrap();
    pull(&w.copy, &opts(&w)).unwrap();
    assert_eq!(std::fs::read_to_string(named_after(&beside, ".bak")).unwrap(), "marker");
}

/// The owner's reply rulebook names him and his projects. A copy that
/// holds only part of the memory must not get it; a copy of the whole memory does.
#[test]
fn a_selective_copy_never_gets_the_owners_reply_rulebook_and_a_whole_one_does() {
    let w = mixed_world();
    let main_db = w._dir.path().join("main.db");
    std::fs::write(main_db.parent().unwrap().join(RULEBOOK_FILE), "[\"names the owner and a project\"]").unwrap();
    assert!(carry_rulebook(&main_db, &w.repo.join("thor2")).unwrap());
    let beside = serve::respond::default_rulebook_path(&w.copy);

    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    assert!(!beside.exists(), "a copy that holds only part of the memory gets none of the owner's reply rules");
    let bytes = bytes_of_copy(&w.copy);
    assert!(!contains(&bytes, "names the owner"), "and they are not in the copy file either");

    pull(&w.copy, &PullOptions { whole: true, ..remembered(&w) }).unwrap();
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "[\"names the owner and a project\"]", "the whole memory was chosen");
}

#[test]
fn a_whole_copy_never_brings_the_personal_library_along() {
    let w = world(3);
    std::fs::write(w.repo.join("thor2").join("library.jsonl"), "{\"shelf\":\"recipes\"}\n").unwrap();
    let whole = PullOptions { whole: true, ..opts(&w) };
    pull(&w.copy, &whole).unwrap();
    let beside = std::fs::read_dir(w.copy.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string());
    assert!(beside.into_iter().all(|name| !name.contains("library")));
}

#[test]
fn a_backup_without_a_rulebook_leaves_the_copys_own_alone() {
    let w = world(3);
    let beside = serve::respond::default_rulebook_path(&w.copy);
    std::fs::write(&beside, "[\"mine\"]").unwrap();
    pull(&w.copy, &opts(&w)).unwrap();
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "[\"mine\"]");
    assert!(!named_after(&beside, ".bak").exists());
}

/// A backup folder git cannot open (here an empty `.git`) is an error that
/// carries git's own reason, never a quiet "nothing to fetch".
#[test]
fn a_backup_folder_git_cannot_open_fails_with_gits_own_reason() {
    let w = mixed_world();
    let dir = w._dir.path().join("broken-clone");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("thor2")).unwrap();
    let marker = Marker::default();
    if !run_git(&w.repo, &["--version"]) {
        return; // no git on this machine
    }
    let err = match open_source(
        &w.copy,
        &dir,
        "thor2",
        &PullOptions::default(),
        &marker,
        &Selection::default(),
    ) {
        Ok(_) => {
            panic!("a folder git cannot open must not count as a source with nothing to fetch")
        }
        Err(e) => format!("{e:#}"),
    };
    assert!(
        err.contains("not a git repository"),
        "git's own reason is kept: {err}"
    );
    assert!(err.contains("could not be brought up to date"), "{err}");
}
