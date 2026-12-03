//! Doctor names the delivery records that could not be written to the log, instead of staying silent.

use thor_core::event_store::EventStore;

#[test]
fn doctor_says_how_many_delivery_records_could_not_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    assert!(!ops::health::gate_line(&db).contains("delivery records"), "nothing failed yet, so no line");

    store.conn_mut().execute_batch("DROP TABLE event").unwrap();
    serve::deliver::record_delivery(&mut store, "s", "l", "hook", "2026-08-02T12:00:00Z", &["x1".to_string(), "x2".to_string()]);
    let line = ops::health::gate_line(&db);
    assert!(line.contains("delivery records: 2 could not be written to the log"), "{line}");
}

#[test]
fn doctor_says_when_the_failure_counter_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    drop(EventStore::new(&db).unwrap());
    std::fs::write(dir.path().join(serve::deliver::WRITE_FAILURES_FILE), "{ not json").unwrap();
    let line = ops::health::gate_line(&db);
    assert!(line.contains("delivery records: could not be checked"), "{line}");
}
