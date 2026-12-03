use super::*;

#[test]
fn a_selection_holds_the_chosen_scopes_and_the_general_rules_only() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    assert_eq!(ids_in(&w.copy), vec!["alpha-one", "alpha-two", "general-one"]);
    let marker = copy_mode::read_marker(&w.copy);
    assert_eq!(marker.scopes, vec!["alpha".to_string()]);
    assert!(marker.include_global);
    assert_eq!(marker.built_selection, marker.selection().canonical());
}

#[test]
fn scopes_without_the_general_switch_leave_the_general_rules_out_and_the_switch_alone_leaves_the_projects_out() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha", "beta"], false)).unwrap();
    assert_eq!(ids_in(&w.copy), vec!["alpha-one", "alpha-two", "beta-one"]);
    pull(&w.copy, &selecting(&w, &[], true)).unwrap();
    assert_eq!(ids_in(&w.copy), vec!["general-one"]);
}

#[test]
fn what_was_left_out_is_absent_from_the_copy_file_itself() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let bytes = bytes_of_copy(&w.copy);
    assert!(contains(&bytes, "alpha pipeline"), "fixture sanity: the chosen text is there");
    assert!(!contains(&bytes, CANARY_BETA), "the canary of an unselected project must not be anywhere in the copy");
    assert!(!contains(&bytes, "beta-one"), "not even its id");
    assert!(!contains(&bytes, CANARY_SECRET_CMD), "session text from refusals and served records is not copied");
    assert!(!named_after(&w.copy, ".pulling").exists());
}

#[test]
fn the_filtered_copy_verifies_as_a_chain_of_its_own() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let store = EventStore::open_read_only(&w.copy).unwrap();
    let events = store.get_all_events().unwrap();
    assert!(thor_core::auditor::verify_chain_integrity(&events).is_ok());
    assert!(thor_core::auditor::DifferentialAuditor::verify_consistency(&events).is_ok());
    assert!(crate::health::store_line(&w.copy).contains("chain intact"), "{}", crate::health::store_line(&w.copy));
    assert_ne!(tip_of(&w.copy), w.main.contiguous_tip().unwrap(), "it is a derivative, not the source chain");
    assert_eq!(tip_of(&w.copy).0 as usize, events.len(), "the copy's own numbering has no holes");
    assert!(store.heads_projection_current());
}

#[test]
fn a_revised_item_keeps_a_working_history_in_the_copy() {
    let mut w = mixed_world();
    let first = scoped("alpha-one", Some("alpha"), "keeps the alpha pipeline honest every release");
    let second = Item { text: "alpha-one now also watches the alpha release notes".to_string(), ..first.clone() };
    model::store::revise(&mut w.main, "s", "s", "s", &first, &second).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let store = EventStore::open_read_only(&w.copy).unwrap();
    let shown = model::store::show(&store, "alpha-one").unwrap();
    assert!(shown.text.contains("release notes"), "the head is the revision");
    assert_eq!(model::store::history(&store, "alpha-one").unwrap().len(), 2, "both revisions, one head");
}

#[test]
fn an_item_that_mentions_a_left_out_item_still_serves() {
    let mut w = mixed_world();
    let mut pointer = scoped("pointer", None, "see the rule beta-one before touching the contract");
    pointer.tags = vec!["related:beta-one".to_string()];
    model::store::declare(&mut w.main, "s", "s", "s", &pointer).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let store = EventStore::open_read_only(&w.copy).unwrap();
    let shown = model::store::show(&store, "pointer").unwrap();
    assert!(shown.text.contains("beta-one"), "it is only words");
    assert!(matches!(model::store::show(&store, "beta-one"), Err(model::store::ReadError::NotFound(_))), "the target is plainly not there");
    assert!(ids_in(&w.copy).contains(&"pointer".to_string()));
}

#[test]
fn the_selection_is_remembered_and_a_later_pull_repeats_it() {
    let mut w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    model::store::declare(&mut w.main, "s", "s", "s", &scoped("alpha-three", Some("alpha"), "a third alpha rule about tagging builds")).unwrap();
    model::store::declare(&mut w.main, "s", "s", "s", &scoped("beta-two", Some("beta"), "CANARYBETATWO another beta contract clause")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    // No selection named this time: the marker's is used.
    let outcome = pull(&w.copy, &remembered(&w)).unwrap();
    assert!(matches!(outcome, PullOutcome::Updated { .. }), "{outcome:?}");
    assert_eq!(ids_in(&w.copy), vec!["alpha-one", "alpha-three", "alpha-two", "general-one"]);
    assert!(!contains(&bytes_of_copy(&w.copy), "CANARYBETATWO"));
}

#[test]
fn a_source_that_did_not_move_leaves_the_copy_untouched() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    let outcome = pull(&w.copy, &remembered(&w)).unwrap();
    assert!(matches!(outcome, PullOutcome::UpToDate { .. }), "{outcome:?}");
    assert!(bytes == std::fs::read(&w.copy).unwrap());
    assert!(copy_mode::read_marker(&w.copy).checked_at_unix > 0, "a successful check is recorded even when nothing changed");
}

