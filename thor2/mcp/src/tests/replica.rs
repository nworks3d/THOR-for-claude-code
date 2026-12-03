use super::*;

/// A tool server pointed at a read-only copy writes nothing, whichever
/// writing tool is called, and says so in one plain line.
#[tokio::test]
async fn every_writing_tool_on_a_read_only_copy_answers_with_one_plain_line_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("copy.db");
    let before = {
        let store = EventStore::new(&db).unwrap();
        store.get_all_events().unwrap().len()
    };
    thor_core::copy_mode::write_marker(&db, &thor_core::copy_mode::Marker::default()).unwrap();
    let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());

    let mut args = base_remember("copy-note");
    args.project = None;
    args.always = false;
    let replies = vec![
        called(srv.remember(Meta::new(), RawArgs::default(), Parameters(args))).await,
        called(srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "x".to_string(), reason: "no longer true here".to_string() }))).await,
        called(srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "x".to_string(), noise: false, place: None }))).await,
    ];
    for (reply, failed) in replies {
        assert_eq!(reply, READ_ONLY_COPY_LINE);
        assert!(reply.contains("read-only copy") && reply.contains("main computer"), "{reply}");
        assert!(failed, "nothing was saved, so the call is flagged as failed");
    }
    assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "a copy's log is never appended to");
}

/// A replica never appends a remembered fact to its own log: its chain would stop being a
/// prefix of the authority's and the next shipment would be refused as a fork, with no way
/// back except rebuilding the replica.
#[tokio::test]
async fn a_write_at_a_replica_is_queued_and_never_touches_its_own_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    let srv = replica(&path);

    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("from-the-road"))).await;
    assert!(reply.starts_with("queued for the main machine"), "{reply}");

    let stored = srv.get(Parameters(GetArgs { id: "from-the-road".to_string(), fired: None })).await;
    assert!(
        !stored.contains("\"id\""),
        "the replica must NOT hold the item - it was queued, not written: {stored}"
    );

    let queued = inbox::read_all(&path).unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].tool, "remember");
    assert_eq!(queued[0].args["id"], "from-the-road");
}

/// The round trip that matters: what the replica captured becomes a real
/// item at the authority, identical to one written there directly.
#[tokio::test]
async fn a_captured_write_replays_into_the_authority_as_a_normal_item() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    let captured_on = replica(&path);
    // The owner's go is witnessed where the authority will replay the call.
    let authority = server();
    captured_on.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("captured-then-real"))).await;

    let op = &inbox::read_all(&path).unwrap()[0];
    match authority.apply_captured(op).await {
        CapturedOutcome::Applied(text) => assert!(text.contains("stored 'captured-then-real'"), "{text}"),
        CapturedOutcome::NotApplied(text) => panic!("a valid capture must apply: {text}"),
    }

    let get_reply = authority.get(Parameters(GetArgs { id: "captured-then-real".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).expect(&get_reply);
    assert_eq!(item.id, "captured-then-real");
    assert_eq!(item.kind, ItemKind::Rule);
}

/// The gate is not skipped on the way in through the back door. A replica judges every
/// ground it can on the spot, so a rule with no falsifier is refused there and never
/// queued; a capture that still arrives with a problem (from an older replica) is refused
/// at the drain with its reason kept.
#[tokio::test]
async fn a_capture_the_gate_refuses_is_reported_with_its_reason_not_swallowed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    let mut bad = base_remember("no-falsifier-here");
    bad.falsifier = None;
    let on_the_spot = replica(&path).remember(Meta::new(), RawArgs::default(), Parameters(bad)).await;
    assert!(on_the_spot.starts_with("REFUSED") && on_the_spot.contains("falsifier"), "{on_the_spot}");
    assert!(!path.exists(), "a write refused on the spot is never queued");

    let mut bad = base_remember("no-falsifier-here");
    bad.falsifier = None;
    let op = InboxOp::new("remember", serde_json::to_value(&bad).unwrap());
    let authority = server();
    match authority.apply_captured(&op).await {
        CapturedOutcome::Applied(t) => panic!("the gate must refuse a rule with no falsifier: {t}"),
        CapturedOutcome::NotApplied(text) => {
            assert!(text.to_lowercase().contains("falsifier"), "the refusal must name what was wrong: {text}");
        }
    }
}

