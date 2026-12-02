use super::*;

#[test]
fn test_canonicalize_body() {
    assert_eq!(canonicalize_body("hello\r\nworld\r\n"), "hello\nworld");
    assert_eq!(canonicalize_body("hello   \n"), "hello");
    assert_eq!(canonicalize_body("test"), "test");
    // lone CR (old-Mac endings) and mixed endings normalize like LF
    assert_eq!(canonicalize_body("a\rb\r"), "a\nb");
    assert_eq!(canonicalize_body("a\r\nb\rc\r\n"), "a\nb\nc");
    assert_eq!(canonicalize_body("a\rb"), canonicalize_body("a\nb"));
    assert_eq!(canonicalize_body("a\r\nb\rc"), canonicalize_body("a\nb\nc"));
}

#[test]
fn test_hash_consistency() {
    let hash1 = hash_event("prev", "canonical1");
    let hash2 = hash_event("prev", "canonical1");
    assert_eq!(hash1, hash2);

    let hash3 = hash_event("prev", "canonical2");
    assert_ne!(hash1, hash3);
}

#[test]
fn test_event_store_creation() {
    let store = EventStore::in_memory().unwrap();
    let seq = store.get_next_seq().unwrap();
    assert_eq!(seq, 1);
}

#[test]
fn test_prev_hash_genesis_on_empty_log() {
    // the genuine no-rows case yields the genesis prev_hash ""
    let store = EventStore::in_memory().unwrap();
    assert_eq!(store.get_prev_hash().unwrap(), "");
}

#[test]
fn test_this_hash_follows_seqless_spec_formula() {
    // Lock the wire format of the hash: this_hash = sha256(prev_hash ||
    // canonical(event)) where canonical(event) is the length-framed SEMANTIC
    // event and deliberately EXCLUDES the storage seq (design section 4).
    // The framed format is spelled out here (NOT via frame/canonical_repr)
    // so a helper change cannot silently hide a wire-format regression; if
    // someone reintroduces seq or drops framing, this test fails loudly.
    let mut store = EventStore::in_memory().unwrap();
    let ev = store
        .append_event("s1", "l1", "a1", EventKind::FactCreated, "e1", None, "the body")
        .unwrap();

    // frame(s) = "<byte-len>:<s>"; canonical = frame(kind).frame(entity).frame(parent).frame(body)
    let canonical = format!(
        "{}:{}{}:{}{}:{}{}:{}",
        "fact_created".len(), "fact_created",
        "e1".len(), "e1",
        "".len(), "",
        "the body".len(), "the body",
    );
    let expected = hash_event(&ev.prev_hash, &canonical);
    assert_eq!(
        ev.this_hash, expected,
        "this_hash must be sha256(prev_hash || framed(kind,entity,parent,body_ch)), no seq"
    );

    // A second event with a parent_rev: parent is in the canonical, seq is not.
    let ev2 = store
        .append_event(
            "s1", "l1", "a1", EventKind::FactRevised, "e1", Some(&ev.this_hash), "next body",
        )
        .unwrap();
    let canonical2 = format!(
        "{}:{}{}:{}{}:{}{}:{}",
        "fact_revised".len(), "fact_revised",
        "e1".len(), "e1",
        ev.this_hash.len(), ev.this_hash,
        "next body".len(), "next body",
    );
    assert_eq!(ev2.this_hash, hash_event(&ev2.prev_hash, &canonical2));
}

