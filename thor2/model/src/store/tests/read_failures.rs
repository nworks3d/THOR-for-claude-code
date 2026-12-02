//! An unreadable log is an error at every gate, never "nothing there": a pin, a crowded-place
//! list or an evaluation report must not get through because the log could not be read.

use super::*;

/// A store whose event table is gone: every read of the log fails.
fn unreadable(mut store: EventStore) -> EventStore {
    store.conn_mut().execute_batch("DROP TABLE event").expect("the fixture breaks the log");
    store
}

fn pinned(id: &str) -> Item {
    let mut item = sample_with(id, "answers stay short and plain in every conversation");
    item.bindings = vec![Binding::Always];
    item
}

#[test]
fn the_pin_rules_report_an_unreadable_log_instead_of_letting_the_pin_through() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(pin_block(&store, &pinned("p1")).is_err());
}

#[test]
fn the_pin_overviews_report_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(pin_exceptions(&store).is_err());
    assert!(standing_block_use(&store, &["thor2".to_string()], true, 3).is_err());
}

#[test]
fn the_crowded_places_report_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(outranked_places(&store, "thor2").is_err());
}

#[test]
fn the_teeth_batch_reports_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(evaluation_teeth_batch(&store, Some("thor2")).is_err());
}

#[test]
fn an_evaluation_report_is_refused_while_the_log_cannot_be_read() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "rf-session", "rf");
    let store = unreadable(store);
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap();
    let refusal = check_evaluation_report_filing(&store, &eval_report("eval-rf-1", "rf"), Some(&ctx)).expect("refused");
    assert!(refusal.problem.contains("cannot be read"), "{}", refusal.problem);
}
