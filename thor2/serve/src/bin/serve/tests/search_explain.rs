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
        expires: Some(serve::FAR_FUTURE_EXPIRY.to_string()),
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

    let plain = build_search_reply(&db, &vectors_path, "bbq", &[], false, false, None).unwrap();
    let explained = build_search_reply(&db, &vectors_path, "bbq", &[], false, true, None).unwrap();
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

    let reply = build_search_reply(&db, &vectors_path, "gizmo", &[Kind::Rule], false, false, None).unwrap();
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

    let plain = build_search_reply(&db, &vectors_path, "shop", &[], false, false, None).unwrap();
    assert!(!plain.contains("eval-shop-2026-12-01"), "{plain}");
    assert!(plain.contains("(1 evaluation report(s) left out; pass --kind report or --include-evaluations)"), "{plain}");
    let flagged = build_search_reply(&db, &vectors_path, "shop", &[], true, false, None).unwrap();
    assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
    let by_kind = build_search_reply(&db, &vectors_path, "shop", &[Kind::Report], false, false, None).unwrap();
    assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
}
