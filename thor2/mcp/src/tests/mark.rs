use super::*;

/// One real firing of `id`, recorded the way the hook records it - a
/// verdict needs something it fired on (see `mark`'s never-served
/// refusal).
fn fired_once(srv: &ThorMcpServer, id: &str) {
    let mut store = srv.store.lock().unwrap();
    serve::deliver::record_delivery_with_trigger(
        &mut store,
        "s",
        "l",
        "hook",
        "2026-09-26T00:00:00Z",
        &[id.to_string()],
        Some("a test call"),
    );
}

// --------------------------------------------- two-track fixtures

/// Why: doctor named four items
/// owed a judgement, all four retracted, and marking one moved the
/// counter. A debt payable with the dead is not a debt.
#[tokio::test]
async fn a_verdict_on_a_retracted_item_is_refused_and_records_nothing() {
    let srv = server_knowing(&["eten"]);
    let mut doomed = blank_report("weg-ermee");
    doomed.project = Some("eten".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(doomed)).await.starts_with("stored"));
    assert!(srv
        .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
            id: "weg-ermee".to_string(),
            reason: "toch niet waar gebleken".to_string(),
        }))
        .await
        .starts_with("retracted"));

    let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-ermee".to_string(), noise: true, place: None })).await;
    assert!(reply.contains("not live"), "{reply}");
    assert!(reply.contains("Nothing was recorded"), "{reply}");
}

/// A verdict on something that is gone is not a verdict: the debt could
/// be paid with the dead, which is what made the count worthless.
#[tokio::test]
async fn marking_a_retracted_item_is_refused_and_records_nothing() {
    let srv = server_knowing(&["eten"]);
    let mut args = blank_report("weg-hiermee");
    args.project = Some("eten".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
    assert!(srv
        .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
            id: "weg-hiermee".to_string(),
            reason: "wrong from the start".to_string(),
        }))
        .await
        .starts_with("retracted"));

    let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-hiermee".to_string(), noise: true, place: None })).await;
    assert!(reply.contains("not live"), "{reply}");
    assert!(reply.contains("Nothing was recorded"), "{reply}");
}

/// Storing a note again under a retracted id is a normal step; it must give
/// one live note, not an item with two current heads.
#[tokio::test]
async fn remember_after_a_retract_gives_one_live_item() {
    let srv = server_knowing(&["eten"]);
    let mut first = blank_report("weer-terug");
    first.project = Some("eten".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(first)).await.starts_with("stored"));
    assert!(try_retract(&srv, "weer-terug", "wrong at the time").await.starts_with("retracted"));

    let mut again = blank_report("weer-terug");
    again.project = Some("eten".to_string());
    again.text = "the corrected statement about the soup".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(again)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let store = srv.store.lock().unwrap();
    let heads = thor_core::cas::compute_head_sets(&store.get_all_events().unwrap());
    assert_eq!(heads["weer-terug"].heads.len(), 1);
    assert_eq!(model::store::show(&store, "weer-terug").unwrap().text, "the corrected statement about the soup");
}

/// `history` prints 12-character prefixes of revision hashes; the resolve
/// tool takes them, and refuses an unknown one with the head list.
#[tokio::test]
async fn resolve_takes_the_prefixes_history_prints() {
    let srv = server_knowing(&["eten"]);
    let mut first = blank_report("twee-koppen");
    first.project = Some("eten".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(first)).await.starts_with("stored"));
    // A second root under the same id, as two machines writing apart would leave.
    let (a, b) = {
        let mut store = srv.store.lock().unwrap();
        let mut other = model::store::show(&store, "twee-koppen").unwrap();
        other.text = "the other machine said it differently".to_string();
        let body = model::store::canonical_body(&other).unwrap();
        store.append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, "twee-koppen", None, &body).unwrap();
        let events = store.get_events_by_entity("twee-koppen").unwrap();
        (events[0].this_hash.clone(), events[1].this_hash.clone())
    };
    let call = |keep: String, discard: Vec<String>| ResolveArgs { id: "twee-koppen".to_string(), keep, discard, because: None };

    let unknown = srv.resolve(Meta::new(), RawArgs::default(), Parameters(call("deadbeef0000".to_string(), vec![b[..12].to_string()]))).await;
    assert!(unknown.contains("matches no current head"), "{unknown}");
    assert!(unknown.contains(&a[..12]) && unknown.contains(&b[..12]), "{unknown}");

    let reply = srv.resolve(Meta::new(), RawArgs::default(), Parameters(call(a[..12].to_string(), vec![b[..12].to_string()]))).await;
    assert!(reply.starts_with("resolved"), "{reply}");
    let store = srv.store.lock().unwrap();
    let heads = thor_core::cas::compute_head_sets(&store.get_all_events().unwrap());
    assert_eq!(heads["twee-koppen"].heads.len(), 1);
}

    #[tokio::test]