#[test]
fn test_seq_integrity_is_structural_not_hashed() {
    // Two independent claims, each with its own assertion (the earlier
    // version asserted only is_err, which passes whether or not seq is
    // hashed - so it proved neither half):
    //   (a) seq is NOT in the hash: the stored this_hash still equals a
    //       recompute over the semantic fields after seq is changed;
    //   (b) the tamper is nonetheless caught, specifically by the
    //       contiguity check (not incidentally by a hash mismatch).
    use crate::auditor::verify_chain_integrity;
    let mut store = EventStore::in_memory().unwrap();
    store
        .append_event("s1", "l1", "a1", EventKind::FactCreated, "e1", None, "b1")
        .unwrap();
    store
        .append_event("s1", "l1", "a1", EventKind::FactCreated, "e2", None, "b2")
        .unwrap();

    let mut events = store.get_all_events().unwrap();
    assert!(verify_chain_integrity(&events).is_ok(), "clean log passes");

    events[1].seq = 99;

    // (a) if seq WERE hashed, this recompute would diverge from the stored hash
    assert_eq!(
        events[1].this_hash,
        hash_event(&events[1].prev_hash, &canonical_repr(&events[1])),
        "this_hash must be independent of seq (seq is not part of the canonical)"
    );

    // (b) caught specifically by the contiguity branch
    let err = verify_chain_integrity(&events).unwrap_err();
    assert!(
        err.contains("Non-contiguous seq"),
        "a tampered seq must be caught by the contiguity check, got: {}",
        err
    );
}

#[test]
fn test_seq_swap_is_caught_by_prev_hash_chain() {
    // A subtler seq tamper than a renumber: swap two events' seq values so
    // the set {1,2} stays contiguous. Contiguity alone cannot see this; only
    // the prev_hash chain does - the exact guarantee the canonical_repr doc
    // comment leans on to justify dropping seq from the hash.
    use crate::auditor::verify_chain_integrity;
    let mut store = EventStore::in_memory().unwrap();
    store
        .append_event("s1", "l1", "a1", EventKind::FactCreated, "e1", None, "b1")
        .unwrap();
    store
        .append_event("s1", "l1", "a1", EventKind::FactCreated, "e2", None, "b2")
        .unwrap();

    let mut events = store.get_all_events().unwrap();
    let (s0, s1) = (events[0].seq, events[1].seq);
    events[0].seq = s1;
    events[1].seq = s0;
    events.sort_by_key(|e| e.seq); // mimic get_all_events' ORDER BY seq

    let err = verify_chain_integrity(&events).unwrap_err();
    assert!(
        err.contains("Hash chain broken"),
        "a seq swap must be caught by the prev_hash chain, got: {}",
        err
    );
}

#[test]
fn test_empty_parent_rev_normalizes_to_none() {
    // Some("") and None are the same event: an empty parent is "no parent".
    // Normalizing at the write boundary keeps that state unrepresentable, so
    // the None-vs-Some("") canonical alias can never become a latent hazard.
    let mut store_none = EventStore::in_memory().unwrap();
    let a = store_none
        .append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body")
        .unwrap();
    let mut store_empty = EventStore::in_memory().unwrap();
    let b = store_empty
        .append_event("s", "l", "act", EventKind::FactCreated, "e1", Some(""), "body")
        .unwrap();

    assert_eq!(a.parent_rev, None);
    assert_eq!(b.parent_rev, None, "Some(\"\") must be normalized to None");
    assert_eq!(
        a.this_hash, b.this_hash,
        "an empty parent_rev must hash identically to no parent"
    );
}

#[test]
fn test_canonical_is_injective_across_field_boundaries() {
    // Length-framing must keep field boundaries unambiguous so two
    // semantically DIFFERENT events never share a canonical (a bare
    // '|'-join collides these, letting a stored row be rewritten to a
    // different (entity_id, body) that hashes identically and passes fsck).
    let a = canonical_repr_parts(EventKind::FactCreated, "x", None, "y||z");
    let b = canonical_repr_parts(EventKind::FactCreated, "x||y", None, "z");
    assert_ne!(a, b, "(entity_id, body_ch) boundary must be unambiguous");

    let c = canonical_repr_parts(EventKind::FactCreated, "a|", None, "b");
    let d = canonical_repr_parts(EventKind::FactCreated, "a", None, "|b");
    assert_ne!(c, d, "a '|' at a field edge must not shift the boundary");
}

