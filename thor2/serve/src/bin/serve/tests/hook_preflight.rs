use super::*;
use thor_core::event_store::EventStore;

/// `hook` prints nothing and exits 0 whether it looked and found nothing or could
/// not look at all, and a program that drives this boundary cannot tell those
/// apart. The preflight names a payload that is not JSON and blames the usual
/// cause: Windows paths written with single backslashes.
#[test]
fn preflight_names_a_payload_that_is_not_json_and_blames_the_usual_cause() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let refusal = hook_preflight(r#"{"cwd": "C:\Users\dev\repo"}"#, &db)
        .expect_err("single backslashes are not valid JSON");
    assert!(refusal.starts_with("could not look:"), "{refusal}");
    assert!(refusal.contains("not valid JSON"), "{refusal}");
    assert!(refusal.contains("forward slashes"), "must name the fix: {refusal}");
}

/// A store path that does not exist reads, from outside, exactly like a
/// memory with nothing to say. It has to be named instead.
#[test]
fn preflight_names_a_memory_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nowhere").join("thor.db");
    let refusal = hook_preflight(r#"{"hook_event_name":"SessionStart"}"#, &missing)
        .expect_err("a missing store must be named");
    assert!(refusal.starts_with("could not look:"), "{refusal}");
    assert!(refusal.contains(&missing.display().to_string()), "must name the path: {refusal}");
}

/// And the honest pass: a real payload against a real store says nothing at
/// all, so the diagnosing path only ever speaks about real trouble.
#[test]
fn preflight_passes_a_real_payload_against_a_real_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(hook_preflight(r#"{"hook_event_name":"SessionStart"}"#, &db), Ok(()));
}
