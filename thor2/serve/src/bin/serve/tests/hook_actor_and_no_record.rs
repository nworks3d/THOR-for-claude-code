use super::*;
use model::item::{Binding, Item, Kind};
use thor_core::event_store::EventKind;

/// One live, global Always-bound item, so `hook_once`'s `SessionStart`
/// arm has something to show regardless of project resolution.
fn seed_always_item(db_path: &Path, id: &str) {
    let mut store = EventStore::new(db_path).unwrap();
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "an always-bound rule for the hook actor tests".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "seed", "seed", "seed", &item).unwrap();
}

/// A `cwd` inside `dir` with no `.git` above it resolves to no project at all
/// (`project::resolve_project`), which keeps the decay notice a no-op, so the only thing either
/// run below can produce is the plain `HookOutput::Context` the Always item's own block renders
/// to, never `ContextWithNotice`.
fn session_start_payload(cwd: &Path, session_id: &str) -> String {
    serde_json::json!({
        "hook_event_name": "SessionStart",
        "session_id": session_id,
        "cwd": cwd.display().to_string(),
    })
    .to_string()
}

fn context_block(out: Option<HookOutput>) -> (String, String) {
    match out {
        Some(HookOutput::Context { event_name, block, .. }) => (event_name, block),
        other => panic!("expected a plain Context block, got {other:?}"),
    }
}

/// The actor recorded on a delivery is the one `--actor` names, not the bare literal "hook":
/// the flag reaches the actor this run's SessionStart delivery is stamped with.
#[test]
fn the_actor_flag_is_stamped_on_the_delivery_instead_of_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    seed_always_item(&db, "always-1");

    let out = hook_once(&db, Some(session_start_payload(dir.path(), "s1")), "probe-actor", false);
    let (event_name, block) = context_block(out);
    assert_eq!(event_name, "SessionStart");
    assert!(block.contains("always-1"), "fixture sanity: the block holds the seeded rule: {block}");

    let store = EventStore::open_existing(&db).unwrap();
    let recorded = store.event_kinds_with_actor().unwrap();
    let served: Vec<&str> = recorded
        .iter()
        .filter(|(kind, _, _)| *kind == EventKind::ItemServed)
        .map(|(_, _, actor)| actor.as_str())
        .collect();
    assert_eq!(served, vec!["probe-actor"], "the delivery must be stamped with the given actor, not the default");
}

/// A measurement run calls this boundary with invented questions and leaves NO trace:
/// `--no-record` writes no `item_served` event at all, while producing the same stdout as the
/// identical payload without the flag.
#[test]
fn no_record_writes_no_delivery_but_produces_identical_output() {
    let dir = tempfile::tempdir().unwrap();

    let recorded_db = dir.path().join("recorded.db");
    seed_always_item(&recorded_db, "always-1");
    let recorded_out = hook_once(&recorded_db, Some(session_start_payload(dir.path(), "s1")), "hook", false);

    let unrecorded_db = dir.path().join("unrecorded.db");
    seed_always_item(&unrecorded_db, "always-1");
    let unrecorded_out = hook_once(&unrecorded_db, Some(session_start_payload(dir.path(), "s1")), "hook", true);

    assert_eq!(context_block(recorded_out), context_block(unrecorded_out), "output must be identical either way");

    let recorded_store = EventStore::open_existing(&recorded_db).unwrap();
    let recorded_served = recorded_store.event_kinds().unwrap().into_iter().filter(|(k, _)| *k == EventKind::ItemServed).count();
    assert_eq!(recorded_served, 1, "fixture sanity: a normal run does record one delivery");

    let unrecorded_store = EventStore::open_existing(&unrecorded_db).unwrap();
    let unrecorded_served =
        unrecorded_store.event_kinds().unwrap().into_iter().filter(|(k, _)| *k == EventKind::ItemServed).count();
    assert_eq!(unrecorded_served, 0, "--no-record must write no item_served event at all");
}