#[test]
fn test_verify_fts_projection_detects_drift() {
    let mut store = EventStore::in_memory().unwrap();
    store
        .append_event("s", "l", "a", EventKind::FactCreated, "e1", None, "alpha body")
        .unwrap();
    store
        .append_event("s", "l", "a", EventKind::FactCreated, "e2", None, "beta body")
        .unwrap();
    assert!(
        verify_fts_projection(store.conn()).is_ok(),
        "a store whose FTS was written in-tx must pass"
    );

    // inject an orphan FTS row: count + rowid-set now drift from the log
    store
        .conn()
        .execute("INSERT INTO event_fts(rowid, body_ch) VALUES (999, 'orphan')", [])
        .unwrap();
    assert!(
        verify_fts_projection(store.conn()).is_err(),
        "fsck must catch an FTS index that drifted from the log"
    );
}

#[test]
fn test_append_event() {
    let mut store = EventStore::in_memory().unwrap();
    let event = store
        .append_event(
            "session1",
            "lineage1",
            "actor1",
            EventKind::FactCreated,
            "entity1",
            None,
            "test body",
        )
        .unwrap();

    assert_eq!(event.seq, 1);
    assert_eq!(event.entity_id, "entity1");
    assert_eq!(event.kind, EventKind::FactCreated);

    let retrieved = store.get_event_by_uuid(&event.event_uuid).unwrap();
    assert!(retrieved.is_some());
    assert_eq!(retrieved.unwrap().seq, 1);
}

/// A retraction is a decision, not a pause
/// swarm). Liveness is read everywhere from the KIND of the current head,
/// and nothing checked that kind before accepting a parent - so a revise
/// citing a retracted head fast-forwarded off the tombstone like any other
/// head and the fact was simply live again, indistinguishable from one that
/// had been revised twice, with no word about it in the reply. A stale id
/// from an earlier session was enough to bring back something deliberately
/// killed.
#[test]
fn a_retracted_fact_cannot_be_revived_by_revising_its_tombstone() {
    let mut store = EventStore::in_memory().unwrap();
    let v1 = store
        .append_event("s", "l", "a", EventKind::FactCreated, "e1", None, "the wrong fact")
        .unwrap();
    let dead = store
        .append_mutate_checked(
            "s", "l", "a", EventKind::FactRetracted, "e1", Some(&v1.this_hash), "wrong",
        )
        .unwrap();

    let auto = store.append_mutate_checked(
        "s", "l", "a", EventKind::FactRevised, "e1", None, "back from the dead",
    );
    let err = auto.expect_err("a revise off a tombstone must not silently revive the fact");
    let msg = format!("{err}");
    assert!(msg.contains("RETRACTED"), "the refusal says WHY: {msg}");
    assert!(msg.contains("remember"), "and names the way forward: {msg}");

    // Citing the tombstone explicitly is the same act, so it is refused too.
    let explicit = store.append_mutate_checked(
        "s", "l", "a", EventKind::FactRevised, "e1", Some(&dead.this_hash), "sneaky",
    );
    assert!(explicit.is_err(), "naming the tombstone as parent is not a loophole");

    // But a RETRACT of an already-retracted fact is the same decision
    // arriving twice, not a revival, and it must stay idempotent: the
    // replica inbox is at-least-once, and a deterministic refusal there
    // froze the whole batch.
    let again = store.append_mutate_checked(
        "s", "l", "a", EventKind::FactRetracted, "e1", None, "still wrong",
    );
    assert!(again.is_ok(), "a repeated retract must not fail: {:?}", again.err().map(|e| e.to_string()));

    // And the fact really did stay dead.
    let events = store.get_all_events().unwrap();
    let heads = crate::cas::compute_head_sets(&events);
    let head = heads.get("e1").unwrap().heads.iter().next().unwrap().clone();
    let kind = events.iter().find(|e| e.this_hash == head).map(|e| e.kind).unwrap();
    assert_eq!(kind, EventKind::FactRetracted, "the tombstone is still the head");
}

