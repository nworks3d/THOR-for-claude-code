use super::*;

#[tokio::test]
async fn pin_adds_the_always_binding_and_it_shows_up() {
    let srv = server_knowing(&["some-project"]);
    let mut args = base_remember("pin-1");
    args.always = false;
    // A project, because a source-file anchor on a GLOBAL item is refused
    // by ground 19: it would fire in every repository that has a file by
    // that name. Real callers name the project; so does this fixture.
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/pin_test.rs".to_string() }];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reason = Some(owner_go("pin-1"));
    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-1".to_string(), because: reason })).await;
    assert!(reply.starts_with("pinned"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "pin-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.bindings.contains(&Binding::Always), "a pinned item must carry the Always binding: {item:?}");
    assert!(
        item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
        "pin must keep the item's other bindings, not replace them: {item:?}"
    );
}

// ----------------------------------- the pinned start block: the owner's rules

/// Fills the pinned block of 'some-project' until less than `room` bytes are left.
fn fill_pinned_block(srv: &ThorMcpServer, room: usize) {
    let mut store = srv.store.lock().unwrap();
    let mut n = 0;
    loop {
        let used = model::store::standing_block_use(&store, &["some-project".to_string()], false, 1).unwrap().first().map_or(0, |b| b.used);
        let used = used.max(model::item::standing_head_bytes());
        if model::item::STANDING_BLOCK_LIMIT_BYTES - used < room {
            return;
        }
        declare_filler(&mut store, &format!("fill-{n:03}"), 'w', n, vec![]);
        n += 1;
    }
}

/// Fills the overflow budget of 'some-project' (what the first prompt may carry) until less than
/// `room` bytes are left.
fn fill_overflow_budget(srv: &ThorMcpServer, room: usize) {
    let mut store = srv.store.lock().unwrap();
    let mut n = 0;
    loop {
        let used: usize = model::store::standing_block_use(&store, &["some-project".to_string()], false, 1)
            .unwrap()
            .first()
            .map_or(0, |b| b.overflow.iter().map(|(_, bytes)| bytes).sum());
        if model::item::HOOK_OUTPUT_LIMIT_BYTES.saturating_sub(used) < room {
            return;
        }
        declare_filler(&mut store, &format!("overflow-fill-{n:03}"), 'z', n, vec![model::store::OVERFLOW_PIN_TAG.to_string()]);
        n += 1;
    }
}

/// A pinned filler of 240 `fill` characters; fillers of two kinds differ in that character so they
/// do not read as copies of each other.
fn declare_filler(store: &mut EventStore, id: &str, fill: char, n: usize, tags: Vec<String>) {
    let item = model::item::Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("filler {n:03} {}", fill.to_string().repeat(240)),
        bindings: vec![Binding::Always],
        severity: None,
        project: Some("some-project".to_string()),
        tags,
        expires: None,
        key: None,
        falsifier: Some("the filler turns out to matter".to_string()),
        check: None,
    };
    model::store::declare(store, "seed", "seed", "owner", &item).unwrap();
}

/// A pin of a rule that names a place is refused, with nothing written, and says why.
#[tokio::test]
async fn a_pin_of_a_rule_bound_to_a_place_is_refused_and_says_why() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut args = base_remember("place-1");
    args.always = false;
    args.because = None;
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-1".to_string(), because: Some(short_go("place-1")) })).await;
    assert!(reply.starts_with("REFUSED"), "{reply}");
    assert!(reply.contains("arrives when it is needed") && reply.contains("hold in every conversation"), "{reply}");
    assert!(reply.contains("`because`") && reply.contains("20 characters"), "the way out is named: {reply}");
    assert!(!still_pinned(&srv, "place-1"), "nothing was written");
    // The same through remember and through revise.
    let mut pinned = base_remember("place-2");
    pinned.because = Some(short_go("place-2"));
    pinned.project = Some("some-project".to_string());
    pinned.targets = vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
    assert!(model::store::show(&srv.store.lock().unwrap(), "place-2").is_err(), "nothing was stored");
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "place-1".to_string(), because: Some(short_go("place-1")), always: Some(true), targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }]), ..Default::default() }))
        .await;
    assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
    // A pin with no place binding is not affected.
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("plain-1", "Keep every answer short and plain.", Some(&owner_go("plain-1"))))).await;
    assert!(reply.starts_with("stored"), "{reply}");
}

