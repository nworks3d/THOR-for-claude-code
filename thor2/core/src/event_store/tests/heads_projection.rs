use super::*;

/// The projection tables must equal the cas fold after EVERY append,
/// across the full torture set of fold arms: fast-forward, stale branch,
/// retract (both forms), valid resolve, partial/invalid resolve,
/// keep-in-discarded resolve, resolve-then-FF, reproject (valid,
/// malformed, before-birth), and the head-neutral kinds.
#[test]
fn heads_projection_equals_fold_after_every_append() {
    let mut store = EventStore::in_memory().unwrap();
    let assert_projection = |store: &EventStore, step: &str| {
        assert!(store.heads_projection_current(), "projection current after {}", step);
        let issues = store.verify_heads_projection().unwrap();
        assert!(issues.is_empty(), "after {}: {:?}", step, issues);
    };
    let a = store
        .append_event("s", "l", "t", EventKind::FactCreated, "P:mem-a", None, "a v1")
        .unwrap();
    assert_projection(&store, "create");
    let a2 = store
        .append_event("s", "l", "t", EventKind::FactRevised, "P:mem-a", Some(&a.this_hash), "a v2")
        .unwrap();
    assert_projection(&store, "fast-forward");
    store
        .append_event("s", "l", "t", EventKind::FactRevised, "P:mem-a", Some("stale"), "a branch")
        .unwrap();
    assert_projection(&store, "stale branch (diverged)");
    assert_eq!(store.projected_head_count("P:mem-a"), 2, "diverged = two heads");
    // invalid partial resolve = no-op
    let bad = serde_json::json!({ "keep_rev": a2.this_hash, "discarded": ["nonsense"] }).to_string();
    store
        .append_event("s", "l", "t", EventKind::FactResolved, "P:mem-a", None, &bad)
        .unwrap();
    assert_projection(&store, "invalid resolve (no-op)");
    assert_eq!(store.projected_head_count("P:mem-a"), 2);
    // valid resolve down to one head
    let heads: Vec<String> = {
        let events = store.get_all_events().unwrap();
        crate::cas::compute_head_sets(&events)["P:mem-a"].heads.iter().cloned().collect()
    };
    let discarded: Vec<&String> = heads.iter().filter(|h| **h != a2.this_hash).collect();
    let good = serde_json::json!({ "keep_rev": a2.this_hash, "discarded": discarded }).to_string();
    store
        .append_event("s", "l", "t", EventKind::FactResolved, "P:mem-a", None, &good)
        .unwrap();
    assert_projection(&store, "valid resolve");
    assert_eq!(store.projected_head_count("P:mem-a"), 1);
    // resolve-then-FF
    store
        .append_event("s", "l", "t", EventKind::FactRevised, "P:mem-a", Some(&a2.this_hash), "a v3")
        .unwrap();
    assert_projection(&store, "FF from resolved winner");
    // retract as fast-forward
    let b = store
        .append_event("s", "l", "t", EventKind::FactCreated, "01KGLOBALB", None, "b v1")
        .unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactRetracted, "01KGLOBALB", Some(&b.this_hash), "[gone]")
        .unwrap();
    assert_projection(&store, "retract FF");
    // reproject valid, then a revise that must NOT clobber it
    let c = store
        .append_event("s", "l", "t", EventKind::FactCreated, "ProjC:mem-c", None, "c v1")
        .unwrap();
    store
        .append_event(
            "s", "l", "t", EventKind::FactReprojected, "ProjC:mem-c", None,
            &serde_json::json!({ "project": "ProjD" }).to_string(),
        )
        .unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactRevised, "ProjC:mem-c", Some(&c.this_hash), "c v2")
        .unwrap();
    assert_projection(&store, "reproject + revise");
    assert_eq!(store.projected_project("ProjC:mem-c"), Some(Some("ProjD".to_string())));
    // malformed reproject = full no-op
    store
        .append_event("s", "l", "t", EventKind::FactReprojected, "ProjC:mem-c", None, "not json")
        .unwrap();
    assert_projection(&store, "malformed reproject");
    assert_eq!(store.projected_project("ProjC:mem-c"), Some(Some("ProjD".to_string())));
    // reproject BEFORE birth, then birth must not clobber the override
    store
        .append_event(
            "s", "l", "t", EventKind::FactReprojected, "ProjE:mem-e", None,
            &serde_json::json!({ "project": null }).to_string(),
        )
        .unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactCreated, "ProjE:mem-e", None, "e v1")
        .unwrap();
    assert_projection(&store, "reproject before birth");
    assert_eq!(store.projected_project("ProjE:mem-e"), Some(None), "override to global sticks");
    // head-neutral echo
    store
        .append_event("s", "l", "t", EventKind::FactEchoed, "ProjC:mem-c", None, "{}")
        .unwrap();
    assert_projection(&store, "echo (head-neutral)");
}