/// A footer line in the format `footer::carry_over` and the readers parse.
fn footer_of(fact_type: &str, tag: &str, fires_when: Option<&str>, anchor: &str) -> String {
    let fires = fires_when.map(|f| format!(" | fires-when: {f}")).unwrap_or_default();
    format!("[memory/{fact_type} | tags: {tag}{fires} | anchors: {anchor} | project: global]")
}

/// A revise that rewrites the body must keep the fact's footer: it holds
/// the type, tags, fires-when vocabulary and the guard's ANCHORS, and losing
/// them is invisible (recall still finds the fact, it just never fires at
/// the moment of action again).
#[test]
fn revise_keeps_the_facts_footer_but_retract_does_not_inherit_it() {
    let mut store = EventStore::in_memory().unwrap();
    let footer = footer_of("gotcha", "nas", Some("ssh"), "ssh admin@host");
    let v1 = store
        .append_event("s", "l", "a", EventKind::FactCreated, "e1", None, &format!("old\n\n{footer}"))
        .unwrap();

    // content-only revise: caller sends no footer, the fact keeps its own
    let v2 = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e1", Some(&v1.this_hash), "new content")
        .unwrap();
    assert_eq!(crate::footer::strip(&v2.body), "new content");
    assert_eq!(crate::footer::anchors(&v2.body), vec!["ssh admin@host"], "anchors survive");
    assert_eq!(crate::footer::fact_type(&v2.body), Some(crate::repo::FactType::Gotcha));

    // a caller's own footer still wins (retyping in one call)
    let retyped = format!(
        "newer\n\n{}",
        footer_of("decision", "x", None, "other")
    );
    let v3 = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e1", Some(&v2.this_hash), &retyped)
        .unwrap();
    assert_eq!(crate::footer::anchors(&v3.body), vec!["other"], "caller's footer is respected");

    // a RETRACT must not inherit the metadata: its body is the tombstone
    let dead = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRetracted, "e1", Some(&v3.this_hash), "[retracted: gone]")
        .unwrap();
    assert_eq!(dead.body, "[retracted: gone]", "tombstone stays verbatim");
}

#[test]
fn test_append_mutate_checked_cas_semantics() {
    let mut store = EventStore::in_memory().unwrap();
    let v1 = store
        .append_event("s", "l", "a", EventKind::FactCreated, "e1", None, "v1")
        .unwrap();

    // single head + no parent cited -> auto-fills the head (a safe FF revise)
    let v2 = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e1", None, "v2")
        .unwrap();
    assert_eq!(v2.parent_rev.as_deref(), Some(v1.this_hash.as_str()));

    // a STALE parent is rejected with the fresh head-set, and nothing is written
    let n_before = store.get_all_events().unwrap().len();
    let err = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e1", Some(&v1.this_hash), "v3")
        .unwrap_err();
    let conflict = err.downcast_ref::<MutateConflict>().expect("typed conflict");
    assert!(conflict.reason.contains("not a current head"));
    assert_eq!(conflict.current_heads, vec![v2.this_hash.clone()]);
    assert_eq!(store.get_all_events().unwrap().len(), n_before, "rejected mutate writes nothing");

    // unknown entity -> typed conflict, not a silent create
    assert!(store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "nope", None, "x")
        .unwrap_err()
        .downcast_ref::<MutateConflict>()
        .is_some());

    // force a divergence via the raw primitive; a parentless mutate then rejects
    store
        .append_event("s", "l", "a", EventKind::FactRevised, "e1", Some("stale-parent"), "branch")
        .unwrap();
    let err = store
        .append_mutate_checked("s", "l", "a", EventKind::FactRetracted, "e1", None, "")
        .unwrap_err();
    let conflict = err.downcast_ref::<MutateConflict>().expect("typed conflict");
    assert!(conflict.reason.contains("DIVERGED"));
    assert_eq!(conflict.current_heads.len(), 2, "the fresh head-set is returned for the retry");

    // ...but citing one exact contested head is allowed (an explicit choice)
    let keep = conflict.current_heads[0].clone();
    store
        .append_mutate_checked("s", "l", "a", EventKind::FactRevised, "e1", Some(&keep), "explicit")
        .unwrap();
}
