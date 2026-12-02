use super::*;

/// Only the kinds asked for, only after `since_seq`, in log order, bodies
/// kept - and an empty kind list reads nothing rather than everything.
#[test]
fn events_of_kinds_reads_only_the_named_kinds_after_the_seq() {
    let mut store = EventStore::in_memory().unwrap();
    let served = store.append_event("s", "l", "hook", EventKind::ItemServed, "a", None, r#"{"n":1}"#).unwrap();
    store.append_event("s", "l", "hook", EventKind::GateStoodAside, "a", None, r#"{"n":2}"#).unwrap();
    let refused = store.append_event("s", "l", "hook", EventKind::GateRefused, "b", None, r#"{"n":3}"#).unwrap();
    let later = store.append_event("s", "l", "hook", EventKind::ItemServed, "c", None, r#"{"n":4}"#).unwrap();

    let both = store.events_of_kinds(&[EventKind::ItemServed, EventKind::GateRefused], 0).unwrap();
    let seqs: Vec<i64> = both.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![served.seq, refused.seq, later.seq]);
    assert_eq!(both[1].body, r#"{"n":3}"#);

    let since = store.events_of_kinds(&[EventKind::ItemServed], served.seq).unwrap();
    assert_eq!(since.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![later.seq]);
    assert!(store.events_of_kinds(&[], 0).unwrap().is_empty());
    assert!(store.events_of_kinds(&[EventKind::FactRetracted], 0).unwrap().is_empty());
}

/// The tip is the highest seq in the log: 0 when empty, then one per append.
#[test]
fn log_tip_is_zero_when_empty_and_follows_the_appends() {
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(store.log_tip().unwrap(), 0);
    store.append_event("s", "l", "hook", EventKind::ItemServed, "a", None, "{}").unwrap();
    store.append_event("s", "l", "hook", EventKind::ItemServed, "b", None, "{}").unwrap();
    assert_eq!(store.log_tip().unwrap(), 2);
}
