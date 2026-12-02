use super::*;

// -------------------------------------------------------------- health

#[test]
fn a_shelf_with_one_entry_is_reported_as_barely_earning_a_shelf() {
    let (lib, _d) = stocked();
    lib.create_shelf("boeken", "").unwrap();
    lib.add("boeken", "Dune - Frank Herbert", "", &[]).unwrap();

    let said = lib.health().unwrap().join("\n");
    assert!(said.contains("boeken"), "{said}");
    assert!(said.contains("one entry"), "{said}");
}

#[test]
fn a_healthy_library_says_nothing() {
    let (lib, _d) = stocked();
    assert!(lib.health().unwrap().is_empty(), "no news is the right answer here");
}
