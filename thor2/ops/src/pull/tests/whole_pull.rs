use super::*;

#[test]
fn the_first_pull_builds_a_marked_copy_with_the_sources_tip() {
    let w = world(12);
    let outcome = pull(&w.copy, &opts(&w)).unwrap();
    assert!(matches!(outcome, PullOutcome::Updated { from_tip: 0, .. }), "{outcome:?}");
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap());
    assert!(copy_mode::is_copy(&w.copy), "the pull marks what it builds");
    let marker = copy_mode::read_marker(&w.copy);
    assert_eq!(marker.tip_seq, w.main.contiguous_tip().unwrap().0);
    assert_eq!(marker.last_error, "");
    assert!(!named_after(&w.copy, ".pulling").exists() && !named_after(&w.copy, ".old").exists(), "no staging leftovers");
}

#[test]
fn a_later_pull_applies_only_what_is_new_and_swaps_atomically() {
    let mut w = world(12);
    pull(&w.copy, &opts(&w)).unwrap();
    let before = tip_of(&w.copy).0;
    for i in 100..110 {
        model::store::declare(&mut w.main, "s", "s", "s", &rule(&format!("r{i}"))).unwrap();
    }
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    let outcome = pull(&w.copy, &opts(&w)).unwrap();
    match outcome {
        PullOutcome::Updated { from_tip, to_tip, applied } => {
            assert_eq!(from_tip, before);
            assert_eq!(to_tip, w.main.contiguous_tip().unwrap().0);
            assert_eq!(applied as i64, to_tip - from_tip, "only the new events were applied");
        }
        other => panic!("expected an update, got {other:?}"),
    }
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap());
    assert!(!named_after(&w.copy, ".pulling").exists() && !named_after(&w.copy, ".old").exists());
}

