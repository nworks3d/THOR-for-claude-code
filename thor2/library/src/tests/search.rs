use super::*;

/// The exclusion has to reach every read path, not only the plain shelf
/// listing - a search that still surfaced a retired entry would make
/// "nothing is deleted" read as "nothing is ever really gone from view".
#[test]
fn a_retired_entry_is_also_excluded_from_search() {
    let (lib, _d) = stocked();
    let id = lib.add("eten", "Mislukt experiment met bier in het deeg", "", &[]).unwrap();
    lib.retire(id, "smaakte nergens naar").unwrap();

    match lib.search("mislukt experiment", None).unwrap() {
        Found::ShelvesInstead { .. } => {}
        other => panic!("a retired entry must not be found by a library-wide search, got {other:?}"),
    }
    match lib.search("mislukt experiment", Some("eten")).unwrap() {
        Found::ShelfInstead { entries, .. } => {
            assert!(!entries.iter().any(|e| e.id == id), "not even when the search is aimed at its own shelf");
        }
        other => panic!("expected the shelf back with the retired entry excluded, got {other:?}"),
    }
}

// -------------------------------------------------------------- search

/// THE MEASURED DEFECT THIS CLOSES. On the code side "ribbetjes" returned
/// nothing while "ribben" returned three, because matching is whole-word
/// and a diminutive is a different word. An empty answer for something the
/// store holds is the failure this library exists to prevent.
#[test]
fn a_diminutive_still_reaches_the_entry_written_with_the_plain_word() {
    let (lib, _d) = stocked();
    let found = lib.search("ribbetjes", None).unwrap();
    match found {
        Found::Hits { reached, entries } => {
            assert_eq!(reached, Reached::Prefix, "reached on the start of the word");
            assert!(entries[0].title.contains("Spareribs"), "{:?}", entries[0]);
        }
        other => panic!("the diminutive must still find it, got {other:?}"),
    }
}

/// An exact phrase is never widened by a later step, so a good match can
/// never be turned into a worse one.
#[test]
fn an_exact_phrase_wins_and_is_reported_as_such() {
    let (lib, _d) = stocked();
    match lib.search("65 procent hydratatie", None).unwrap() {
        Found::Hits { reached, entries } => {
            assert_eq!(reached, Reached::Phrase);
            assert_eq!(entries.len(), 1);
        }
        other => panic!("expected a phrase hit, got {other:?}"),
    }
}

/// The librarian never answers "nothing". A list you can read beats a
/// guess at your wording.
#[test]
fn a_search_that_matches_nothing_answers_with_the_shelves_to_read() {
    let (lib, _d) = stocked();
    match lib.search("volstrekt onvindbaar onderwerp", None).unwrap() {
        Found::ShelvesInstead { shelves } => assert_eq!(shelves.len(), 1),
        other => panic!("expected the shelves back, got {other:?}"),
    }
    let rendered = render_found(&lib.search("volstrekt onvindbaar onderwerp", None).unwrap(), 25);
    assert!(!rendered.contains("no match"), "never the empty answer: {rendered}");
    assert!(rendered.contains("eten"), "{rendered}");
}

/// Aimed at one shelf, a miss returns that shelf rather than the whole
/// library - the narrower list is the more useful one to read.
#[test]
fn a_miss_inside_one_shelf_answers_with_that_shelf() {
    let (lib, _d) = stocked();
    match lib.search("onvindbaar", Some("eten")).unwrap() {
        Found::ShelfInstead { shelf, entries } => {
            assert_eq!(shelf, "eten");
            assert_eq!(entries.len(), 2);
        }
        other => panic!("expected the shelf back, got {other:?}"),
    }
}

// -------------------------------------------------------------- labels

/// Growth goes into labels, never into more shelves. This is the rule that
/// keeps the shelf list flat while the content grows.
#[test]
fn a_label_narrows_a_shelf_without_creating_one() {
    let (lib, _d) = stocked();
    lib.add("eten", "Mac and cheese met cheddar en gruyere", "", &["bijgerecht".to_string()]).unwrap();

    assert_eq!(lib.entries("eten", Some("bbq")).unwrap().len(), 1);
    assert_eq!(lib.entries("eten", Some("bijgerecht")).unwrap().len(), 1);
    assert_eq!(lib.entries("eten", None).unwrap().len(), 3);
    assert_eq!(lib.shelves().unwrap().len(), 1, "no shelf was created by labelling");
}

/// THE MEASURED MISS: one word of five was absent and the whole answer
/// collapsed to "here is the shelf". A search may not depend on a perfect
/// question.
#[test]
fn a_word_that_is_not_in_the_library_no_longer_wipes_the_answer() {
    let (lib, _d) = stocked();
    match lib.search("ribben kersenhout sportschool", None).unwrap() {
        Found::Hits { reached, entries } => {
            assert!(matches!(reached, Reached::SomeWords { matched: 2, of: 3 }), "{reached:?}");
            assert!(entries[0].title.contains("Spareribs"), "{:?}", entries[0]);
        }
        other => panic!("the two words that ARE here must still answer, got {other:?}"),
    }
}

/// A question that touches nothing still gets the list, because then the
/// list really is the answer.
#[test]
fn a_question_that_touches_nothing_still_answers_with_the_shelves() {
    let (lib, _d) = stocked();
    assert!(matches!(
        lib.search("zeppelin quantumharmonica", None).unwrap(),
        Found::ShelvesInstead { .. }
    ));
}

/// An exact phrase still wins: the weaker steps only run when the ones
/// above them found nothing.
#[test]
fn the_precise_steps_still_come_first() {
    let (lib, _d) = stocked();
    match lib.search("65 procent hydratatie", None).unwrap() {
        Found::Hits { reached, entries } => {
            assert_eq!(reached, Reached::Phrase);
            assert_eq!(entries.len(), 1);
        }
        other => panic!("{other:?}"),
    }
}

/// A listing narrowed by a label must not report its own length as the size
/// of the shelf, so a reader stopped looking for the rest.
#[test]
fn a_listing_narrowed_by_a_label_says_how_big_the_shelf_really_is() {
    let (lib, _d) = stocked();
    lib.add("eten", "Mac and cheese met cheddar", "", &["bijgerecht".to_string()]).unwrap();
    let narrowed = lib.entries("eten", Some("bijgerecht")).unwrap();
    let total = lib.entries("eten", None).unwrap().len();
    let rendered = render_shelf("eten", &narrowed, 25, total);
    assert!(rendered.contains("1 of 3 entries"), "{rendered}");
}

// -------------------------------------------------------------- render

/// A listing is an index, not a dump: the whole text of an entry appears
/// only when you ask for that entry.
#[test]
fn a_shelf_listing_shows_titles_only_and_says_how_many_it_held_back() {
    let (lib, _d) = stocked();
    let entries = lib.entries("eten", None).unwrap();
    let rendered = render_shelf("eten", &entries, 1, entries.len());
    assert!(rendered.contains("shelf eten: 2 entries"), "{rendered}");
    assert!(!rendered.contains("1000 g bloem"), "a body must never appear in an index: {rendered}");
    assert!(rendered.contains("1 more not shown"), "a cap must say so: {rendered}");
}