/// A write that bypasses append (raw insert, the restore shape)
/// leaves the projection STALE - readers must fall back - and the next
/// ordinary append rebuilds it in-transaction from the whole log.
#[test]
fn heads_projection_rebuilds_after_bypass() {
    let mut store = EventStore::in_memory().unwrap();
    let a = store
        .append_event("s", "l", "t", EventKind::FactCreated, "P:mem-a", None, "a v1")
        .unwrap();
    assert!(store.heads_projection_current());
    // bypass: raw event insert without the projection delta
    store
        .conn()
        .execute(
            "INSERT INTO event (seq, event_uuid, session_id, lineage_id, actor, kind, entity_id,
             parent_rev, body, body_ch, prev_hash, this_hash)
             VALUES (2, 'bypass-uuid', 's', 'l', 't', 'fact_revised', 'P:mem-a', ?, 'a v2', 'a v2', ?, 'bypass-hash')",
            params![&a.this_hash, &a.this_hash],
        )
        .unwrap();
    assert!(!store.heads_projection_current(), "bypass leaves the projection stale");
    // fold fallback still sees the truth
    let folded = crate::cas::compute_head_sets(&store.get_all_events().unwrap());
    assert_eq!(folded["P:mem-a"].heads.len(), 1);
    assert!(folded["P:mem-a"].heads.contains("bypass-hash"));
    // the next append rebuilds the whole projection
    store
        .append_event("s", "l", "t", EventKind::FactCreated, "P:mem-b", None, "b v1")
        .unwrap();
    assert!(store.heads_projection_current(), "append after bypass rebuilds");
    assert!(store.verify_heads_projection().unwrap().is_empty());
    assert!(store.projected_is_head("P:mem-a", "bypass-hash"));
}

/// `truncated_copy`: the log as it stood at one seq, row for row, with
/// its own heads projection - and the store it was taken from untouched.
#[test]
fn a_truncated_copy_is_the_log_as_it_stood_at_that_seq() {
    let mut store = EventStore::in_memory().unwrap();
    let body = |text: &str| format!("{{\"text\":\"{text}\"}}");
    let first = store.append_event("s", "l", "t", EventKind::FactCreated, "a", None, &body("one")).unwrap();
    let kept = store.append_event("s", "l", "t", EventKind::FactCreated, "b", None, &body("two")).unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactRevised, "a", Some(&first.this_hash), &body("three"))
        .unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, "c", None, &body("four")).unwrap();

    let copy = store.truncated_copy(kept.seq).unwrap();
    let events = copy.get_all_events().unwrap();
    let row = |e: &Event| (e.seq, e.event_uuid.clone(), e.actor.clone(), e.body.clone(), e.prev_hash.clone(), e.this_hash.clone());
    let original: Vec<_> = store.get_all_events().unwrap().iter().take(2).map(row).collect();
    assert_eq!(events.iter().map(row).collect::<Vec<_>>(), original, "the same rows, byte for byte, up to the cut");
    assert!(copy.heads_projection_current(), "the copy reads through its own heads projection");
    assert!(copy.verify_heads_projection().unwrap().is_empty());
    assert!(copy.projected_is_head("a", &first.this_hash), "a's head at the cut is its first write, not the revise after it");
    assert_eq!(copy.projected_head_count("c"), 0, "nothing written after the cut exists in the copy");
    assert_eq!(copy.path(), None, "the copy lives in memory");
    assert_eq!(store.get_all_events().unwrap().len(), 4, "the store itself is untouched");
}