async fn mark_is_queryable_immediately_after_the_write() {
    let srv = server();
    // NOT `base_remember`'s own default (Always-bound, i.e. pinned): a
    // pinned item now refuses `mark` outright (see the pinned-mark tests
    // below), so this needs a trigger-bound item to exercise what this
    // test is actually about.
    let mut args = base_remember("mark-1");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "mark-1");
    let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "mark-1".to_string(), noise: false, place: None })).await;
    assert!(reply.contains("marked useful: mark-1"), "{reply}");

    let store = srv.store.lock().unwrap();
    assert!(serve::usefulness::ever_marked_useful(&store).contains("mark-1"));
}

// ------------------------------------------------- mark on a pinned item

/// A PINNED NOTE IS RE-READ, NEVER CALLED NOISE. `serve::decay::
/// DecayContext::is_stale` ignores every noise mark on an `Always`-bound
/// item, and a noise mark would be a way to say "unpin this" without the
/// owner. The refusal names the two honest exits (revise the text, tell the
/// owner) and says not to unpin it oneself; nothing is written.
#[tokio::test]
async fn a_noise_mark_on_a_pinned_item_is_refused_and_writes_nothing() {
    let srv = server();
    // base_remember is Always-bound by default (see the pin/unpin tests above).
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-1"))).await;
    fired_once(&srv, "pinned-mark-1");

    let reply = srv
        .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-1".to_string(), noise: true, place: None }))
        .await;
    assert!(reply.starts_with("pinned:"), "{reply}");
    assert!(reply.contains("pinned-mark-1"), "{reply}");
    assert!(reply.contains("mcp__thor__revise"), "must point at correcting the text: {reply}");
    assert!(reply.contains("tell the owner") && reply.contains("do not unpin it yourself"), "must not suggest an unpin: {reply}");

    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("pinned-mark-1").unwrap();
    assert!(
        events.iter().all(|e| e.kind != thor_core::event_store::EventKind::ItemMarkedNoise),
        "a pinned item must receive no noise event at all: {events:?}"
    );
}

/// THE RE-READ ANSWER: a useful mark on a pinned note says it is still right
/// and still needed at every start. It is recorded, and the note stays pinned.
#[tokio::test]
async fn a_useful_mark_on_a_pinned_item_is_recorded_and_leaves_it_pinned() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-3"))).await;
    fired_once(&srv, "pinned-mark-3");

    let reply = srv
        .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-3".to_string(), noise: false, place: None }))
        .await;
    assert!(reply.contains("marked useful: pinned-mark-3"), "{reply}");
    assert!(reply.contains("stays pinned"), "{reply}");
    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("pinned-mark-3").unwrap();
    assert!(events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful), "{events:?}");
    let item = model::store::show(&store, "pinned-mark-3").unwrap();
    assert!(item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)), "a mark never unpins");
}

/// THE OTHER HALF: a trigger-bound item is unaffected by the refusal
/// above - `mark` still writes exactly as it always has.
#[tokio::test]
async fn marking_a_trigger_bound_item_still_writes() {
    let srv = server();
    let mut args = base_remember("trigger-mark-1");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "trigger-mark-1");

    let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "trigger-mark-1".to_string(), noise: false, place: None })).await;
    assert!(reply.contains("marked useful: trigger-mark-1"), "{reply}");
}

/// THE REPEAT MAP MUST STAY UNTOUCHED by the pinned branch specifically:
/// a second noise call reaches the SAME pinned refusal again, never
/// "already judged this session" - proving the first call never wrote into
/// `mark_history`.
#[tokio::test]
async fn refusing_noise_on_a_pinned_item_twice_never_reads_as_a_repeat() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-2"))).await;
    fired_once(&srv, "pinned-mark-2");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
    assert!(first.starts_with("pinned:"), "{first}");

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
    assert!(second.starts_with("pinned:"), "the repeat map must not have recorded the first call: {second}");
    assert!(!second.contains("already judged"), "{second}");
}

