use super::*;

/// The tool says an Orientation with no binding is refused, so it is: the
/// same call that a Rule gets refused for.
#[tokio::test]
async fn an_orientation_with_no_binding_is_refused_through_the_tool() {
    let srv = server();
    let mut args = base_remember("unbound-orientation");
    args.kind = "orientation".to_string();
    args.severity = None;
    args.always = false;
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("REFUSED") && reply.contains("Orientation with no binding"), "{reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "nothing is written on a refusal");
}

/// A costly rule bound only to a project name reaches no tool call.
#[tokio::test]
async fn a_costly_rule_bound_only_to_a_project_is_refused_through_the_tool() {
    let srv = server_knowing(&["acme"]);
    let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
    let mut args = base_remember("project-only-costly");
    args.severity = Some("costly".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "project".to_string(), value: "acme".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("REFUSED") && reply.contains("only binding is the project name"), "{reply}");
    assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");
}

/// A token in a note is refused for remember and for revise, the reply
/// never says it back, and nothing is written.
#[tokio::test]
async fn a_token_in_a_note_is_refused_through_remember_and_revise_and_never_echoed() {
    let srv = server_knowing(&["acme"]);
    let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
    let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));

    let mut args = base_remember("leaky-remember");
    args.kind = "report".to_string();
    args.project = Some("acme".to_string());
    args.severity = None;
    args.always = false;
    args.tags = vec![];
    args.falsifier = None;
    args.text = format!("deploys log in with {token}");
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
    assert!(!reply.contains(&token), "{reply}");
    assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");

    stored(&srv, "clean-note", "the deploy token lives in the GH_TOKEN variable").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clean-note".to_string(),
            append: Some(format!("it is {token}")),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
    assert!(!reply.contains(&token), "{reply}");
    assert_eq!(body(&srv, "clean-note").await, "the deploy token lives in the GH_TOKEN variable");
}

#[tokio::test]
async fn a_refused_remember_is_loud_and_writes_nothing() {
    // Named after the defect it prevents: a Rule with no falsifier must
    // be refused with the reason visible in the reply, and the store
    // must stay completely empty - never a silent partial write.
    let srv = server();
    let mut args = base_remember("no-falsifier-1");
    args.falsifier = None;
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
    assert!(reply.contains("falsifier"), "expected the reason to name the missing field: {reply}");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
}

#[tokio::test]
async fn a_refused_revise_that_drops_a_field_is_loud_and_writes_nothing() {
    // `tags` is not the fixture field for this test: it
    // carries the same "omit keeps, empty clears" convention as
    // severity/project/expires/key/falsifier/check - see the
    // tags-clearing tests below - so an explicit empty list is a
    // deliberate clear, not a silent drop, and there is no way to reach ground 9
    // through `tags` from this crate at all.
    // `bindings` is the one field with no legitimate clear (an
    // item with zero bindings can never fire, so there is nothing a
    // deliberate empty would even mean), so this test uses it.
    //
    // The fixture is an Orientation, not a Rule: `gate::declare`'s own
    // "a Rule with no binding can never fire" ground would refuse a
    // bindings-empty RULE before ground 9 ever got a turn, proving the
    // wrong ground fired.
    let srv = server();
    let mut args = base_remember("drop-bindings-1");
    args.kind = "orientation".to_string();
    // Ground 9 is what this test is about, so keep ground 11 out of it: a
    // heavy rule that loses its no-literal tag is refused for the teeth
    // question first, and the bindings message never gets a turn.
    args.severity = Some("house_style".to_string());
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(stored.starts_with("stored"), "fixture setup must succeed: {stored}");

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "drop-bindings-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: None,
        check_path: None,
        check_literal: None,
        check_literals: vec![],
        check_exempt: vec![],
        // Naming any one of the three replaces the WHOLE binding list
        // (see `moments`' own doc comment on `ReviseArgs`) - all three
        // empty/false drops the fixture's only binding (Always),
        // exactly the ground-9 shape this test is about.
        moments: Some(vec![]),
        targets: Some(vec![]),
        always: Some(false),
        clear_severity: false,
        clear_project: false,
        clear_expires: false,
        clear_key: false,
        clear_falsifier: false,
        clear_check: false,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
    };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
    assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
    assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert_eq!(events.len(), 1, "a refused revise must append nothing beyond the original declare");
}

