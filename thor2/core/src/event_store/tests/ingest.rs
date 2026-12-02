use super::*;

// ---- log shipping (sync receiver) ----

/// An authority store with a small chain (2 revs of e1 + one e2).
pub(super) fn authority() -> EventStore {
    let mut a = EventStore::in_memory().unwrap();
    let e1 = a.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first").unwrap();
    a.append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&e1.this_hash), "second").unwrap();
    a.append_event("s", "l", "act", EventKind::FactCreated, "e2", None, "third").unwrap();
    a
}

fn shipped_of(store: &EventStore) -> Vec<ShippedEvent> {
    store.get_all_events().unwrap().iter().map(|e| e.to_shipped()).collect()
}

#[test]
fn test_ingest_extends_replica_and_is_hash_identical() {
    let a = authority();
    let batch = shipped_of(&a);
    let mut r = EventStore::in_memory().unwrap();

    match r.ingest_batch(&batch).unwrap() {
        IngestOutcome::Applied { applied, skipped, contiguous_seq, tip_hash } => {
            assert_eq!(applied, 3);
            assert_eq!(skipped, 0);
            assert_eq!(contiguous_seq, 3);
            assert_eq!(tip_hash, a.contiguous_tip().unwrap().1, "replica tip must equal authority tip");
        }
        other => panic!("expected Applied, got {other:?}"),
    }
    // byte-for-byte the same chain
    let (ra, aa) = (r.get_all_events().unwrap(), a.get_all_events().unwrap());
    assert_eq!(ra.len(), aa.len());
    for (x, y) in ra.iter().zip(aa.iter()) {
        assert_eq!(x.this_hash, y.this_hash, "hash must match");
        assert_eq!(x.body, y.body);
        assert_eq!(x.entity_id, y.entity_id);
    }
}

#[test]
fn test_ingest_incremental_prefix_then_tail() {
    let a = authority();
    let batch = shipped_of(&a);
    let mut r = EventStore::in_memory().unwrap();
    // seed the replica with just the first event...
    assert!(matches!(
        r.ingest_batch(&batch[..1]).unwrap(),
        IngestOutcome::Applied { applied: 1, .. }
    ));
    // ...then ship the tail; it must continue the chain.
    match r.ingest_batch(&batch[1..]).unwrap() {
        IngestOutcome::Applied { applied, contiguous_seq, .. } => {
            assert_eq!(applied, 2);
            assert_eq!(contiguous_seq, 3);
        }
        other => panic!("expected Applied, got {other:?}"),
    }
}

#[test]
fn test_ingest_idempotent_reship() {
    let a = authority();
    let batch = shipped_of(&a);
    let mut r = EventStore::in_memory().unwrap();
    r.ingest_batch(&batch).unwrap();
    // shipping the exact same batch again applies nothing and skips all
    match r.ingest_batch(&batch).unwrap() {
        IngestOutcome::Applied { applied, skipped, contiguous_seq, .. } => {
            assert_eq!(applied, 0);
            assert_eq!(skipped, 3);
            assert_eq!(contiguous_seq, 3);
        }
        other => panic!("expected Applied, got {other:?}"),
    }
}