/// `rebuild_heads_projection`'s own use case: a store copied over from
/// before the heads projection existed - head_state, entity_meta and the
/// tip_seq marker never populated, the log itself untouched (the same
/// fixture technique
/// `ensure_item_binding_projection_backfills_a_store_that_predates_the_table`
/// uses for the item_binding table) - must rebuild to an exact match for
/// the from-scratch fold, verified here rather than assumed.
#[test]
fn rebuild_heads_projection_repairs_a_store_wiped_back_to_pre_m2() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..20 {
        store
            .append_event("s", "l", "t", EventKind::FactCreated, &format!("e{i}"), None, &format!("v{i}"))
            .unwrap();
    }
    let expected_tip = store.get_all_events().unwrap().len() as i64;
    assert!(store.heads_projection_current(), "fixture sanity: current right after append");

    // Simulate "the projection predates this store": wipe head_state,
    // entity_meta and the tip_seq marker, exactly what copying a store from before the projection existed
    // store to this binary looks like (the log itself is untouched).
    store.conn().execute("DELETE FROM head_state", []).unwrap();
    store.conn().execute("DELETE FROM entity_meta", []).unwrap();
    store.conn().execute("DELETE FROM projection_meta WHERE k = 'tip_seq'", []).unwrap();
    assert!(!store.heads_projection_current(), "fixture sanity: now looks unbuilt");

    let tip = store.rebuild_heads_projection().unwrap();

    assert_eq!(tip, expected_tip, "tip lands on the last seq in the log");
    assert!(store.heads_projection_current(), "must be current after the rebuild");
    assert!(
        store.verify_heads_projection().unwrap().is_empty(),
        "rebuilt projection must equal the from-scratch fold exactly"
    );
    assert_eq!(
        store.projected_head_count("e0"),
        1,
        "and the heads themselves must be right, not just 'current'"
    );
}

/// The project scopes of the live items, from the bodies' `project` field:
/// a retracted item no longer counts, a body that is not JSON or names no
/// project is skipped, and the ids' own colon scope is not a project here.
#[test]
fn project_scope_counts_read_the_project_of_each_live_head() {
    let mut store = EventStore::in_memory().unwrap();
    let mut put = |id: &str, body: &str| store.append_event("s", "l", "t", EventKind::FactCreated, id, None, body).unwrap();
    put("a", r#"{"text":"x","project":"Acme tool tracking"}"#);
    put("b", r#"{"text":"y","project":"Acme tool tracking"}"#);
    put("c", r#"{"text":"z","project":"Acme-tool-tracking"}"#);
    put("d", r#"{"text":"no project"}"#);
    put("e", "not json at all");
    put("P:colon-id", r#"{"text":"colon","project":null}"#);
    let gone = put("f", r#"{"text":"gone","project":"Retired"}"#);
    store.append_event("s", "l", "t", EventKind::FactRetracted, "f", Some(&gone.this_hash), r#"{"project":"Retired"}"#).unwrap();
    assert_eq!(
        store.project_scope_counts(),
        vec![("Acme tool tracking".to_string(), 2), ("Acme-tool-tracking".to_string(), 1)]
    );
    assert!(EventStore::in_memory().unwrap().project_scope_counts().is_empty(), "an empty store knows no scope");
}

/// projected_head_events serves every current head as its full event row
/// with the entity's head count - the anchored-pass workload.
#[test]
fn projected_head_events_match_fold() {
    let mut store = EventStore::in_memory().unwrap();
    let a = store
        .append_event("s", "l", "t", EventKind::FactCreated, "P:mem-a", None, "a v1")
        .unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactRevised, "P:mem-a", Some("stale"), "a branch")
        .unwrap();
    store
        .append_event("s", "l", "t", EventKind::FactCreated, "Q:doc.md#0", None, "doc chunk")
        .unwrap();
    let rows = store.projected_head_events().unwrap();
    let folded = crate::cas::compute_head_sets(&store.get_all_events().unwrap());
    let total: usize = folded.values().map(|h| h.heads.len()).sum();
    assert_eq!(rows.len(), total);
    for (ev, n, project) in &rows {
        assert!(folded[&ev.entity_id].heads.contains(&ev.this_hash));
        assert_eq!(*n as usize, folded[&ev.entity_id].heads.len());
        assert_eq!(
            project.as_deref(),
            crate::repo::owner_project(&ev.entity_id),
            "birth project served for {}",
            ev.entity_id
        );
    }
    assert!(rows.iter().any(|(e, n, _)| e.entity_id == "P:mem-a" && *n == 2));
    assert!(rows.iter().any(|(ev, _, _)| ev.this_hash == a.this_hash), "the first revision of P:mem-a is one of the heads");
}
