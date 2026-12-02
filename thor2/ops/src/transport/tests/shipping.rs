use super::*;

#[test]
fn test_ct_eq() {
    assert!(ct_eq(b"abc", b"abc"));
    assert!(!ct_eq(b"abc", b"abd"));
    assert!(!ct_eq(b"abc", b"ab"));
    assert!(ct_eq(b"", b""));
}

#[test]
fn test_authorized() {
    let mut h = HeaderMap::new();
    assert!(!authorized(&h, "tok"), "missing header is unauthorized");
    h.insert(header::AUTHORIZATION, "Bearer tok".parse().unwrap());
    assert!(authorized(&h, "tok"));
    assert!(!authorized(&h, "other"));
    assert!(!authorized(&h, ""), "an empty configured token never authorizes");

    let mut hl = HeaderMap::new();
    hl.insert(header::AUTHORIZATION, "bearer tok".parse().unwrap());
    assert!(authorized(&hl, "tok"), "bearer scheme is matched case-insensitively");
}

#[test]
fn run_receiver_refuses_an_empty_token() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("r.db");
    let err = run_receiver(&db, "127.0.0.1:0", String::new(), None);
    assert!(err.is_err(), "an empty shared secret must never open an endpoint");
}

fn seed_authority() -> (EventStore, Vec<String>) {
    let mut a = EventStore::in_memory().unwrap();
    let e1 = a.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first").unwrap();
    a.append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&e1.this_hash), "second").unwrap();
    a.append_event("s", "l", "act", EventKind::FactCreated, "e2", None, "third").unwrap();
    let hashes = a.get_all_events().unwrap().iter().map(|e| e.this_hash.clone()).collect();
    (a, hashes)
}

#[tokio::test]
async fn test_push_makes_replica_hash_identical() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let (applied, authority_hashes) = tokio::task::spawn_blocking(move || {
        let (authority, hashes) = seed_authority();
        let summary = push_once(&authority, &base, "secret", 2).unwrap();
        (summary.applied, hashes)
    })
    .await
    .unwrap();

    assert_eq!(applied, 3, "all three events must be applied");
    let replica_hashes: Vec<String> = {
        let s = replica.lock().unwrap();
        s.get_all_events().unwrap().iter().map(|e| e.this_hash.clone()).collect()
    };
    assert_eq!(replica_hashes, authority_hashes, "replica must be hash-identical to the authority");
    server.abort();
}

/// `covered_seq` must be what the receiver actually acknowledged
/// (`PushSummary::final_cursor`), never a fresh read of the local
/// store's tip taken after the ship has already returned - an event
/// written in that window was never sent, so counting it as covered
/// would let a later ship silently skip it forever. `sync.rs`'s `main`
/// calls exactly `ship_state::record_success(&db, summary.final_cursor)`
/// right after `push_once` returns; this reproduces that same two-call
/// sequence with a local write injected into the gap between them, and
/// proves the recorded state is immune to it.
#[tokio::test]
async fn covered_seq_ignores_an_event_written_after_the_ship_returns() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("shipper.db");
    {
        let mut seed = EventStore::new(&db).unwrap();
        let e1 = seed.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first").unwrap();
        seed.append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&e1.this_hash), "second").unwrap();
    }

    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let summary = {
        let db = db.clone();
        let base = base.clone();
        tokio::task::spawn_blocking(move || {
            let store = EventStore::open_existing(&db).unwrap();
            push_once(&store, &base, "secret", 256).unwrap()
        })
        .await
        .unwrap()
    };
    assert_eq!(summary.final_cursor, 2, "fixture sanity: both seeded events shipped and were acked");

    // The write `sync.rs` cannot see coming: it lands between `push_once`
    // returning and `ship_state::record_success` being called with the
    // value it returned.
    let mut store = EventStore::open_existing(&db).unwrap();
    store.append_event("s", "l", "act", EventKind::FactCreated, "e3", None, "third - written after the ship").unwrap();

    crate::ship_state::record_success(&db, summary.final_cursor).unwrap();
    let state = crate::ship_state::read(&db).expect("a successful ship must record its state");
    assert_eq!(
        state.covered_seq,
        Some(2),
        "covered_seq must be the receiver's own ack (2), not the local tip after a write the ship never sent (3)"
    );

    server.abort();
}

