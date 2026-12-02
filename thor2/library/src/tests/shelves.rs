use super::*;

// ------------------------------------------------------------- shelves

/// The ceiling is the whole point: a library sprawls one reasonable-looking
/// shelf at a time, exactly the way the code side did.
#[test]
fn a_new_shelf_past_the_ceiling_is_refused_and_says_to_merge_first() {
    let (lib, _d) = library();
    for i in 0..MAX_SHELVES {
        lib.create_shelf(&format!("plank{i}"), "").unwrap();
    }
    let refusal = lib.create_shelf("nog-een", "").expect_err("the ceiling must hold");
    assert!(refusal.problem.contains("ceiling"), "{refusal:?}");
    assert!(refusal.fix.contains("merge"), "the way out must be named: {refusal:?}");
}

/// Nesting is how the code side sprawled, and it always starts with one
/// reasonable-looking "eten/bbq".
#[test]
fn a_shelf_name_that_looks_like_a_path_is_refused() {
    let (lib, _d) = library();
    let refusal = lib.create_shelf("eten/bbq", "").expect_err("shelves do not nest");
    assert!(refusal.fix.contains("labels"), "it must point at the thing that DOES grow: {refusal:?}");
}

#[test]
fn the_same_shelf_twice_is_refused_whatever_the_casing() {
    let (lib, _d) = library();
    lib.create_shelf("eten", "").unwrap();
    assert!(lib.create_shelf("Eten", "").is_err());
}

// ------------------------------------------------------------- entries

/// The refusal has to carry the choice. Without it a fresh agent needs
/// three calls to file one thing: write, get refused, look up the shelves,
/// write again.
#[test]
fn an_entry_for_a_shelf_that_does_not_exist_is_refused_with_the_shelves_named() {
    let (lib, _d) = stocked();
    let refusal = lib.add("sport", "Push pull legs", "", &[]).expect_err("an unknown shelf must be refused");
    assert!(refusal.problem.contains("sport"), "{refusal:?}");
    assert!(refusal.fix.contains("eten (2)"), "the existing shelves and their sizes: {refusal:?}");
    assert!(refusal.fix.contains("ASK the owner"), "asking beats inventing: {refusal:?}");
}

// ------------------------------------------------- rommel uit de review

/// Dropping it without a word would mean an entry landed with fewer
/// labels than the caller asked for and nobody noticed until a filter
/// came up empty.
#[test]
fn a_label_with_a_comma_in_it_is_split_not_silently_dropped() {
    let (lib, _d) = stocked();
    let id = lib.add("eten", "Frietjes in de airfryer", "", &["snack,bijgerecht".to_string()]).unwrap();
    let e = lib.get(id).unwrap().unwrap();
    assert_eq!(e.labels, vec!["bijgerecht".to_string(), "snack".to_string()]);
}

/// The title IS the index line. A paragraph there is an index you cannot
/// read.
#[test]
fn a_title_the_size_of_a_paragraph_is_refused() {
    let (lib, _d) = stocked();
    let refusal = lib.add("eten", &"x".repeat(200), "iets", &[]).expect_err("that is not an index line");
    assert!(refusal.problem.contains("index line"), "{refusal:?}");
}
