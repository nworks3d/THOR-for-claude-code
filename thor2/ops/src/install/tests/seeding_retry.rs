use super::*;

fn paths_for(db: &Path) -> crate::questionnaire::Paths {
    crate::questionnaire::Paths { db: Some(db.to_path_buf()), ..Default::default() }
}

/// What a failed seeding did not get in is written down and the next run tries
/// again, once, and then never again.
#[test]
fn a_seeding_that_stored_nothing_is_tried_again_by_the_next_run_and_then_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    // The memory cannot be opened: a folder sits where its file belongs.
    fs::create_dir(&db).unwrap();
    assert!(seed_working_contract_at(&db, None, &paths_for(&db)).is_err());
    let owed = seeding_owed(&db).unwrap();
    assert!(owed.len() > 20 && owed.iter().any(|id| id == "say-what-actually-happened"), "{owed:?}");

    // The cause is gone; the next run (the memory is there now) stores what was owed.
    fs::remove_dir(&db).unwrap();
    ensure_store(&db).unwrap();
    let second = retry_owed_seeding(&db, None, &paths_for(&db)).unwrap();
    assert_eq!(second.len(), owed.len());
    assert!(second.iter().all(|s| s.stored), "{second:?}");
    assert!(seeding_owed(&db).unwrap().is_empty());
    assert!(!seed_pending_path(&db).exists(), "the list is gone when nothing is owed");
    assert!(seed_pending_path(&db).ends_with("thor.db.seed-pending.json"));

    // A third run seeds nothing: a memory that is complete is left as it is.
    assert!(retry_owed_seeding(&db, None, &paths_for(&db)).unwrap().is_empty());
}

/// A note the gate refused stays owed and is shown again; one that has meanwhile
/// got in (the same id is live) needs nothing more and is not stored twice.
#[test]
fn a_refused_starting_note_stays_owed_until_it_is_in_and_is_never_stored_twice() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    // Something of the person's own already holds the id of one starting note.
    let mut store = EventStore::new(&db).unwrap();
    let mine = model::item::Item {
        id: "say-what-actually-happened".to_string(),
        kind: model::item::Kind::Report,
        text: "my own report under the same id".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("mine".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    model::store::declare(&mut store, "s", "l", "me", &mine).unwrap();
    drop(store);

    let first = seed_working_contract_at(&db, None, &paths_for(&db)).unwrap();
    assert!(first.iter().any(|s| s.id == "say-what-actually-happened" && !s.stored), "the gate refuses a second note under a taken id");
    assert_eq!(seeding_owed(&db).unwrap(), vec!["say-what-actually-happened".to_string()]);

    // The retry finds the id live: nothing is stored again, and nothing is owed.
    let again = retry_owed_seeding(&db, None, &paths_for(&db)).unwrap();
    assert_eq!(again.len(), 1);
    assert!(again[0].stored);
    assert!(seeding_owed(&db).unwrap().is_empty());
    let store = EventStore::open_existing(&db).unwrap();
    assert_eq!(store.get_events_by_entity("say-what-actually-happened").unwrap().len(), 1, "no second event under the id");
}

/// A list that cannot be read is an error, not "nothing is owed": nobody would retry the notes.
#[test]
fn a_damaged_list_of_owed_notes_is_an_error_not_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    fs::write(seed_pending_path(&db), "{not json").unwrap();
    let said = seeding_owed(&db).unwrap_err().to_string();
    assert!(said.contains("damaged"), "{said}");
    assert!(retry_owed_seeding(&db, None, &paths_for(&db)).is_err());
}