#[test]
fn a_new_unselected_item_does_not_touch_the_copy_file() {
    let mut w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    model::store::declare(&mut w.main, "s", "s", "s", &scoped("beta-three", Some("beta"), "yet another beta contract clause about invoices")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    let outcome = pull(&w.copy, &remembered(&w)).unwrap();
    assert!(matches!(outcome, PullOutcome::UpToDate { .. }), "{outcome:?}");
    assert!(bytes == std::fs::read(&w.copy).unwrap(), "nothing the selection holds changed, so the file is left as it was");
    assert_eq!(copy_mode::read_marker(&w.copy).source_seq, w.main.contiguous_tip().unwrap().0, "yet the pull knows the source moved on");
}

#[test]
fn changing_the_selection_rebuilds_and_the_old_content_is_gone() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["beta"], false)).unwrap();
    assert!(contains(&bytes_of_copy(&w.copy), CANARY_BETA));
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    assert_eq!(ids_in(&w.copy), vec!["alpha-one", "alpha-two", "general-one"]);
    assert!(!contains(&bytes_of_copy(&w.copy), CANARY_BETA), "narrowing the selection removes what it no longer covers");
}

#[test]
fn selecting_nothing_is_today_the_whole_memory_with_the_sources_own_chain() {
    let w = mixed_world();
    pull(&w.copy, &opts(&w)).unwrap();
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap(), "the same chain as the source");
    let marker = copy_mode::read_marker(&w.copy);
    assert!(!marker.selection().is_active());
    assert_eq!(marker.built_selection, "");
    assert!(contains(&bytes_of_copy(&w.copy), CANARY_BETA), "everything is there");
}

#[test]
fn going_back_to_the_whole_memory_continues_from_the_source_chain() {
    let w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let back = PullOptions { repo: Some(w.repo.clone()), no_fetch: true, whole: true, ..Default::default() };
    pull(&w.copy, &back).unwrap();
    assert_eq!(tip_of(&w.copy), w.main.contiguous_tip().unwrap());
    assert!(!copy_mode::read_marker(&w.copy).selection().is_active());
    // And the next ordinary pull is a plain continuation.
    assert!(matches!(pull(&w.copy, &opts(&w)).unwrap(), PullOutcome::UpToDate { .. }));
}

#[test]
fn a_failed_selective_pull_keeps_the_old_copy_byte_for_byte() {
    let mut w = mixed_world();
    pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    model::store::declare(&mut w.main, "s", "s", "s", &scoped("alpha-four", Some("alpha"), "a fourth alpha rule about release branches")).unwrap();
    export_segments(&w.main, &w.repo.join("thor2"), 2_000).unwrap();
    let last = segment_files(&w.repo.join("thor2")).unwrap().pop().unwrap();
    let text = std::fs::read_to_string(&last).unwrap();
    let broken = text.replacen("a fourth alpha rule", "a fifth alpha rule", 1);
    assert_ne!(text, broken, "fixture sanity: a body was changed");
    std::fs::write(&last, broken).unwrap();
    let result = pull(&w.copy, &remembered(&w));
    assert!(result.unwrap_err().to_string().contains("does not verify"));
    assert!(bytes == std::fs::read(&w.copy).unwrap(), "the old copy is exactly as it was");
    assert!(!named_after(&w.copy, ".pulling").exists(), "the staged copy is removed");
    let marker = copy_mode::read_marker(&w.copy);
    assert!(!marker.last_error.is_empty());
    assert_eq!(marker.scopes, vec!["alpha".to_string()], "and the selection is still remembered");
}

#[test]
fn a_scope_that_means_no_project_is_refused_with_the_fix() {
    let w = mixed_world();
    let err = pull(&w.copy, &selecting(&w, &["global"], false)).unwrap_err().to_string();
    assert!(err.contains("--include-global"), "{err}");
    assert!(!w.copy.exists());
}

#[test]
fn a_selective_pull_never_replaces_a_store_that_is_not_a_copy() {
    let w = mixed_world();
    EventStore::new(&w.copy).unwrap();
    let bytes = std::fs::read(&w.copy).unwrap();
    assert!(pull(&w.copy, &selecting(&w, &["alpha"], true)).unwrap_err().to_string().contains("not marked as a copy"));
    assert!(bytes == std::fs::read(&w.copy).unwrap());
}