/// With `because` of 20 characters the place-bound pin is written, the reason is in the
/// history, and doctor lists it. A pin that already stands is left alone.
#[tokio::test]
async fn a_place_bound_pin_with_a_reason_is_written_and_kept_in_the_history() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut args = base_remember("place-3");
    args.always = false;
    args.because = None;
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_3.rs".to_string() }];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
    let reason = owner_go("place-3");
    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-3".to_string(), because: Some(reason.clone()) })).await;
    assert!(reply.starts_with("pinned"), "{reply}");
    let store = srv.store.lock().unwrap();
    let item = model::store::show(&store, "place-3").unwrap();
    assert!(item.bindings.contains(&Binding::Always) && model::store::is_place_reason_pin(&item), "{item:?}");
    let history = model::store::history(&store, "place-3").unwrap();
    assert!(history.iter().any(|r| r.because.as_deref() == Some(reason.as_str())), "the reason is in the history");
    let (place, overflow) = model::store::pin_exceptions(&store).unwrap();
    assert_eq!(place, vec![("place-3".to_string(), Some("some-project".to_string()))]);
    assert!(overflow.is_empty());
}

/// A pin that would not fit the full block is refused with the three steps in order.
#[tokio::test]
async fn a_pin_that_does_not_fit_the_full_block_is_refused_with_the_steps_in_order() {
    let (_dir, _db, srv) = unpin_fixture();
    fill_pinned_block(&srv, 300);
    fill_overflow_budget(&srv, 300);
    let text = format!("Hold the line on this: {}", "v".repeat(270));
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some(&owner_go("too-many"))))).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("overflow pins of project 'some-project'"), "{reply}");
    let (fold, down, owner) = (reply.find("(1) FOLD"), reply.find("(2) UNPIN OR RETRACT"), reply.find("(3) If none can go, ASK THE OWNER"));
    assert!(fold.is_some() && down > fold && owner > down, "{reply}");
    assert!(model::store::show(&srv.store.lock().unwrap(), "too-many").is_err(), "nothing was stored");
    // A reason that is not the owner's quoted message does not lift it.
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some("there is plenty of room for this one, really")))).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("the owner's"), "{reply}");
}

/// The owner's own go, checked by the hook, writes the pin as an overflow pin: out of the
/// block, kept for the first prompt. A quote nobody witnessed, or a piece of his message, does not.
#[tokio::test]
async fn the_owners_checked_go_writes_an_overflow_pin_and_an_unchecked_quote_does_not() {
    let (dir, db, srv) = unpin_fixture();
    fill_pinned_block(&srv, 300);
    let text = format!("Hold the line on this: {}", "v".repeat(270));
    let message = "Ja, overflow-1 mag in elk gesprek meekomen.";
    let transcript = dir.path().join("session.jsonl");
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let quote = format!("the owner said yes: \"{message}\"");
    serve::prompt_record::record(&db, "", message, serve::time::now_unix());
    let witness = |because: &str| {
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "overflow-1", "because": because }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        )
    };

    // Unchecked: the hook never saw it.
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("not one whole message of the last two the owner typed"), "an unwitnessed quote is only text: {reply}");
    // A piece of his message is not his message.
    let piece = "the owner said yes: \"Ja, zet overflow-1 maar vast\"";
    witness(piece);
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(piece)))).await;
    assert!(reply.starts_with("REFUSED"), "{reply}");
    assert!(model::store::show(&srv.store.lock().unwrap(), "overflow-1").is_err());

    // The whole message, witnessed.
    witness(&quote);
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
    assert!(reply.starts_with("stored"), "{reply}");
    let store = srv.store.lock().unwrap();
    let item = model::store::show(&store, "overflow-1").unwrap();
    assert!(model::store::is_overflow_pin(&item) && item.bindings.contains(&Binding::Always), "{item:?}");
    // Not counted in the block's bytes, named as an overflow pin (the hook delivers it at the
    // first prompt: see the serve hook test).
    let use_of = model::store::standing_block_use(&store, &["some-project".to_string()], false, 100).unwrap();
    let block = use_of.first().expect("the block");
    assert!(!block.largest.iter().any(|(id, _)| id == "overflow-1"), "not in the block: {block:?}");
    assert!(block.overflow.iter().any(|(id, _)| id == "overflow-1"), "{block:?}");
    let (_, overflow) = model::store::pin_exceptions(&store).unwrap();
    assert_eq!(overflow.len(), 1);
}