#[test]
fn a_pull_with_nothing_new_leaves_the_copy_file_untouched() {
    let w = world(6);
    pull(&w.copy, &opts(&w)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    assert!(matches!(pull(&w.copy, &opts(&w)).unwrap(), PullOutcome::UpToDate { .. }));
    assert!(bytes == std::fs::read(&w.copy).unwrap());
}

#[test]
fn a_failed_pull_keeps_the_old_copy_byte_for_byte_and_says_why() {
    let mut w = world(8);
    pull(&w.copy, &opts(&w)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    for i in 200..205 {
        model::store::declare(&mut w.main, "s", "s", "s", &rule(&format!("r{i}"))).unwrap();
    }
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    // Damage the newest segment: one body no longer matches its recorded hash.
    let last = segment_files(&w.repo.join("thor2")).unwrap().pop().unwrap();
    let text = std::fs::read_to_string(&last).unwrap();
    let broken = text.replacen("says something worth keeping", "says something else entirely", 1);
    assert_ne!(text, broken, "fixture sanity: a body was changed");
    std::fs::write(&last, broken).unwrap();

    let result = pull(&w.copy, &opts(&w));
    assert!(result.is_err(), "a source that does not verify is refused");
    assert!(bytes == std::fs::read(&w.copy).unwrap(), "the old copy is exactly as it was");
    assert!(!named_after(&w.copy, ".pulling").exists(), "the staged copy is removed");
    let marker = copy_mode::read_marker(&w.copy);
    assert!(!marker.last_error.is_empty(), "the failure is recorded in the marker");
    assert!(!marker.last_error.contains('\n'), "and is one line");
    assert!(copy_mode::session_line(&marker).contains("older copy is still in use"));
}

#[test]
fn a_missing_clone_fails_open_and_keeps_the_copy() {
    let w = world(5);
    pull(&w.copy, &opts(&w)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    let gone = PullOptions { repo: Some(w.repo.join("nope")), no_fetch: true, ..Default::default() };
    assert!(pull(&w.copy, &gone).is_err());
    assert!(bytes == std::fs::read(&w.copy).unwrap());
}

#[test]
fn a_store_without_a_marker_is_never_replaced() {
    let w = world(5);
    // A "main" store sitting where the copy would go.
    EventStore::new(&w.copy).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    let result = pull(&w.copy, &opts(&w));
    assert!(result.unwrap_err().to_string().contains("not marked as a copy"));
    assert!(bytes == std::fs::read(&w.copy).unwrap());
    assert!(!copy_mode::marker_path(&w.copy).exists(), "and it is not marked behind the owner's back");
}

#[test]
fn a_copy_that_forked_from_the_source_is_refused() {
    let w = world(6);
    pull(&w.copy, &opts(&w)).unwrap();
    // A different history in the clone: same length, other content.
    let other = tempfile::tempdir().unwrap();
    let mut main2 = EventStore::new(&other.path().join("m.db")).unwrap();
    for i in 0..9 {
        model::store::declare(&mut main2, "s", "s", "s", &rule(&format!("other{i}"))).unwrap();
    }
    for f in segment_files(&w.repo.join("thor2")).unwrap() {
        std::fs::remove_file(f).unwrap();
    }
    export_segments(&main2, &w.repo.join("thor2"), 2_000).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    let err = pull(&w.copy, &opts(&w)).unwrap_err().to_string();
    assert!(err.contains("fork") || err.contains("does not continue"), "{err}");
    assert!(bytes == std::fs::read(&w.copy).unwrap());
}

/// A backup folder holding a log of `count` events whose content is unlike the
/// one `world` builds: what a restored main memory looks like, replaced in place.
fn replace_the_backup_with_another_history(w: &World, count: usize) -> EventStore {
    let other = tempfile::tempdir().unwrap();
    let mut main = EventStore::new(&other.path().join("m.db")).unwrap();
    for i in 0..count {
        model::store::declare(&mut main, "s", "s", "s", &rule(&format!("restored{i}"))).unwrap();
    }
    for f in segment_files(&w.repo.join("thor2")).unwrap() {
        std::fs::remove_file(f).unwrap();
    }
    export_segments(&main, &w.repo.join("thor2"), 2_000).unwrap();
    main
}

/// The main memory was restored from an OLDER backup, so the backup is
/// shorter than the copy. That is not "up to date": the copy holds events the
/// main memory no longer has, and the way out is named.
#[test]
fn a_copy_that_is_ahead_of_a_restored_backup_is_not_called_up_to_date() {
    let w = world(12);
    pull(&w.copy, &opts(&w)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    replace_the_backup_with_another_history(&w, 6);

    let err = pull(&w.copy, &opts(&w)).expect_err("a copy ahead of its source is not up to date").to_string();

    assert!(err.contains("ahead of its backup") && err.contains("--rebuild"), "{err}");
    assert!(bytes == std::fs::read(&w.copy).unwrap(), "the copy is left as it was");
    let said = copy_mode::read_marker(&w.copy).last_error;
    assert!(said.contains("--rebuild"), "the session line carries the next step too: {said}");

    // And the step it names really builds the copy again from the backup.
    let rebuilt = pull(&w.copy, &PullOptions { rebuild: true, ..opts(&w) }).unwrap();
    assert!(matches!(rebuilt, PullOutcome::Updated { .. }), "{rebuilt:?}");
    assert_eq!(tip_of(&w.copy).0, 6, "the copy now ends where the backup ends");
    assert_eq!(copy_mode::read_marker(&w.copy).last_error, "");
}

/// The same length but another history at the end: the copy and the
/// backup do not fit together either.
#[test]
fn a_copy_and_a_backup_of_the_same_length_with_another_history_are_not_called_up_to_date() {
    let w = world(8);
    pull(&w.copy, &opts(&w)).unwrap();
    let (copy_tip_seq, _) = tip_of(&w.copy);
    replace_the_backup_with_another_history(&w, copy_tip_seq as usize);

    let err = pull(&w.copy, &opts(&w)).expect_err("another history at the same length is not up to date").to_string();

    assert!(err.contains("different history") && err.contains("--rebuild"), "{err}");
}

#[test]
fn a_fresh_staged_copy_means_another_pull_is_running() {
    let w = world(5);
    pull(&w.copy, &opts(&w)).unwrap();
    std::fs::write(named_after(&w.copy, ".pulling"), b"busy").unwrap();
    let mut w = w;
    model::store::declare(&mut w.main, "s", "s", "s", &rule("late")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    assert!(pull(&w.copy, &opts(&w)).unwrap_err().to_string().contains("another pull"));
}

/// The real path: a clone, `git pull`, and only the new events applied.
#[test]
fn a_pull_fetches_the_clone_with_git_first() {
    let mut w = world(10);
    // The "backup" repository is `w.repo`; make it a git repo and clone it.
    if !run_git(&w.repo, &["init", "-q", "-b", "main"]) {
        return; // no git on this machine: the rest of the suite covers the pull itself
    }
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup one"]));
    let clone = w._dir.path().join("laptop-clone");
    let status = Command::new("git").arg("clone").arg("-q").arg(&w.repo).arg(&clone).status().unwrap();
    assert!(status.success());
    let options = PullOptions { repo: Some(clone.clone()), ..Default::default() };
    pull(&w.copy, &options).unwrap();
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap());

    for i in 300..306 {
        model::store::declare(&mut w.main, "s", "s", "s", &rule(&format!("r{i}"))).unwrap();
    }
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    assert!(run_git(&w.repo, &["add", "-A"]) && run_git(&w.repo, &["commit", "-q", "-m", "backup two"]));
    let outcome = pull(&w.copy, &options).unwrap();
    assert!(matches!(outcome, PullOutcome::Updated { applied: 6, .. }), "{outcome:?}");
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap());
}
