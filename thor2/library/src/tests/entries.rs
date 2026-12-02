use super::*;

/// Nothing on the code side checked before writing, and near-duplicates
/// accumulated for months.
#[test]
fn a_second_entry_saying_the_same_thing_is_refused_pointing_at_the_first() {
    let (lib, _d) = stocked();
    let refusal = lib
        .add("eten", "pizzadeeg voor de kamado, 65 procent hydratatie", "", &[])
        .expect_err("a near-duplicate must be refused");
    assert!(refusal.problem.contains("Pizzadeeg"), "it must name the one that exists: {refusal:?}");
    assert!(refusal.fix.contains("revise"), "{refusal:?}");
}

/// Different things on one shelf are not duplicates, however much
/// vocabulary they share. Refusing these would be worse than the defect.
#[test]
fn two_different_recipes_sharing_words_are_both_allowed() {
    let (lib, _d) = stocked();
    assert!(lib.add("eten", "Focaccia voor de Kamado, lange rijs", "", &[]).is_ok());
}

#[test]
fn an_entry_needs_a_title_that_stands_on_its_own_line() {
    let (lib, _d) = stocked();
    assert!(lib.add("eten", "  ", "iets", &[]).is_err());
    assert!(lib.add("eten", "regel een\nregel twee", "iets", &[]).is_err());
}