// ------------------------------------------------------ noise per place

fn fired_here_at(srv: &ThorMcpServer, id: &str, trigger: &str) {
    let mut store = srv.store.lock().unwrap();
    serve::deliver::record_delivery_with_trigger(
        &mut store,
        NO_SESSION,
        "l",
        "hook",
        "2026-11-20T00:00:00Z",
        &[id.to_string()],
        Some(trigger),
    );
}

/// The mark takes the place from where the item last fired in the marking
/// session, says so, and two such marks silence it at that place only.
#[tokio::test]
async fn a_noise_mark_takes_the_place_the_item_last_fired_at_in_this_session() {
    let db = tempfile::tempdir().unwrap();
    let db_path = db.path().join("t.db");
    {
        // Seeded through the owner's own path: filing into a collection
        // nobody has named is refused at the agent door on purpose.
        let mut store = EventStore::new(&db_path).unwrap();
        let seed = model::item::Item {
            id: "seed-some-project".to_string(),
            kind: Kind::Report,
            text: "the owner named the collection 'some-project'".to_string(),
            bindings: Vec::new(),
            severity: None,
            project: Some("some-project".to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
    }
    let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
    let mut args = base_remember("placed-1");
    args.always = false;
    args.project = Some("some-project".to_string());
    args.targets = vec![
        TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() },
        TargetArg { kind: "path".to_string(), value: "src/quiet.rs".to_string() },
    ];
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(!stored.to_lowercase().contains("refus"), "{stored}");
    fired_here_at(&srv, "placed-1", "src/noisy.rs");

    let first = srv
        .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
        .await;
    assert!(first.contains("marked noise: placed-1 at path:src/noisy.rs"), "{first}");
    assert!(first.contains("one more noise mark for path:src/noisy.rs silences it there"), "{first}");

    // A second SESSION (fresh server, same store) marks it at the same place.
    let second_session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
    let second = second_session
        .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
        .await;
    assert!(second.contains("no longer shown for path:src/noisy.rs"), "{second}");

    let store = EventStore::new(&db_path).unwrap();
    let decay = serve::decay::DecayContext::load(&store);
    let item = model::store::show(&store, "placed-1").unwrap();
    let touching = |path: &str| {
        let mut input = serve::input::ServeInput::default();
        input.add_file(path);
        input
    };
    assert!(decay.is_stale_at(&item, &touching("src/noisy.rs")), "silenced at the place it was marked at");
    assert!(!decay.is_stale_at(&item, &touching("src/quiet.rs")), "still served at its other place");
    assert!(!decay.is_stale(&item));
}

/// An item that fired nowhere this session records no place: the mark counts
/// for everywhere, exactly as before, and the reply says how to name one.
#[tokio::test]
async fn a_noise_mark_with_no_place_to_name_counts_for_everywhere() {
    let srv = server_knowing(&["some-project"]);
    let mut args = base_remember("placeless-1");
    args.always = false;
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "placeless-1"); // fired in session "s", not this one
    let reply = srv
        .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placeless-1".to_string(), noise: true, place: None }))
        .await;
    assert!(reply.contains("marked noise: placeless-1 (no place of its own"), "{reply}");
    assert!(reply.contains("place:"), "{reply}");
}

/// A place the marker names must be one of the item's own; a stranger is refused.
#[tokio::test]
async fn a_named_place_must_be_one_of_the_items_own() {
    let srv = server_knowing(&["some-project"]);
    let mut args = base_remember("named-1");
    args.always = false;
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "named-1");
    let refused = srv
        .mark(
            Meta::new(),
            RawArgs::default(),
            Parameters(MarkArgs { id: "named-1".to_string(), noise: true, place: Some("src/elsewhere.rs".to_string()) }),
        )
        .await;
    assert!(refused.contains("not one of the places") && refused.contains("path:src/noisy.rs"), "{refused}");
    let ok = srv
        .mark(
            Meta::new(),
            RawArgs::default(),
            Parameters(MarkArgs { id: "named-1".to_string(), noise: false, place: Some("src\\noisy.rs".to_string()) }),
        )
        .await;
    assert!(ok.contains("marked useful: named-1 at path:src/noisy.rs"), "{ok}");
}

