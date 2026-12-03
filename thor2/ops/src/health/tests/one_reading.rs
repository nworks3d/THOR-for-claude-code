//! The lines of one report share one reading of the event log, and none of them is told a
//! log older than the one on disk.
use super::*;
use thor_core::event_store::EventKind;

fn reads_so_far() -> usize {
    WHOLE_LOG_READS.with(|n| n.get())
}

/// A memory with a little history in it, so the lines have something to read.
fn a_memory_with_history(dir: &Path) -> PathBuf {
    let db = dir.join("thor.db");
    crate::install::ensure_store(&db).unwrap();
    let mut store = EventStore::open_existing(&db).unwrap();
    for n in 0..3 {
        store.append_event("s", "l", "hook", EventKind::ItemServed, "some-note", None, &format!("{{\"n\":{n}}}")).unwrap();
    }
    db
}

fn the_report(db: &Path, dir: &Path) -> Vec<String> {
    report(db, None, None, None, None, Some(dir), false, None)
}

#[test]
fn a_report_reads_the_whole_log_once_and_each_line_is_what_it_prints_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());

    // Outside a report nothing is shared: each line reads the log for itself.
    let started = reads_so_far();
    let alone = [store_line(&db), gate_line(&db), teeth_line(&db, false)];
    assert_eq!(reads_so_far() - started, 3, "three lines on their own read the log three times");

    let started = reads_so_far();
    let lines = the_report(&db, dir.path());
    assert_eq!(reads_so_far() - started, 1, "the chain line, the split items, the gate, the teeth and the refusal outcomes share one reading");
    for line in alone {
        assert!(lines.contains(&line), "the report prints the very line it prints alone: {line}");
    }
}

#[test]
fn the_short_version_and_the_report_share_one_reading_while_doctor_holds_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());

    let doctor_run = share_one_reading_of_the_log();
    let started = reads_so_far();
    let summary = plain_summary(&db, dir.path(), None, None);
    let lines = the_report(&db, dir.path());
    assert_eq!(reads_so_far() - started, 1, "the short version and the whole report together");
    assert!(summary.iter().any(|l| l.starts_with("  OK: your memory file is there")), "{summary:?}");
    assert!(lines[0].starts_with("memory store: ") && lines[0].contains("chain intact"), "{lines:?}");

    // Whoever holds it last lets go: the reading is forgotten, a later report reads afresh.
    drop(doctor_run);
    let started = reads_so_far();
    the_report(&db, dir.path());
    assert_eq!(reads_so_far() - started, 1, "a new report reads the log again, once");
}

#[test]
fn a_log_that_grew_while_a_report_is_open_is_read_again_and_never_handed_out_old() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());
    let _report_open = share_one_reading_of_the_log();
    let mut store = EventStore::open_existing(&db).unwrap();

    let started = reads_so_far();
    let first = all_events(&store, &db).unwrap();
    let second = all_events(&store, &db).unwrap();
    assert_eq!(reads_so_far() - started, 1, "a log that did not move is read once");
    assert!(Arc::ptr_eq(&first, &second));

    store.append_event("s", "l", "hook", EventKind::ItemServed, "some-note", None, "{}").unwrap();
    let grown = all_events(&store, &db).unwrap();
    assert_eq!(grown.len(), first.len() + 1, "the event appended meanwhile is in what the next line reads");
    assert_eq!(reads_so_far() - started, 2);

    // Another memory file is never answered with this one's reading.
    let other_dir = tempfile::tempdir().unwrap();
    let other_db = other_dir.path().join("thor.db");
    crate::install::ensure_store(&other_db).unwrap();
    let other = all_events(&EventStore::open_existing(&other_db).unwrap(), &other_db).unwrap();
    assert!(other.len() < grown.len(), "{} events in the other memory, {} here", other.len(), grown.len());
}

#[test]
fn outside_a_report_a_change_is_seen_by_the_next_line_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());
    assert!(store_line(&db).contains("chain intact"));
    {
        let store = EventStore::open_existing(&db).unwrap();
        store.conn().execute("UPDATE event SET body = 'tampered' WHERE seq = 1", []).unwrap();
    }
    assert!(store_line(&db).contains("CHAIN BROKEN"), "nothing is kept between two lines that are not in one report");
}

/// The lines of one report share one open handle and one fold of the live items; outside a report
/// each ask opens and folds for itself, and an append is seen at once.
#[test]
fn a_report_opens_the_memory_once_and_folds_the_live_items_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());
    let (a, b) = (open_store(&db).unwrap(), open_store(&db).unwrap());
    assert!(!Rc::ptr_eq(&a, &b), "outside a report every ask opens for itself");
    drop((a, b));

    let _doctor_run = share_one_reading_of_the_log();
    let (first, second) = (open_store(&db).unwrap(), open_store(&db).unwrap());
    assert!(Rc::ptr_eq(&first, &second), "inside a report one handle is shared");
    let items = live_items_of(&first, &db).unwrap();
    assert!(Rc::ptr_eq(&items, &live_items_of(&second, &db).unwrap()), "and one fold of the live items");

    // The log grew: the next fold is a new one, never the old.
    let mut writer = EventStore::open_existing(&db).unwrap();
    writer.append_event("s", "l", "hook", EventKind::ItemServed, "another-note", None, "{}").unwrap();
    assert!(!Rc::ptr_eq(&items, &live_items_of(&first, &db).unwrap()), "an appended log is folded again");
}

#[test]
fn the_report_and_the_gate_share_one_decay_scan() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());
    let scans = || super::store_read::DECAY_SCANS.with(|n| n.get());
    let started = scans();
    {
        let _one_reading = share_one_reading_of_the_log();
        let _ = the_report(&db, dir.path());
        let _ = gate_verdict(&db, Some(dir.path()), None);
    }
    assert_eq!(scans() - started, 1, "the report and --gate read the decay of the checkouts once");
    let started = scans();
    let _ = gate_verdict(&db, Some(dir.path()), None);
    assert_eq!(scans() - started, 1, "outside a shared reading a gate scans for itself");
}

#[test]
fn the_served_and_judged_fold_and_the_live_items_are_made_once_for_a_report_and_again_once_the_log_grows() {
    let dir = tempfile::tempdir().unwrap();
    let db = a_memory_with_history(dir.path());
    let store = open_store(&db).unwrap();

    let alone = served_and_judged_of(&store, &db).unwrap();
    assert!(!Rc::ptr_eq(&alone, &served_and_judged_of(&store, &db).unwrap()), "outside a report nothing is shared");

    let _report = share_one_reading_of_the_log();
    let first = served_and_judged_of(&store, &db).unwrap();
    assert!(Rc::ptr_eq(&first, &served_and_judged_of(&store, &db).unwrap()), "the unjudged and pinned lines get one fold");
    assert!(Rc::ptr_eq(&live_items_of(&store, &db).unwrap(), &live_items_of(&store, &db).unwrap()));
    assert_eq!(first.0.get("some-note"), Some(&3));

    drop(store);
    let mut writer = EventStore::open_existing(&db).unwrap();
    writer.append_event("s", "l", "hook", EventKind::ItemServed, "some-note", None, "{}").unwrap();
    let store = open_store(&db).unwrap();
    let again = served_and_judged_of(&store, &db).unwrap();
    assert!(!Rc::ptr_eq(&first, &again), "a log that grew is folded again");
    assert_eq!(again.0.get("some-note"), Some(&4));
}