#[test]
fn test_ingest_rejects_gap() {
    let a = authority();
    let batch = shipped_of(&a);
    let mut r = EventStore::in_memory().unwrap();
    // ship seq 2,3 into an EMPTY replica (expects seq 1 first) -> a gap
    match r.ingest_batch(&batch[1..]).unwrap() {
        IngestOutcome::Rejected { contiguous_seq, reason, .. } => {
            assert_eq!(contiguous_seq, 0);
            assert!(reason.contains("gap"), "reason: {reason}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(r.get_all_events().unwrap().is_empty(), "a rejected gap writes nothing");
}

#[test]
fn test_ingest_rejects_tampered_payload() {
    let a = authority();
    let mut batch = shipped_of(&a);
    // corrupt a body but keep the recorded this_hash -> replay must diverge
    batch[0].body = "TAMPERED".to_string();
    let mut r = EventStore::in_memory().unwrap();
    match r.ingest_batch(&batch).unwrap() {
        IngestOutcome::Rejected { reason, .. } => {
            assert!(reason.contains("continuity/integrity"), "reason: {reason}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(r.get_all_events().unwrap().is_empty());
}

#[test]
fn test_ingest_is_atomic_on_midbatch_reject() {
    let a = authority();
    let mut batch = shipped_of(&a);
    // first event is valid, second is tampered: the WHOLE batch must roll back
    batch[1].body = "TAMPERED".to_string();
    let mut r = EventStore::in_memory().unwrap();
    match r.ingest_batch(&batch).unwrap() {
        IngestOutcome::Rejected { at_seq, .. } => assert_eq!(at_seq, 2),
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(
        r.get_all_events().unwrap().is_empty(),
        "the valid first event must not survive a later rejection (atomic batch)"
    );
}

#[test]
fn test_ingest_rejects_fork_on_shared_history() {
    // replica has its OWN seq 1; the authority ships a DIFFERENT seq 1.
    let mut r = EventStore::in_memory().unwrap();
    r.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "local version").unwrap();
    let mut a = EventStore::in_memory().unwrap();
    a.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "authoritative version").unwrap();

    match r.ingest_batch(&shipped_of(&a)).unwrap() {
        IngestOutcome::Rejected { reason, at_seq, .. } => {
            assert_eq!(at_seq, 1);
            assert!(reason.contains("fork"), "reason: {reason}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    // the replica's own event is untouched
    assert_eq!(r.get_all_events().unwrap()[0].body, "local version");
}

#[test]
fn test_contiguous_tip_stops_at_a_hole() {
    let s = authority(); // seq 1,2,3
    assert_eq!(s.contiguous_tip().unwrap().0, 3);
    // simulate external tampering that leaves a hole: a raw row at seq 5
    s.conn()
        .execute(
            "INSERT INTO event (seq,event_uuid,session_id,lineage_id,actor,kind,entity_id,parent_rev,body,body_ch,prev_hash,this_hash) \
             VALUES (5,'u5','s','l','a','fact_created','e9',NULL,'b','b','ph','th')",
            [],
        )
        .unwrap();
    assert_eq!(
        s.contiguous_tip().unwrap().0,
        3,
        "contiguous tip must stop at the hole (3), never jump to MAX(seq)=5"
    );
}

#[test]
fn test_ingest_rejects_unknown_kind_without_erroring() {
    // An unknown kind is adversarial / version-skew input: it must come back
    // as a structured Rejected (carrying a resume cursor), never a bare Err
    // or a panic - the same uniform channel as gap/fork/tamper.
    let a = authority();
    let mut batch = shipped_of(&a);
    batch[0].kind = "fact_teleported".to_string();
    let mut r = EventStore::in_memory().unwrap();
    match r.ingest_batch(&batch).unwrap() {
        IngestOutcome::Rejected { reason, at_seq, contiguous_seq, .. } => {
            assert_eq!(at_seq, 1);
            assert_eq!(contiguous_seq, 0);
            assert!(reason.contains("unknown event kind"), "reason: {reason}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(r.get_all_events().unwrap().is_empty(), "a rejected batch writes nothing");
}

#[test]
fn test_contiguous_tip_is_robust_to_injected_nonpositive_seq() {
    // Regression: a COUNT(x.seq <= e.seq) frontier assumed seqs start at 1, so
    // one injected seq <= 0 could mask a hole or sink a clean prefix. The
    // computation is now scoped to seq >= 1.
    let s = authority(); // dense 1,2,3
    // (a) a stray seq-0 row must NOT drop the clean 1..3 prefix to 0
    s.conn()
        .execute(
            "INSERT INTO event (seq,event_uuid,session_id,lineage_id,actor,kind,entity_id,parent_rev,body,body_ch,prev_hash,this_hash) \
             VALUES (0,'u0','s','l','a','fact_created','e0',NULL,'b','b','ph','th0')",
            [],
        )
        .unwrap();
    assert_eq!(s.contiguous_tip().unwrap().0, 3, "a seq-0 row must not sink a dense 1..3 prefix");
    // (b) with the seq-0 present, a hole above must STILL cap the frontier
    s.conn()
        .execute(
            "INSERT INTO event (seq,event_uuid,session_id,lineage_id,actor,kind,entity_id,parent_rev,body,body_ch,prev_hash,this_hash) \
             VALUES (5,'u5','s','l','a','fact_created','e9',NULL,'b','b','ph','th5')",
            [],
        )
        .unwrap();
    assert_eq!(
        s.contiguous_tip().unwrap().0,
        3,
        "the hole at seq 4 must still cap the frontier at 3, not jump to 5 via the seq-0 offset"
    );
}