/// The noise side, end to end through the tool: two judgements take an
/// item off the injection surfaces while leaving it in lookup. This is the
/// only signal that retires anything (a serving count never does) - see
/// `serve::decay`.
///
/// TWO SEPARATE SERVER INSTANCES ON PURPOSE, sharing one on-disk store -
/// standing in for two different Claude Code sessions, which is the real
/// shape a decaying item's history takes (`serve::decay`'s own doc
/// comment: the owner's 182 real noise judgements accumulated across many
/// sessions, not one). Reusing the SAME instance for both marks would
/// test the wrong thing now: one session giving the identical verdict
/// twice is exactly the accident `mark`'s own per-process dedup exists to
/// catch (see `a_repeated_identical_verdict_this_session_writes_nothing_
/// and_says_so` above), and would no longer write a second event at all.
#[tokio::test]
async fn two_noise_judgements_retire_an_item_but_leave_it_findable() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("decay.db");
    {
        // Seeded through the owner's own path, same as `server_knowing`:
        // filing into a collection nobody has named is refused at the
        // agent door on purpose, so the fixture opens it directly.
        let mut store = EventStore::new(&db_path).unwrap();
        let seed = model::item::Item {
            id: "seed-some-project".to_string(),
            kind: Kind::Report,
            text: "the owner named the collection 'some-project'".to_string(),
            bindings: Vec::new(),
            severity: None,
            project: Some("some-project".to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
    }
    let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
    // A TARGET-bound rule on purpose: an Always-bound one is exempt from
    // decay by design (a pin is the owner's own standing choice), so
    // using the pinned fixture here would assert against the exemption
    // rather than against the noise signal.
    let mut args = base_remember("noisy-1");
    args.always = false;
    args.project = Some("some-project".to_string()); // see the note in the pin test
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "noisy-1");
    for _ in 0..serve::decay::NOISE_MARKS_BEFORE_STALE {
        // A fresh server per verdict: a different SESSION judging the
        // same item once, never the same session asked twice.
        let session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        let reply = session.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "noisy-1".to_string(), noise: true, place: None })).await;
        assert!(reply.contains("marked noise"), "{reply}");
    }
    {
        let store = EventStore::new(&db_path).unwrap();
        let decay = serve::decay::DecayContext::load(&store);
        let item = model::store::show(&store, "noisy-1").unwrap();
        assert!(
            decay.is_stale(&item),
            "two judgements from different sessions must retire it from the injection surfaces"
        );
    }
    let found = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("noisy-1".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(found.contains("noisy-1"), "and it must stay findable via lookup: {found}");
}

/// Why: Measured: a verdict replayed from a stale
/// debt list repeated an identical noise verdict already given earlier in
/// the same session, and the item was retired by an accident of
/// bookkeeping - two noise marks with no mark of usefulness between them
/// retire an item from every injection surface, and the first one had
/// already fired. The store cannot see this itself: every write through
/// this in-process server carries no session hint, so the session id "mcp", so only
/// the process asking a second time can know it already asked once.
#[tokio::test]
async fn a_repeated_identical_verdict_this_session_writes_nothing_and_says_so() {
    let srv = server();
    // NOT `base_remember`'s own default (Always-bound): see the pinned-
    // mark tests below for why a pinned item no longer belongs in a
    // fixture that means to exercise a real write.
    let mut args = base_remember("repeat-noise");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "repeat-noise");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
    assert!(first.contains("marked noise"), "{first}");
    // No `_meta` here, so the writer's own check already knows this call is a side door.
    assert!(first.contains("will NOT count") && first.contains("no toolUseId") && first.contains("mark tool yourself"), "{first}");
    assert!(!first.contains("is the one that counts"), "{first}");

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
    assert!(second.contains("already judged noise this session"), "{second}");
    assert!(second.contains("event seq"), "the earlier verdict's own seq must be named: {second}");
    assert!(second.contains("not counted again"), "{second}");

    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("repeat-noise").unwrap();
    let noise_events =
        events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
    assert_eq!(noise_events, 1, "the repeat must not have written a second noise event");
}