// ------------------------------------------------- notes that read a file

#[tokio::test]
async fn remember_then_get_round_trips() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("round-trip-1"))).await;
    assert!(reply.contains("stored 'round-trip-1'"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "round-trip-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap_or_else(|e| panic!("get must return valid JSON: {get_reply}: {e:?}"));
    assert_eq!(item.id, "round-trip-1");
    assert_eq!(item.kind, ItemKind::Rule);
    assert_eq!(item.severity, Some(ItemSeverity::Irreversible));
}

/// FIELD DEFECT 4: the evaluation said "`get` shows where it
/// fired", and `get` showed no place at all. With `fired: true` it shows
/// the item's newest firings in THIS session - when, and the command or
/// file it fired on - and never another session's; without it, the item
/// alone, exactly as before.
#[tokio::test]
async fn get_with_fired_shows_where_the_item_fired_in_this_session() {
    let srv = server().with_session(serve::teeth::SessionCtx { session_id: Some(FIXTURE_SESSION.to_string()), ..Default::default() });
    {
        let mut s = srv.store.lock().unwrap();
        let item = Item {
            id: "fired-1".to_string(),
            kind: ItemKind::Rule,
            text: "Run the demo linter before `demo-release`.".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "demo-release".to_string() }],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the demo linter turns out to be optional".to_string()),
            check: None,
        };
        model::store::declare(&mut s, "s", "l", "t", &item).unwrap();
        let ids = ["fired-1".to_string()];
        serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:00:00Z", &ids, Some("demo-release --dry-run"));
        serve::deliver::record_delivery_with_trigger(&mut s, "other-session", "other-session", "hook", "2026-10-01T15:01:00Z", &ids, Some("demo-release elsewhere"));
        serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:02:00Z", &ids, None);
    }
    let plain = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: None })).await;
    assert!(serde_json::from_str::<Item>(&plain).is_ok() && !plain.contains("WHERE IT FIRED"), "{plain}");
    let reply = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: Some(true) })).await;
    assert!(reply.contains(&format!("WHERE IT FIRED in this session ({FIXTURE_SESSION}): 2 time(s)")), "{reply}");
    let newest = reply.find("2026-10-01T15:02:00Z").expect("the newest firing");
    let older = reply.find("2026-10-01T15:00:00Z: 'demo-release --dry-run'").expect("the older one, with its command");
    assert!(newest < older, "newest first: {reply}");
    assert!(reply.contains(model::store::FIRED_WITHOUT_TRIGGER), "{reply}");
    assert!(!reply.contains("elsewhere"), "another session's firing is not this one's: {reply}");
}

#[tokio::test]
async fn get_on_an_unknown_id_is_a_plain_error_not_a_blank_success() {
    let srv = server();
    let reply = srv.get(Parameters(GetArgs { id: "does-not-exist".to_string(), fired: None })).await;
    assert!(!reply.trim().is_empty(), "a missing id must produce an honest message, not a blank reply");
    assert!(reply.contains("does-not-exist"), "{reply}");
}

// ---------------------------------------------------------------- revise

#[tokio::test]
async fn revise_updates_text_and_keeps_untouched_fields() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("revise-1"))).await;

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "revise-1".to_string(),
        text: Some("never force-push to main, ever".to_string()),
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: None,
        check_path: None,
        check_literal: None,
        check_literals: vec![],
        check_exempt: vec![],
        moments: None,
        targets: None,
        always: None,
        clear_severity: false,
        clear_project: false,
        clear_expires: false,
        clear_key: false,
        clear_falsifier: false,
        clear_check: false,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
    };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
    assert!(reply.starts_with("revised"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "revise-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.text, "never force-push to main, ever");
    assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
    assert_eq!(item.bindings, vec![Binding::Always], "untouched bindings must be kept");
}

// ------------------------------------------------------------- check
//
// Why: `check_kind`/`check_path`/`check_literal` need a write surface of their own:
// without one, every real construction site would hardcode `check: None`, and the
// read side, gate validation and the serve-side write guard would exist for a
// field nobody could ever set.
// Each test below is named after the exact failure mode it pins shut.
