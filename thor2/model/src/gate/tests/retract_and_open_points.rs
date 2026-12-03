use super::*;

// --------------------------------------------------- setup note retraction

/// Retracting the seeded first-session note must not cost nothing but typing a reason: with
/// no answers on record the refusal names where to store them (see `retract`).
#[test]
fn retracting_the_setup_note_with_no_recorded_answers_is_refused() {
    let err =
        retract(crate::store::SETUP_NOTE_ID, false).expect_err("must be refused with no answers on record");
    assert!(
        err.fix.contains(crate::store::OWNER_SETUP_ANSWERS_ID),
        "the refusal must name where to store the answers: {}",
        err.fix
    );
    assert!(
        err.fix.to_lowercase().contains("does not want"),
        "a reluctant owner's answer must be named as valid, not just implied: {}",
        err.fix
    );
}

#[test]
fn retracting_the_setup_note_with_recorded_answers_clears() {
    retract(crate::store::SETUP_NOTE_ID, true).expect("must clear once the answers are on record");
}

/// The setup-note ground speaks about exactly one id: any other id retracts the same way,
/// answers on record or not.
#[test]
fn retracting_any_other_id_is_never_refused_by_this_ground() {
    retract("some-unrelated-fact", false)
        .expect("this ground must only ever speak about the seeded note id");
    retract("some-unrelated-fact", true)
        .expect("this ground must only ever speak about the seeded note id");
}

// ------------------------------------------------------------- open point carry

/// `base(Kind::Report)` tagged as an open point; a Report's mandatory-empty bindings are
/// already what `base` provides.
fn open_point_base() -> Item {
    let mut item = base(Kind::Report);
    item.tags = vec![crate::store::OPEN_POINT_TAG.to_string()];
    item
}

#[test]
fn an_open_point_may_be_carried_forward_exactly_once() {
    let existing = open_point_base();
    let mut carried_once = existing.clone();
    carried_once.tags.push(format!("{}1", crate::store::OPEN_POINT_CARRIED_PREFIX));
    revise(&existing, &carried_once).expect("the first carry must be allowed");
}

/// An open point already carrying `carried:1` may never be bumped to `carried:2` by a writer:
/// a carry is allowed exactly once.
#[test]
fn a_second_carry_on_an_open_point_is_refused() {
    let mut existing = open_point_base();
    existing.tags.push(format!("{}1", crate::store::OPEN_POINT_CARRIED_PREFIX));
    let mut second_carry = existing.clone();
    second_carry.tags.retain(|t| !t.starts_with(crate::store::OPEN_POINT_CARRIED_PREFIX));
    second_carry.tags.push(format!("{}2", crate::store::OPEN_POINT_CARRIED_PREFIX));

    let err = revise(&existing, &second_carry).expect_err("a second carry must be refused");
    assert!(err.problem.contains('2'), "the refusal must name the count it refused: {}", err.problem);
    assert!(
        err.fix.to_lowercase().contains("owner"),
        "the fix must say this needs the owner, not another automated pass: {}",
        err.fix
    );
}

/// Adding the tag and an over-limit count in the very same revise is refused identically:
/// `existing` need not already carry the open-point tag, only `updated`.
#[test]
fn jumping_straight_to_carried_two_on_a_fresh_open_point_is_also_refused() {
    let existing = open_point_base();
    let mut jumped = existing.clone();
    jumped.tags.push(format!("{}2", crate::store::OPEN_POINT_CARRIED_PREFIX));
    let err = revise(&existing, &jumped).expect_err("carried:2 must be refused even on a first-ever carry");
    assert!(err.problem.contains('2'), "the refusal names the count: {}", err.problem);
}

/// An ordinary item with no open-point tag on either side never meets the carry ground,
/// however its own tags are spelled.
#[test]
fn the_carry_ground_never_touches_an_item_with_no_open_point_tag_on_either_side() {
    let mut existing = base(Kind::Rule);
    existing.bindings = vec![Binding::Always];
    let mut updated = existing.clone();
    updated.text = "a plain edit that has nothing to do with open points".to_string();
    revise(&existing, &updated).expect("the carry ground must not fire for a non-open-point item");
}