/// A revise that changes what a rule says sets this session's earlier
/// verdict on it aside: the revise reply says so, and the verdict can be
/// given again.
#[tokio::test]
async fn a_revise_after_a_mark_says_the_verdict_is_set_aside_and_a_new_mark_is_accepted() {
    let srv = server();
    let mut args = base_remember("revised-after-mark");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "revised-after-mark-command".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "revised-after-mark");
    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
    assert!(first.contains("marked useful"), "{first}");

    let revised = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "revised-after-mark".to_string(),
            append: Some(" and a little more".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(revised.starts_with("revised"), "{revised}");
    assert!(revised.contains("set aside") && revised.contains("give it again with mark"), "{revised}");

    let again = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
    assert!(again.contains("marked useful") && again.contains("SET ASIDE"), "{again}");
    assert!(!again.contains("not counted again"), "{again}");
}

/// The reply to a verdict only promises what is true: a side door is told
/// it will not count; a call seen or not yet on disk is told the end-of-turn
/// check still has to confirm it.
#[test]
fn the_mark_reply_promises_only_what_the_writers_own_check_shows() {
    let att = |inflight: &str, why: Option<&str>| model::store::Att {
        tool_use_id: None,
        args_sha256: String::new(),
        session_hint: None,
        inflight: Some(inflight.to_string()),
        side_door: why.map(str::to_string),
        unpin: None,
    };
    let door = verdict_standing(&att(model::store::INFLIGHT_SIDE_DOOR, Some("two different calls under one id")));
    assert!(door.contains("will NOT count") && door.contains("two different calls under one id"), "{door}");
    assert!(door.contains("THOR mark tool yourself"), "{door}");
    for inflight in [model::store::INFLIGHT_SEEN, model::store::INFLIGHT_UNSEEN] {
        let open = verdict_standing(&att(inflight, None));
        assert!(open.contains("end-of-turn check still has to confirm") && !open.contains("NOT"), "{open}");
    }
}

/// A verdict the Stop set aside counts for nothing, so giving it again is
/// not a repeat: it is written again and the reply says why.
#[tokio::test]
async fn a_verdict_that_was_set_aside_can_be_given_again_and_the_reply_says_why() {
    let srv = server();
    let mut args = base_remember("set-aside-noise");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "set-aside-command".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "set-aside-noise");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
    assert!(first.contains("marked noise"), "{first}");
    let seq: i64 = first.rsplit("event seq ").next().unwrap().trim_end_matches(')').parse().unwrap();

    {
        let mut store = srv.store.lock().unwrap();
        // A fixture event written raw: a test holds no THOR actor token.
        let body = serde_json::json!({
            "event_seq": seq,
            "attested": false,
            "session": "mcp",
            "agent_id": null,
            "why": "not an attested THOR call: two different calls under one id",
        })
        .to_string();
        store
            .append_event(
                "mcp",
                "mcp",
                model::store::ATTESTER_ACTOR,
                thor_core::event_store::EventKind::GateStoodAside,
                "set-aside-noise",
                None,
                &body,
            )
            .unwrap();
    }

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
    assert!(second.contains("marked noise"), "a set-aside verdict is givable again: {second}");
    assert!(second.contains("SET ASIDE") && second.contains("two different calls under one id"), "{second}");
    assert!(!second.contains("not counted again"), "{second}");

    let third = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
    assert!(third.contains("not counted again"), "the fresh verdict is a normal one again: {third}");
}

/// An item judged earlier in a long session that fires many more times is owed a verdict again,
/// and the second `mark` must be accepted so the debt can be paid down in that same session.
/// `serve::usefulness::JUDGEMENT_DEBT_AFTER` (40) sessions
/// served the item since the earlier verdict's own event seq (once per
/// session) is enough to write the verdict again, with a reply
/// that says why.
#[tokio::test]
async fn a_repeated_identical_verdict_is_written_again_once_it_fired_enough_more_times() {
    let srv = server();
    let mut args = base_remember("owed-again");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "owed-again-command".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "owed-again");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
    assert!(first.contains("marked noise"), "{first}");

    {
        let mut store = srv.store.lock().unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["owed-again".to_string()]);
        }
    }

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
    assert!(
        second.starts_with("judged noise again: it fired"),
        "must open with the owed-again note, before the normal reply text: {second}"
    );
    assert!(
        second.contains(&format!("it fired in {} more sessions since this session's earlier verdict", serve::usefulness::JUDGEMENT_DEBT_AFTER)),
        "{second}"
    );
    assert!(second.contains("event seq"), "must name the earlier verdict's own seq: {second}");
    assert!(second.contains("marked noise"), "the normal reply text must still follow: {second}");

    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("owed-again").unwrap();
    let noise_events =
        events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
    assert_eq!(noise_events, 2, "owed again means written again: a second noise event must land");
}

