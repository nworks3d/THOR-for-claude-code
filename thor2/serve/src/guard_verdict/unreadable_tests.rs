use super::*;

/// While the log cannot be read no rule was checked: the call is not refused (only a rule whose
/// check ran may refuse), and the judgement says why so the hook can warn on every call.
#[test]
fn an_unreadable_memory_is_reported_by_the_judgement_and_never_refuses_the_call() {
    let mut store = EventStore::in_memory().unwrap();
    store.conn_mut().execute_batch("DROP TABLE event").unwrap();
    let input = serde_json::json!({ "command": "echo hello" });
    let judged = pre_tool(&store, "Bash", Some(&input), None, None, None, None);
    assert!(judged.verdict.is_none(), "an unchecked call is not refused: {:?}", judged.verdict);
    let why = judged.unreadable.expect("the judgement must say the memory could not be read");
    assert!(why.contains("could not be read"), "{why}");
}

#[test]
fn a_readable_memory_reports_nothing() {
    let store = EventStore::in_memory().unwrap();
    let input = serde_json::json!({ "command": "echo hello" });
    assert!(pre_tool(&store, "Bash", Some(&input), None, None, None, None).unreadable.is_none());
}
