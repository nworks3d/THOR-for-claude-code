use super::*;

/// A raw item body in the exact wire shape `model::item::Item` writes
/// (this crate cannot depend on `model` to build one directly - see
/// `extract_binding_rows`'s own doc comment). Pinned against the real
/// shape by `model/src/item/tests.rs`'s own round-trip tests and by
/// `extract_binding_rows_reads_the_real_wire_shape` below.
fn body_with_bindings(bindings_json: &str) -> String {
    format!(
        r#"{{"id":"x","kind":"rule","text":"t","bindings":{bindings_json},"severity":null,"project":null,"tags":[],"expires":null,"key":null}}"#
    )
}

fn binding_rows(store: &EventStore, entity_id: &str) -> Vec<(String, Option<String>, Option<String>)> {
    let mut stmt = store
        .conn()
        .prepare("SELECT kind, value, target_kind FROM item_binding WHERE entity_id = ? ORDER BY kind, value")
        .unwrap();
    let rows = stmt.query_map([entity_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

#[test]
fn extract_binding_rows_reads_the_real_wire_shape() {
    let body = body_with_bindings(
        r#"["always",{"moment":"push"},{"target":{"kind":"path","value":"src/main.rs"}}]"#,
    );
    let rows = extract_binding_rows(&body);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|r| r.kind == "always" && r.value.is_none() && r.target_kind.is_none()));
    assert!(rows.iter().any(|r| r.kind == "moment" && r.value.as_deref() == Some("push")));
    assert!(rows.iter().any(|r| r.kind == "target"
        && r.value.as_deref() == Some("src/main.rs")
        && r.target_kind.as_deref() == Some("path")));
}

#[test]
fn a_body_with_no_bindings_array_or_no_json_at_all_yields_no_rows() {
    assert!(extract_binding_rows(r#"{"id":"x"}"#).is_empty());
    assert!(extract_binding_rows("not json").is_empty());
}

#[test]
fn declaring_an_item_populates_its_binding_rows() {
    let mut store = EventStore::in_memory().unwrap();
    let body = body_with_bindings(r#"[{"moment":"push"},{"target":{"kind":"path","value":"a/b.rs"}}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "e1", None, &body).unwrap();
    assert_eq!(binding_rows(&store, "e1").len(), 2);
}

#[test]
fn revising_an_item_replaces_its_binding_rows_never_appends_to_them() {
    let mut store = EventStore::in_memory().unwrap();
    let body1 = body_with_bindings(r#"[{"moment":"push"}]"#);
    let created =
        store.append_event("s", "l", "a", EventKind::FactCreated, "e2", None, &body1).unwrap();
    let body2 = body_with_bindings(r#"[{"moment":"commit"}]"#);
    store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e2", Some(&created.this_hash), &body2)
        .unwrap();
    let rows = binding_rows(&store, "e2");
    assert_eq!(rows.len(), 1, "the OLD binding row must be gone, not just appended to");
    assert_eq!(rows[0].1.as_deref(), Some("commit"));
}

#[test]
fn retracting_an_item_removes_its_binding_rows() {
    let mut store = EventStore::in_memory().unwrap();
    let body = body_with_bindings(r#"[{"moment":"push"}]"#);
    let created =
        store.append_event("s", "l", "a", EventKind::FactCreated, "e3", None, &body).unwrap();
    store
        .append_mutate_checked("s", "l", "a", EventKind::FactRetracted, "e3", Some(&created.this_hash), "{}")
        .unwrap();
    assert!(binding_rows(&store, "e3").is_empty(), "a tombstone must publish no bindings");
}

#[test]
fn a_diverged_entity_publishes_no_binding_rows() {
    let mut store = EventStore::in_memory().unwrap();
    let body = body_with_bindings(r#"[{"moment":"push"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "e4", None, &body).unwrap();
    // A second independent create under the same id: two heads, diverged
    // (the same hand-crafted shape serve/src/live.rs's own fixture uses).
    store.append_event("s", "l", "a", EventKind::FactCreated, "e4", None, &body).unwrap();
    assert_eq!(store.projected_head_count("e4"), 2, "fixture sanity: diverged");
    assert!(binding_rows(&store, "e4").is_empty(), "a diverged entity must publish no bindings, never guess");
}

#[test]
fn projected_binding_candidates_narrows_by_exact_moment_and_by_target_kind_only() {
    let mut store = EventStore::in_memory().unwrap();
    let b1 = body_with_bindings(r#"[{"moment":"push"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "m1", None, &b1).unwrap();
    let b2 = body_with_bindings(r#"[{"moment":"commit"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "m2", None, &b2).unwrap();
    let b3 = body_with_bindings(r#"[{"target":{"kind":"path","value":"a/b.rs"}}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "t1", None, &b3).unwrap();
    let b4 = body_with_bindings(r#"[{"target":{"kind":"symbol","value":"foo"}}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "t2", None, &b4).unwrap();

    let mut ids =
        store.projected_binding_candidates(&["push".to_string()], &["path".to_string()]).unwrap();
    ids.sort();
    assert_eq!(ids, vec!["m1".to_string(), "t1".to_string()], "m2 (wrong moment) and t2 (wrong target kind) must both be excluded");
}

#[test]
fn projected_always_entities_returns_only_always_bound_ids() {
    let mut store = EventStore::in_memory().unwrap();
    let always = body_with_bindings(r#"["always"]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "a1", None, &always).unwrap();
    let moment = body_with_bindings(r#"[{"moment":"push"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "a2", None, &moment).unwrap();
    assert_eq!(store.projected_always_entities().unwrap(), vec!["a1".to_string()]);
}

#[test]
fn projected_head_events_for_returns_only_the_named_entities() {
    let mut store = EventStore::in_memory().unwrap();
    let body = body_with_bindings(r#"[{"moment":"push"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "h1", None, &body).unwrap();
    store.append_event("s", "l", "a", EventKind::FactCreated, "h2", None, &body).unwrap();
    let rows = store.projected_head_events_for(&["h1".to_string()]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0.entity_id, "h1");
}

#[test]
fn projected_head_events_for_an_empty_list_is_empty_without_querying() {
    let store = EventStore::in_memory().unwrap();
    assert!(store.projected_head_events_for(&[]).unwrap().is_empty());
}

/// An entirely empty store is never "current" by this check - not a
/// binding-projection quirk, but `heads_projection_current()`'s own
/// existing rule (no `tip_seq` row exists until the first append), which
/// this gates on deliberately (item_binding is only ever as trustworthy
/// as the head_state it is derived from). The very first declare is
/// what actually matters in practice, and that is what this pins.
#[test]
fn item_binding_projection_becomes_current_after_the_first_declare() {
    let mut store = EventStore::in_memory().unwrap();
    assert!(!store.item_binding_projection_current(), "nothing to be current about yet");
    let body = body_with_bindings(r#"[{"moment":"push"}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "e5", None, &body).unwrap();
    assert!(store.item_binding_projection_current());
}

/// THE MIGRATION SCENARIO this backfill exists for: a store whose history
/// predates `item_binding` (head_state already fully caught up, the table
/// itself just never populated - exactly what copying an existing store
/// to a binary built with this feature looks like) must self-heal on the
/// very next check, exactly once, never leaving a reader silently stuck
/// on the full scan forever.
#[test]
fn ensure_item_binding_projection_backfills_a_store_that_predates_the_table() {
    let mut store = EventStore::in_memory().unwrap();
    let body = body_with_bindings(r#"[{"moment":"push"},{"target":{"kind":"path","value":"a/b.rs"}}]"#);
    store.append_event("s", "l", "a", EventKind::FactCreated, "old1", None, &body).unwrap();
    assert!(!binding_rows(&store, "old1").is_empty(), "fixture sanity: normally populated already");

    // Simulate "the table was added after the fact": wipe it and its
    // built flag, exactly what a store copied from before this feature
    // existed looks like (head_state stays fully caught up throughout).
    store.conn().execute("DELETE FROM item_binding", []).unwrap();
    store.conn().execute("DELETE FROM projection_meta WHERE k = 'item_binding_built'", []).unwrap();
    assert!(!store.item_binding_projection_current(), "fixture sanity: now looks unbuilt");

    EventStore::ensure_item_binding_projection(store.conn()).unwrap();

    assert!(store.item_binding_projection_current(), "must be current after the backfill");
    assert_eq!(
        binding_rows(&store, "old1").len(),
        2,
        "the backfill must reconstruct every existing entity's bindings from the log already on disk"
    );
}

/// `event_kinds_with_actor` must return the actor column too, in the
/// same log order as `event_kinds`, and agree with it exactly on kind
/// and entity_id for the same store - the two must never quietly drift
/// apart, since `serve::usefulness` folds both over the same log for
/// related questions (see that crate's own `ASSISTANT_DELIVERY_ACTOR`).
/// The memo of the by-session reads (`cache_session_reads`) must answer
/// exactly as the plain queries do - same rows, same order - and must
/// never serve an answer older than the log: a write moves the tip, and the
/// next read sees it. Off by default, so the plain path is the one proven
/// unchanged here too.
#[test]
fn the_session_read_memo_answers_as_the_plain_queries_and_follows_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    let mut writer = EventStore::new(&path).unwrap();
    for (session, kind, entity) in [
        ("s1", EventKind::FactCreated, "a"),
        ("s2", EventKind::FactCreated, "b"),
        ("s1", EventKind::ItemServed, "a"),
        ("s1", EventKind::FactRevised, "a"),
        ("s1", EventKind::ItemServed, "a"),
        ("s1", EventKind::ItemServed, "c"),
    ] {
        writer.append_event(session, "l", "hook", kind, entity, None, "{}").unwrap();
    }
    let kinds = [EventKind::FactCreated, EventKind::FactRevised];
    let plain = EventStore::open_existing(&path).unwrap();
    let memo = EventStore::open_existing(&path).unwrap();
    memo.cache_session_reads();

    let seqs = |events: Vec<Event>| events.iter().map(|e| e.seq).collect::<Vec<_>>();
    for session in ["s1", "s2", "nobody"] {
        assert_eq!(
            seqs(memo.events_of_kinds_in_session(&kinds, session).unwrap()),
            seqs(plain.events_of_kinds_in_session(&kinds, session).unwrap()),
            "events of {session}"
        );
        let mut want = plain.served_ids_in_session(session).unwrap();
        want.sort();
        assert_eq!(memo.served_ids_in_session(session).unwrap(), want, "served in {session}");
    }
    assert_eq!(memo.served_ids_in_session("s1").unwrap(), vec!["a".to_string(), "c".to_string()], "once each");
    // The order the kinds are named in does not matter, and an empty list stays empty.
    let reversed = [EventKind::FactRevised, EventKind::FactCreated];
    assert_eq!(seqs(memo.events_of_kinds_in_session(&reversed, "s1").unwrap()), vec![1, 4]);
    assert!(memo.events_of_kinds_in_session(&[], "s1").unwrap().is_empty());

    // A write by another connection is seen by the very next read.
    writer.append_event("s2", "l", "hook", EventKind::ItemServed, "z", None, "{}").unwrap();
    writer.append_event("s2", "l", "hook", EventKind::FactRevised, "b", None, "{}").unwrap();
    assert_eq!(memo.served_ids_in_session("s2").unwrap(), vec!["z".to_string()]);
    assert_eq!(seqs(memo.events_of_kinds_in_session(&kinds, "s2").unwrap()), vec![2, 8]);
}

#[test]
fn event_kinds_with_actor_agrees_with_event_kinds_and_carries_the_actor_in_log_order() {
    let mut store = EventStore::in_memory().unwrap();
    store.append_event("s", "l", "hook", EventKind::FactCreated, "e1", None, "v1").unwrap();
    store.append_event("s", "l", "probe", EventKind::ItemServed, "e1", None, "{}").unwrap();
    store.append_event("s", "l", "hook", EventKind::ItemMarkedUseful, "e1", None, "{}").unwrap();

    let plain = store.event_kinds().unwrap();
    let with_actor = store.event_kinds_with_actor().unwrap();

    assert_eq!(with_actor.len(), plain.len());
    assert_eq!(with_actor.len(), 3, "log order: one row per appended event");
    for ((kind, id), (kind2, id2, _actor)) in plain.iter().zip(with_actor.iter()) {
        assert_eq!(kind, kind2);
        assert_eq!(id, id2);
    }
    let actors: Vec<&str> = with_actor.iter().map(|(_, _, a)| a.as_str()).collect();
    assert_eq!(actors, vec!["hook", "probe", "hook"], "actor column, in log order");
}

/// Fill a file store with a mix of kinds, marks last-and-first included.
fn store_with_mixed_kinds(path: &Path) {
    let mut store = EventStore::new(path).unwrap();
    for (kind, entity) in [
        (EventKind::FactCreated, "a"),
        (EventKind::ItemServed, "a"),
        (EventKind::ItemMarkedNoise, "a"),
        (EventKind::ItemServed, "b"),
        (EventKind::ItemMarkedUseful, "b"),
        (EventKind::ItemServed, "a"),
        (EventKind::FactRevised, "a"),
        (EventKind::ItemMarkedNoise, "a"),
        (EventKind::ItemServed, "c"),
    ] {
        store.append_event("s", "l", "hook", kind, entity, None, "{}").unwrap();
    }
}

/// The narrow read returns exactly the rows of the whole-log read for the
/// same kinds, in the same order, whether or not the derived index exists.
/// A writer creates the index; a store from before it, a copy or a replica
/// does not have it and a read-only open cannot create it, so the same
/// question must still be answered, by a scan.
#[test]
fn event_kinds_of_matches_the_whole_log_read_with_and_without_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    store_with_mixed_kinds(&path);
    let marks = [EventKind::ItemMarkedUseful, EventKind::ItemMarkedNoise];
    let oracle = |store: &EventStore| -> Vec<(EventKind, String)> {
        store.event_kinds().unwrap().into_iter().filter(|(k, _)| marks.contains(k)).collect()
    };
    let index_exists = |path: &Path| -> bool {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_event_kind_seq'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    };

    assert!(index_exists(&path), "a writer's schema creates the index");
    let writer = EventStore::new(&path).unwrap();
    assert_eq!(writer.event_kinds_of(&marks).unwrap(), oracle(&writer));
    assert_eq!(writer.event_kinds_of(&marks).unwrap().len(), 3);
    assert!(writer.event_kinds_of(&[]).unwrap().is_empty(), "no kinds reads nothing");
    drop(writer);

    // Strip the index the way an older store lacks it, then read it read-only.
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("DROP INDEX idx_event_kind_seq").unwrap();
    }
    assert!(!index_exists(&path));
    let reader = EventStore::open_read_only(&path).unwrap();
    assert_eq!(reader.event_kinds_of(&marks).unwrap(), oracle(&reader), "a scan answers the same");
    assert_eq!(reader.event_kinds_of(&[EventKind::ItemServed]).unwrap().len(), 4);
    drop(reader);
    assert!(!index_exists(&path), "a read-only open must not create the index");

    // The next writer open builds it again, with the log untouched.
    let hashes = |s: &EventStore| s.get_all_events().unwrap().into_iter().map(|e| (e.seq, e.this_hash)).collect::<Vec<_>>();
    let before = hashes(&EventStore::open_existing(&path).unwrap());
    let writer = EventStore::new(&path).unwrap();
    assert!(index_exists(&path));
    assert_eq!(hashes(&writer), before, "an index changes no event");
}