/// THE BOUNDARY: one firing short of `JUDGEMENT_DEBT_AFTER` still refuses
/// exactly as before - "40 more times" has to mean AT LEAST 40, not
/// merely more than zero.
#[tokio::test]
async fn a_repeated_identical_verdict_one_short_of_the_threshold_still_refuses() {
    let srv = server();
    let mut args = base_remember("not-owed-again");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "not-owed-again-command".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "not-owed-again");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
    assert!(first.contains("marked noise"), "{first}");

    {
        let mut store = srv.store.lock().unwrap();
        for i in 0..(serve::usefulness::JUDGEMENT_DEBT_AFTER - 1) {
            serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["not-owed-again".to_string()]);
        }
    }

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
    assert!(second.contains("already judged noise this session"), "{second}");
    assert!(second.contains("not counted again"), "{second}");
    assert!(!second.starts_with("judged noise again"), "one short of the threshold is not owed again: {second}");

    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("not-owed-again").unwrap();
    let noise_events =
        events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
    assert_eq!(noise_events, 1, "one short of the threshold must not write a second noise event");
}

/// The other half: a DIFFERENT verdict this session is written exactly as
/// it always was, and the reply names the one it supersedes so a reader
/// is never left wondering which of two judgements this session actually
/// made stands in history.
#[tokio::test]
async fn a_different_verdict_this_session_is_written_and_names_the_earlier_one() {
    let srv = server();
    // NOT `base_remember`'s own default (Always-bound): see the pinned-
    // mark tests below for why a pinned item no longer belongs in a
    // fixture that means to exercise a real write.
    let mut args = base_remember("change-of-mind");
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    fired_once(&srv, "change-of-mind");

    let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: false, place: None })).await;
    assert!(first.contains("marked useful"), "{first}");

    let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: true, place: None })).await;
    assert!(second.contains("marked noise"), "a different verdict must still be written: {second}");
    assert!(second.contains("this session's earlier useful"), "{second}");
    assert!(second.contains("event seq"), "{second}");
    assert!(
        second.contains("the later verdict is the one that stands"),
        "{second}"
    );

    let store = srv.store.lock().unwrap();
    let events = store.get_events_by_entity("change-of-mind").unwrap();
    let useful_events =
        events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful).count();
    let noise_events =
        events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
    assert_eq!((useful_events, noise_events), (1, 1), "both verdicts must be in history, neither swallowed");
}

/// The map is per PROCESS, never persisted and never shared - a fresh
/// `ThorMcpServer` (standing in for a fresh Claude Code session, which is
/// what a real process boundary here actually is) has no memory of a
/// verdict a different instance wrote, even for the identical id, and
/// writes again exactly as a genuinely first judgement would.
#[tokio::test]
async fn a_fresh_server_instance_has_no_memory_of_another_ones_verdicts() {
    // NOT `base_remember`'s own default (Always-bound): see the pinned-
    // mark tests below for why a pinned item no longer belongs in a
    // fixture that means to exercise a real write.
    fn trigger_bound(id: &str) -> RememberArgs {
        let mut args = base_remember(id);
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        args
    }

    let srv1 = server();
    srv1.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
    fired_once(&srv1, "fresh-process-1");
    let on_first = srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
    assert!(on_first.contains("marked useful"), "{on_first}");
    let repeat_same_instance =
        srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
    assert!(repeat_same_instance.contains("already judged"), "{repeat_same_instance}");

    let srv2 = server();
    srv2.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
    fired_once(&srv2, "fresh-process-1");
    let on_fresh_instance =
        srv2.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
    assert!(
        on_fresh_instance.contains("marked useful"),
        "a fresh process must write again, not remember another instance's verdict: {on_fresh_instance}"
    );
    assert!(!on_fresh_instance.contains("already judged"), "{on_fresh_instance}");
}

// --------------------------------------------------------------- status