/// The defect this guards against: an hourly scheduled ship writing
/// "0 applied" into a log for weeks while the two stores are not related
/// at all. The loop can only ever see "nothing to send" here, so the
/// mismatch has to be caught before it, or it never gets reported.
#[tokio::test]
async fn a_receiver_ahead_of_us_is_refused_not_reported_as_a_clean_no_op() {
    // Replica holds a full chain; the "authority" is a fresh empty store.
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    {
        let (seeded, _) = seed_authority();
        let mut r = replica.lock().unwrap();
        for e in seeded.get_all_events().unwrap() {
            r.ingest_batch(&[e.to_shipped()]).unwrap();
        }
    }
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let err = tokio::task::spawn_blocking(move || {
        let empty = EventStore::in_memory().unwrap();
        push_once(&empty, &base, "secret", 10).map(|s| s.applied)
    })
    .await
    .unwrap();

    let msg = err.expect_err("shipping to a receiver that is ahead must fail loudly").to_string();
    assert!(
        msg.contains("AHEAD"),
        "the message must say the receiver is ahead, not just that nothing moved: {msg}"
    );
    server.abort();
}

/// The sibling defect: same height, different history. Nothing is left to
/// ship, so without this check it reads as a permanently healthy sync.
#[tokio::test]
async fn a_fork_at_the_same_height_is_refused_not_a_silent_success() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    {
        let (seeded, _) = seed_authority();
        let mut r = replica.lock().unwrap();
        for e in seeded.get_all_events().unwrap() {
            r.ingest_batch(&[e.to_shipped()]).unwrap();
        }
    }
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let err = tokio::task::spawn_blocking(move || {
        // Same number of events, different bodies, so the same height with
        // a different tip hash.
        let mut other = EventStore::in_memory().unwrap();
        let e1 = other
            .append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "DIFFERENT")
            .unwrap();
        other
            .append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&e1.this_hash), "also different")
            .unwrap();
        other
            .append_event("s", "l", "act", EventKind::FactCreated, "e2", None, "third but not the same")
            .unwrap();
        push_once(&other, &base, "secret", 10).map(|s| s.applied)
    })
    .await
    .unwrap();

    let msg = err.expect_err("a fork at equal height must fail loudly").to_string();
    assert!(
        msg.contains("DIFFERENT tip"),
        "the message must name the fork rather than report a clean no-op: {msg}"
    );
    server.abort();
}

/// Events that together weigh more than the receiver's request limit (about
/// 2 MiB) do not go in one shipment: a batch is cut by weight as well as by
/// count, so the receiver never answers 413 to the same batch, and the replica
/// ends identical.
#[tokio::test]
async fn a_backlog_heavier_than_the_receivers_request_limit_ships_in_several_batches() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let (summary, authority_hashes) = tokio::task::spawn_blocking(move || {
        let mut authority = EventStore::in_memory().unwrap();
        // Five events of about 600 KB each: three megabytes, far under 256 events.
        let body = "a long evaluation report ".repeat(24_000);
        for i in 0..5 {
            authority.append_event("s", "l", "act", EventKind::FactCreated, &format!("big{i}"), None, &body).unwrap();
        }
        let hashes: Vec<String> = authority.get_all_events().unwrap().iter().map(|e| e.this_hash.clone()).collect();
        (push_once(&authority, &base, "secret", DEFAULT_BATCH).unwrap(), hashes)
    })
    .await
    .unwrap();

    assert_eq!(summary.applied, 5);
    assert!(summary.batches >= 3, "three megabytes cannot go in one or two shipments of at most {MAX_BATCH_BYTES} bytes: {} batches", summary.batches);
    let replica_hashes: Vec<String> = replica.lock().unwrap().get_all_events().unwrap().iter().map(|e| e.this_hash.clone()).collect();
    assert_eq!(replica_hashes, authority_hashes);
    server.abort();
}

#[test]
fn a_batch_is_cut_by_weight_but_a_lone_heavy_event_still_ships() {
    let heavy = |seq: i64, bytes: usize| ShippedEvent {
        seq,
        session_id: "s".into(),
        lineage_id: "l".into(),
        actor: "a".into(),
        kind: "fact_created".into(),
        entity_id: format!("e{seq}"),
        parent_rev: None,
        body: "x".repeat(bytes),
        this_hash: "h".into(),
    };
    let events = vec![heavy(1, 400_000), heavy(2, 400_000), heavy(3, 400_000), heavy(4, 10)];
    assert_eq!(plan_batch(&events, 256), 2, "two of 400 KB fit, a third would pass the limit");
    assert_eq!(plan_batch(&events[3..], 256), 1);
    assert_eq!(plan_batch(&events, 1), 1, "the count cap still holds");
    let lone = vec![heavy(1, MAX_BATCH_BYTES * 3)];
    assert_eq!(plan_batch(&lone, 256), 1, "a lone event heavier than the limit still ships alone");
    assert_eq!(plan_batch(&[], 256), 0);
}