/// THE START BLOCK IS THE OWNER'S: no pin without his own whole message, through any of the
/// three tools; with it the pin is written (also when the block has room); an already pinned
/// note can still be revised.
#[tokio::test]
async fn a_pin_needs_the_owners_own_message_and_a_pinned_note_can_still_be_revised() {
    let (dir, db, srv) = unpin_fixture();
    // Without his words, through remember, pin and revise: refused, nothing written.
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("own-1", "Keep every answer short.", None))).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's") && reply.contains("repeat the call"), "{reply}");
    assert!(model::store::show(&srv.store.lock().unwrap(), "own-1").is_err(), "nothing was stored");
    let mut unpinned = plain_pin("own-2", "Keep every answer plain.", None);
    unpinned.always = false;
    unpinned.targets = vec![TargetArg { kind: "path".to_string(), value: "src/own_2.rs".to_string() }];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(unpinned)).await.starts_with("stored"));
    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some("I think it should come along in every conversation".to_string()) })).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
    let revise = ReviseArgs { id: "own-2".to_string(), always: Some(true), ..Default::default() };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
    assert!(!still_pinned(&srv, "own-2"), "nothing was written");

    // With his whole message, witnessed by the hook: written.
    let message = "Ja, laat own-2 maar in elk gesprek meekomen.";
    let transcript = dir.path().join("session.jsonl");
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let quote = format!("the owner said: \"{message}\"");
    serve::prompt_record::record(&db, "", message, serve::time::now_unix());
    serve::unpin_gate::witness(
        &db,
        &serde_json::json!({ "tool_input": { "id": "own-2", "because": quote }, "transcript_path": transcript.to_string_lossy() }),
        serve::time::now_unix(),
    );
    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some(quote) })).await;
    assert!(reply.starts_with("pinned"), "{reply}");
    assert!(still_pinned(&srv, "own-2"));

    // An already pinned note keeps being maintained without asking him again.
    let revise = ReviseArgs { id: "own-2".to_string(), text: Some("Keep every answer plain and short.".to_string()), ..Default::default() };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(still_pinned(&srv, "own-2"));
}

/// A caller cannot write the exception tags itself: a copy of them is dropped.
#[tokio::test]
async fn the_exception_tags_cannot_be_written_by_the_caller() {
    let (_dir, _db, srv) = unpin_fixture();
    fill_pinned_block(&srv, 300);
    fill_overflow_budget(&srv, 300);
    let text = format!("Hold the line on this: {}", "v".repeat(270));
    let mut args = plain_pin("forged-1", &text, Some(&owner_go("forged-1")));
    args.tags = vec![model::store::OVERFLOW_PIN_TAG.to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("(3) If none can go"), "{reply}");
}

#[tokio::test]
async fn unpin_removes_the_always_binding_but_keeps_the_rest() {
    let srv = server_knowing(&["some-project"]);
    let mut args = base_remember("unpin-1");
    args.always = true;
    args.project = Some("some-project".to_string()); // see the note in the pin test
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/unpin_test.rs".to_string() }];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-1".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
    assert!(reply.starts_with("unpinned"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "unpin-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(!item.bindings.contains(&Binding::Always), "unpin must remove the Always binding: {item:?}");
    assert!(
        item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
        "unpin must keep the item's other bindings: {item:?}"
    );
}

/// Why: unpinning an item whose ONLY binding is
/// Always would leave it with none at all - a Rule/Orientation with no
/// binding can never fire (see `model::gate::declare`, ground 1), so this
/// must refuse loudly rather than silently create a rule nothing can ever
/// trigger again.
#[tokio::test]
async fn unpin_that_would_empty_the_bindings_is_refused() {
    let srv = server();
    // base_remember is Always-bound only: no moments, no targets.
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("unpin-2"))).await.starts_with("stored"));

    let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-2".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
    assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
    assert!(reply.contains("no binding"), "expected the reason to name the empty-binding problem: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "unpin-2".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.bindings, vec![Binding::Always], "a refused unpin must change nothing");
}

#[tokio::test]
async fn pinning_an_already_pinned_item_is_idempotent() {
    let srv = server();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pin-2"))).await.starts_with("stored")); // already always: true

    let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-2".to_string(), because: None })).await;
    assert!(reply.contains("already pinned"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "pin-2".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.bindings, vec![Binding::Always], "pinning twice must never duplicate the binding");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert_eq!(events.len(), 1, "an idempotent pin must not append a redundant revision");
}

// --------------------------------------------------------------- lookup

/// ITEM 2: the creation is no maintenance. A pinned note made by mistake five days ago,
/// no check, no useful mark, can be retracted with a reason - and is listed.
#[tokio::test]
async fn a_pinned_note_created_five_days_ago_can_be_retracted_with_a_reason() {
    let (_dir, _db, srv) = unpin_fixture();
    let five_days_ago = serve::time::iso8601_from_unix(serve::time::now_unix() - 5 * 86_400);
    pinned_note(&srv, "mistake", &five_days_ago).await;
    let reply = try_retract(&srv, "mistake", "made by mistake, it was never meant to be a standing rule").await;
    assert!(reply.starts_with("retracted"), "{reply}");
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(model::store::unpin_line(&listed[0]).contains("no check and no recent use: mistake"), "{listed:?}");
    // A REAL revision a few days ago does count.
    pinned_note(&srv, "fold-a", "2026-01-01T00:00:00Z").await;
    dated_serving(&srv, &five_days_ago);
    let revised = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "fold-a".to_string(), text: Some("Sunday dinners start at six.".to_string()), ..Default::default() }))
        .await;
    assert!(revised.starts_with("revised"), "{revised}");
    let refused = try_retract(&srv, "fold-a", "made by mistake, it was never meant to be a standing rule").await;
    assert!(refused.starts_with("REFUSED") && refused.contains("revised in the last 30 days"), "{refused}");
}
