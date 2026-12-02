#![cfg(test)]

use super::*;

#[test]
fn an_item_never_marked_is_absent_from_the_set() {
    let store = EventStore::in_memory().unwrap();
    assert!(ever_marked_useful(&store).is_empty());
}

#[test]
fn a_marked_item_is_present_in_the_set() {
    let mut store = EventStore::in_memory().unwrap();
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
    let marked = ever_marked_useful(&store);
    assert!(marked.contains("x1"));
}

#[test]
fn marking_the_same_item_twice_still_yields_one_membership() {
    let mut store = EventStore::in_memory().unwrap();
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-03T00:00:00Z", "x1", None).unwrap();
    let marked = ever_marked_useful(&store);
    assert_eq!(marked.len(), 1);
    assert!(marked.contains("x1"));
}

#[test]
fn marking_one_item_never_marks_another() {
    let mut store = EventStore::in_memory().unwrap();
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-02T00:00:00Z", "x1", None).unwrap();
    let marked = ever_marked_useful(&store);
    assert!(!marked.contains("x2"));
}