/// A re-ship applies nothing new - the exact defect a non-idempotent
/// shipper would show up as (a duplicated event, or a divergent replica).
#[tokio::test]
async fn test_push_twice_applies_nothing_the_second_time() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let second_applied = tokio::task::spawn_blocking(move || {
        let (authority, _) = seed_authority();
        let first = push_once(&authority, &base, "secret", 10).unwrap();
        assert_eq!(first.applied, 3);
        push_once(&authority, &base, "secret", 10).unwrap().applied
    })
    .await
    .unwrap();

    assert_eq!(second_applied, 0, "a re-ship must apply nothing");
    assert_eq!(replica.lock().unwrap().get_all_events().unwrap().len(), 3);
    server.abort();
}

/// The load-bearing refusal test: a shipment that does NOT connect to
/// what the replica already has (a gap - here, the replica never saw
/// event 1 at all) must be rejected outright, and it must leave the
/// replica exactly as it was - never a silently-created branch that
/// starts mid-chain.
#[tokio::test]
async fn test_non_contiguous_shipment_is_rejected_and_makes_no_branch() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "secret").await;

    let (authority, _hashes) = seed_authority();
    // Ship only events_since(1) - i.e. skip event 1 entirely - straight at
    // an empty replica, bypassing push_once's own cursor read so the gap
    // reaches the receiver exactly as a corrupt/lagging shipper would.
    let pending: Vec<ShippedEvent> = authority.events_since(1).unwrap().iter().map(|e| e.to_shipped()).collect();
    assert_eq!(pending.len(), 2, "events 2 and 3 - deliberately skipping event 1");

    let b = base.clone();
    let status = tokio::task::spawn_blocking(move || {
        // Built here, on the blocking pool: reqwest's blocking client
        // must never be constructed (or dropped) from inside an active
        // tokio async context - in debug builds it self-checks for that
        // exact misuse by building and dropping a throwaway runtime,
        // and dropping a runtime from an async context is what panics.
        let client = reqwest::blocking::Client::new();
        client
            .post(format!("{b}/sync/append"))
            .header(header::AUTHORIZATION, "Bearer secret")
            .json(&ShipRequest { events: pending })
            .send()
            .unwrap()
            .status()
    })
    .await
    .unwrap();

    assert_eq!(status, reqwest::StatusCode::CONFLICT, "a gap must be refused (409), not silently accepted");
    assert!(
        replica.lock().unwrap().get_all_events().unwrap().is_empty(),
        "nothing may be written when the batch does not connect - no branch, ever"
    );
    server.abort();
}

/// The other load-bearing refusal test: a wrong shared secret must be
/// rejected outright, and nothing may be ingested under it.
#[tokio::test]
async fn test_wrong_secret_is_rejected_and_ingests_nothing() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica.clone(), "right-secret").await;

    let result = tokio::task::spawn_blocking(move || {
        let (authority, _) = seed_authority();
        push_once(&authority, &base, "WRONG-secret", 10)
    })
    .await
    .unwrap();

    assert!(result.is_err(), "a wrong shared secret must fail the push");
    assert!(
        replica.lock().unwrap().get_all_events().unwrap().is_empty(),
        "nothing may be ingested under a wrong secret"
    );
    server.abort();
}

#[tokio::test]
async fn test_sync_status_reports_lag_when_replica_is_behind() {
    let replica_store = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica_store.clone(), "secret").await;

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("authority.db");
    {
        let mut a = EventStore::new(&db).unwrap();
        let e1 = a.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "first").unwrap();
        a.append_event("s", "l", "act", EventKind::FactRevised, "e1", Some(&e1.this_hash), "second").unwrap();
    }

    let b = base.clone();
    let status = tokio::task::spawn_blocking(move || sync_status(&db, Some((&b, "secret"))).unwrap())
        .await
        .unwrap();
    assert_eq!(status.local_contiguous_seq, 2);
    let remote = status.remote.expect("remote was requested").expect("receiver reachable");
    assert_eq!(remote.contiguous_seq, 0, "an empty replica reports seq 0 - fully behind");
    server.abort();
}

#[test]
fn sync_status_refuses_to_create_a_missing_store() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.db");
    assert!(sync_status(&missing, None).is_err(), "status must refuse a path with no store");
    assert!(!missing.exists(), "status must not create the store file");
}
