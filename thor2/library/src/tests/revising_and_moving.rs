use super::*;

/// A library you can lose things from is one you keep a copy of.
#[test]
fn a_retired_entry_leaves_the_listing_but_is_still_readable_whole() {
    let (lib, _d) = stocked();
    let id = lib.add("eten", "Mislukt experiment met bier in het deeg", "", &[]).unwrap();
    lib.retire(id, "smaakte nergens naar").unwrap();

    assert!(!lib.entries("eten", None).unwrap().iter().any(|e| e.id == id), "gone from the shelf");
    let still = lib.get(id).unwrap().expect("but never deleted");
    assert!(still.retired);
    assert_eq!(still.title, "Mislukt experiment met bier in het deeg");
}

#[test]
fn retiring_without_a_reason_is_refused() {
    let (lib, _d) = stocked();
    let id = lib.entries("eten", None).unwrap()[0].id;
    assert!(lib.retire(id, "   ").is_err());
}

// -------------------------------------------------------------- revise

/// Why: correcting a typo must not mean retiring the
/// entry and filing a new one, which changes the number every reference
/// points at.
#[test]
fn revising_keeps_the_number_and_the_old_version_stays_readable() {
    let (lib, _d) = stocked();
    let id = lib.entries("eten", None).unwrap()[0].id;
    lib.revise(id, Some("Spareribs op de Kamado, 120 graden met appelhout"), None, None).unwrap();

    let now = lib.get(id).unwrap().unwrap();
    assert_eq!(now.id, id, "the number survives a correction");
    assert!(now.title.contains("appelhout"), "{now:?}");
    let past = lib.history(id).unwrap();
    assert_eq!(past.len(), 1, "the version it replaced is kept");
    assert!(past[0].1.contains("kersenhout"), "and it still says what it used to: {past:?}");
}

#[test]
fn revising_only_the_labels_leaves_the_text_alone() {
    let (lib, _d) = stocked();
    let id = lib.entries("eten", None).unwrap()[0].id;
    let before = lib.get(id).unwrap().unwrap().body;
    lib.revise(id, None, None, Some(&["bbq".to_string(), "vlees".to_string()])).unwrap();
    let after = lib.get(id).unwrap().unwrap();
    assert_eq!(after.body, before);
    assert_eq!(after.labels, vec!["bbq".to_string(), "vlees".to_string()]);
}

/// A correction may not turn one entry into a copy of its neighbour.
#[test]
fn revising_into_a_title_the_shelf_already_has_is_refused() {
    let (lib, _d) = stocked();
    let ids: Vec<i64> = lib.entries("eten", None).unwrap().iter().map(|e| e.id).collect();
    let refusal = lib
        .revise(ids[1], Some("Spareribs op de Kamado, 120 graden met kersenhout"), None, None)
        .expect_err("that is the other entry");
    assert!(refusal.problem.contains("already on this shelf"), "{refusal:?}");
}

#[test]
fn revising_an_entry_that_does_not_exist_says_so() {
    let (lib, _d) = stocked();
    assert!(lib.revise(9999, Some("iets"), None, None).is_err());
}

// ------------------------------------------------------------ verplaatsen

#[test]
fn moving_an_entry_keeps_its_number_and_records_where_it_was() {
    let (lib, _d) = stocked();
    lib.create_shelf("boeken", "").unwrap();
    let id = lib.entries("eten", None).unwrap()[0].id;
    lib.move_to(id, "boeken").unwrap();

    let moved = lib.get(id).unwrap().unwrap();
    assert_eq!(moved.id, id);
    assert_eq!(moved.shelf, "boeken");
    assert!(!lib.entries("eten", None).unwrap().iter().any(|e| e.id == id), "gone from the old shelf");
    assert_eq!(lib.history(id).unwrap().len(), 1, "the move is written down");
}

#[test]
fn moving_to_a_shelf_that_does_not_exist_is_refused_with_the_shelves_named() {
    let (lib, _d) = stocked();
    let id = lib.entries("eten", None).unwrap()[0].id;
    let refusal = lib.move_to(id, "sport").expect_err("no such shelf");
    assert!(refusal.fix.contains("eten"), "{refusal:?}");
}

#[test]
fn moving_onto_a_shelf_that_already_holds_the_same_thing_is_refused() {
    let (lib, _d) = stocked();
    lib.create_shelf("boeken", "").unwrap();
    let id = lib.entries("eten", None).unwrap()[0].id;
    lib.add("boeken", "Spareribs op de Kamado, 120 graden met kersenhout", "", &[]).unwrap();
    assert!(lib.move_to(id, "boeken").is_err());
}
