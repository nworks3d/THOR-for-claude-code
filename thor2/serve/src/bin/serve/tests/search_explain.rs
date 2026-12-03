use super::*;
use model::item::{Item, Kind};
use model::store;
use thor_core::event_store::EventStore;

fn report(id: &str, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: Some("2027-01-01".to_string()),
        key: None,
        falsifier: None,
        check: None,
    }
}

/// An `--explain`/`--explain-id` flag that
/// altered the normal answer (reordered a hit, dropped one, changed a
/// line) would make the diagnostic surface itself untrustworthy - a
/// caller could never be sure what they saw was the real ranking, only
/// what it looked like with a flag attached.
#[test]
fn explain_only_appends_never_alters_the_normal_reply_lines() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r1", "the bbq recipe lives here")).unwrap();
    store::declare(&mut db, "s", "l", "a", &report("r2", "a totally unrelated fact about zebras")).unwrap();
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");

    let plain = build_search_reply(&db, &vectors_path, "bbq", &[], false, false, Some(vectors_dir.path()));
    let explained = build_search_reply(&db, &vectors_path, "bbq", &[], false, true, Some(vectors_dir.path()));
    assert!(explained.starts_with(&plain), "explain must only ever append, never alter, the normal reply: {explained}");
    assert_ne!(explained, plain, "explain must actually add something when there are hits to explain");
}

/// A kind-filtered search that finds nothing
/// reads exactly like an empty memory unless it also says how many hits
/// of OTHER kinds the same ranking found - a bare "no matches" there is
/// a lie by omission.
#[test]
fn kind_filtered_empty_reply_names_how_many_other_kind_hits_there_were() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("gizmo-1", "a gizmo has nothing to do with rules")).unwrap();
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");

    let reply = build_search_reply(&db, &vectors_path, "gizmo", &[Kind::Rule], false, false, Some(vectors_dir.path()));
    assert!(reply.contains("no matches for 'gizmo' of kind Rule"), "{reply}");
    assert!(reply.contains("1 hit(s) of other kind(s)"), "must name how many other-kind hits there were: {reply}");
}

/// A search leaves THOR's evaluation reports out and says how many, and `--kind report` or
/// `--include-evaluations` brings them back: the same finishing step the agent's tool uses.
#[test]
fn the_cli_door_leaves_out_evaluation_reports_and_names_the_count() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &report("shop-notes", "plain notes about the shop")).unwrap();
    let mut weekly = report("eval-shop-2026-12-01", "weekly review of the shop notes");
    weekly.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
    // The write gate refuses a report that no THOR tool call filed, so the fixture appends the
    // body the way a filed one is stored.
    db.append_created_unless_live("s", "l", "a", &weekly.id, &store::canonical_body(&weekly).unwrap()).unwrap();
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");

    let plain = build_search_reply(&db, &vectors_path, "shop", &[], false, false, Some(vectors_dir.path()));
    assert!(!plain.contains("eval-shop-2026-12-01"), "{plain}");
    assert!(plain.contains("(1 evaluation report(s) left out; pass --kind report or --include-evaluations)"), "{plain}");
    let flagged = build_search_reply(&db, &vectors_path, "shop", &[], true, false, Some(vectors_dir.path()));
    assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
    let by_kind = build_search_reply(&db, &vectors_path, "shop", &[Kind::Report], false, false, Some(vectors_dir.path()));
    assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
}

// ------------------------------------------------ the hook preflight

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