/// A capture from a newer replica must not be silently dropped, and must
/// not look like it applied either.
#[tokio::test]
async fn a_tool_this_build_does_not_know_is_reported_not_ignored() {
    let op = InboxOp::new("teleport", serde_json::json!({ "id": "x" }));
    match server().apply_captured(&op).await {
        CapturedOutcome::Applied(t) => panic!("an unknown tool must never count as applied: {t}"),
        CapturedOutcome::NotApplied(text) => assert!(text.contains("teleport"), "{text}"),
    }
}

/// Every tool that queues on a replica has a replay arm at the authority: a
/// call that queues but cannot be replayed is accepted and then lost.
#[tokio::test]
async fn every_replayable_tool_has_a_replay_arm() {
    let authority = server();
    for tool in crate::REPLAYABLE_TOOLS {
        let op = InboxOp::new(tool, serde_json::json!("not an argument object"));
        match authority.apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("{tool}: arguments that do not parse cannot apply: {t}"),
            CapturedOutcome::NotApplied(text) => {
                assert!(text.contains(&format!("do not parse as a {tool} call")), "{tool} has no replay arm: {text}");
            }
        }
    }
}

// ---- The neighbourhood toll, through the door the agent uses ---------
//
// `model::store` tests the toll itself. These tests reach the wiring it cannot: a root
// resolved at startup, carried on the server and handed to `declare_in` on every remember.

fn anchored_args(id: &str) -> RememberArgs {
    let mut a = base_remember(id);
    a.kind = "orientation".to_string();
    a.severity = None;
    a.always = false;
    a.targets = vec![TargetArg { kind: "path".to_string(), value: "noted.md".to_string() }];
    a.text = format!("something worth knowing about {id}");
    a
}

/// The toll fires for the agent's own `remember`: the root reaches the write, so a stale
/// neighbour on the same target is named and the write is refused. Without the root the
/// toll would stay silent, indistinguishable from a store with no rot in it. The stale fact
/// is written straight into the log (the trial refuses a false check at the write).
#[tokio::test]
async fn the_toll_reaches_the_agents_own_remember() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("noted.md"), "rewritten, and it says nothing of the sort\n").unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());
    seed_raw(&srv, &stale_neighbour("goes-stale"));

    // Now anything else on that same target is refused, by name.
    let refusal = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
    assert!(refusal.starts_with("REFUSED"), "the toll must fire through this door: {refusal}");
    assert!(refusal.contains("goes-stale"), "and name what to settle: {refusal}");

    let missing = srv.get(Parameters(GetArgs { id: "the-next-one".to_string(), fired: None })).await;
    assert!(!missing.contains("\"id\""), "nothing may be written when the toll refuses: {missing}");
}

/// A fact on noted.md whose own proof comes out false in a root where
/// noted.md was rewritten.
fn stale_neighbour(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Orientation,
        text: format!("something worth knowing about {id}: it says 'the old name'"),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "noted.md".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
        check: Some(Check::Contains { path: "noted.md".to_string(), literal: "the old name".to_string() }),
    }
}

/// The same call from a server that was never told where the code is goes straight
/// through: every session outside a checkout depends on that, and a toll firing there
/// would make the memory unwritable from anywhere but one directory. The stale neighbour
/// is written straight into the log, since a false check is never written through remember.
#[tokio::test]
async fn a_server_with_no_root_never_tolls_the_agent() {
    let srv = server();
    seed_raw(&srv, &stale_neighbour("goes-stale"));
    let second = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
    assert!(second.starts_with("stored "), "with no root there is nothing to check: {second}");
}

/// Replaying into a replica is refused: it would re-queue every capture into the file it
/// came from, forever, while reporting progress.
#[tokio::test]
async fn replaying_into_a_replica_is_refused_rather_than_re_queued() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    let srv = replica(&path);
    let op = InboxOp::new("remember", serde_json::json!({ "id": "x", "kind": "rule", "text": "t" }));
    match srv.apply_captured(&op).await {
        CapturedOutcome::Applied(t) => panic!("a replica must not replay: {t}"),
        CapturedOutcome::NotApplied(text) => assert!(text.contains("divert mode"), "{text}"),
    }
    assert!(!path.exists(), "the refused replay must not have queued anything");
}

// ----------------------------------------------------- tool annotations
