use super::*;

/// A run that cannot keep its state (here the state file is a folder) says so instead of
/// reporting as if it had.
#[test]
fn a_run_that_cannot_keep_its_state_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let store = EventStore::new(&db).unwrap();
    std::fs::create_dir(state_path(&db)).unwrap();
    let report = run(&db, &store, &Opts::new(Duration::from_millis(200)));
    let why = report.state_error.clone().expect("the lost state is reported");
    assert!(why.contains("sweep-state.json"), "{why}");
    assert!(detail_lines(&report).iter().any(|l| l.contains("was not kept")));
}

/// A run keeps its state: the next run starts from it.
#[test]
fn a_run_keeps_its_state_for_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let store = EventStore::new(&db).unwrap();
    let report = run(&db, &store, &Opts::new(Duration::from_millis(200)));
    assert_eq!(report.state_error, None);
    assert_eq!(load_state(&db).v, STATE_VERSION);
}
