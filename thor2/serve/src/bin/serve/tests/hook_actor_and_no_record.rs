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

/// A `cwd` inside `dir` and no `.git` above it anywhere resolves to no
/// project at all (`project::resolve_project`), which keeps `decay_
/// notice` a guaranteed no-op (`project::git_root` fails at its very
/// first `?`) - so the only thing either run below can ever produce is
/// the plain `HookOutput::Context` the Always item's own block renders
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

/// Why: the actor recorded on a delivery was the
/// bare literal "hook" at every one of the three `deliver::record_
/// delivery*` call sites - `--actor` has to actually reach the one this
/// run's SessionStart delivery is stamped with, not just validate a flag
/// nobody reads.
#[test]
fn the_actor_flag_is_stamped_on_the_delivery_instead_of_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    seed_always_item(&db, "always-1");

    let out = hook_once(&db, Some(session_start_payload(dir.path(), "s1")), "probe-actor", false);
    let (event_name, block) = context_block(out);
    assert_eq!(event_name, "SessionStart");
    assert!(block.contains("always-1") || !block.is_empty(), "fixture sanity: a block was rendered: {block}");

    let store = EventStore::open_existing(&db).unwrap();
    let recorded = store.event_kinds_with_actor().unwrap();
    let served: Vec<&str> = recorded
        .iter()
        .filter(|(kind, _, _)| *kind == EventKind::ItemServed)
        .map(|(_, _, actor)| actor.as_str())
        .collect();
    assert_eq!(served, vec!["probe-actor"], "the delivery must be stamped with the given actor, not the default");
}

/// Why: a measurement run has to be able to call
/// this boundary hundreds of times with invented questions and leave NO
/// trace - `--no-record` must write no `item_served` event at all, while
/// producing byte-for-byte the same stdout as the identical payload
/// without the flag.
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
