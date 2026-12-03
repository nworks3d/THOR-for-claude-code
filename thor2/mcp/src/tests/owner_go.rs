use super::*;

const MAIL_RULE: &str = "mail-needs-the-owners-go";

const MAIL_TOOL: &str = "mcp__zz__send_message";

const MAIL_TEXT: &str = "A mail needs the owner's explicit go (go-owner).";

/// A rule that needs the owner's go, written straight into the store.
fn mail_rule_server() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
    let (dir, db, srv) = unpin_fixture();
    let item = model::item::Item {
        id: MAIL_RULE.to_string(),
        kind: Kind::Rule,
        text: MAIL_TEXT.to_string(),
        bindings: vec![Binding::Target { kind: model::item::TargetKind::Command, value: MAIL_TOOL.to_string() }],
        severity: Some(ItemSeverity::Costly),
        project: Some("some-project".to_string()),
        tags: vec![model::store::OWNER_APPROVAL_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: Some("the owner lets agents mail anyone on their own".to_string()),
        check: Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }),
    };
    model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "a", &item).expect("the fixture rule");
    (dir, db, srv)
}

fn mail_rule_item(srv: &ThorMcpServer) -> model::item::Item {
    model::store::show(&srv.store.lock().unwrap(), MAIL_RULE).unwrap()
}

/// The owner's own message, in a transcript, witnessed the way the hook does.
fn owner_says(dir: &tempfile::TempDir, db: &std::path::Path, message: &str, field_is_reason: bool) -> String {
    let transcript = dir.path().join("owner-session.jsonl");
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let quote = format!("the owner asked for it: \"{message}\"");
    let key = if field_is_reason { "reason" } else { "because" };
    serve::prompt_record::record(db, "", message, serve::time::now_unix());
    serve::unpin_gate::witness(
        db,
        &serde_json::json!({ "tool_input": { "id": MAIL_RULE, key: quote }, "transcript_path": transcript.to_string_lossy() }),
        serve::time::now_unix(),
    );
    quote
}

async fn add_exemption(srv: &ThorMcpServer, because: Option<&str>) -> String {
    srv.revise(
        Meta::new(),
        RawArgs::default(),
        Parameters(ReviseArgs {
            id: MAIL_RULE.to_string(),
            append: Some(" Except a mail only to me@example.test.".to_string()),
            check_exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
            because: because.map(str::to_string),
            ..Default::default()
        }),
    )
    .await
}

#[tokio::test]
async fn adding_an_exemption_to_a_rule_that_needs_the_owners_go_takes_his_quoted_message() {
    let (dir, db, srv) = mail_rule_server();
    let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";

    // No reason, a plain reason and a quote nobody witnessed all stand in front of the same door.
    for because in [None, Some("the owner is fine with mails to himself, he said so earlier"), Some(format!("he said \"{message}\"").as_str())] {
        let reply = add_exemption(&srv, because).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
        assert!(reply.contains("adds or widens") && reply.contains("`because`") && reply.contains("double quotes"), "{reply}");
    }
    assert!(mail_rule_item(&srv).check == Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }));

    // A piece of his message is not his message.
    let quote = owner_says(&dir, &db, message, false);
    let piece = "the owner asked for it: \"Ja, mail-needs-the-owners-go mag een uitzondering krijgen\"";
    serve::unpin_gate::witness(
        &db,
        &serde_json::json!({ "tool_input": { "id": MAIL_RULE, "because": piece }, "transcript_path": dir.path().join("owner-session.jsonl").to_string_lossy() }),
        serve::time::now_unix(),
    );
    let reply = add_exemption(&srv, Some(piece)).await;
    assert!(reply.starts_with("REFUSED"), "a quote of his message only counts when it is the whole of what he typed: {reply}");

    // His whole message, witnessed by the hook, lets it through, and the exemption is stored.
    let reply = add_exemption(&srv, Some(&quote)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    let item = mail_rule_item(&srv);
    assert_eq!(
        item.check,
        Some(Check::Requires {
            when: MAIL_TOOL.to_string(),
            required: vec!["go-owner".to_string()],
            exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
        })
    );
    assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()), "still a rule that needs his go");
    // The quoted message is kept as the reason in the history.
    let history = model::store::history(&srv.store.lock().unwrap(), MAIL_RULE).unwrap();
    assert!(history.len() >= 2, "the revision is in the history");
}

#[tokio::test]
async fn the_exemption_alone_keeps_the_trigger_and_the_answers() {
    let (dir, db, srv) = mail_rule_server();
    let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
    let quote = owner_says(&dir, &db, message, false);
    assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));
    // Asking only for an exemption on a rule that has none to keep is refused plainly.
    let reply = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs { id: "seed-some-project".to_string(), check_exempt: vec!["to=a@example.test".to_string()], ..Default::default() }),
        )
        .await;
    assert!(reply.contains("only a requires check takes an exemption"), "{reply}");
    // An exemption on any other kind of check is refused at the door.
    let mut args = roadmap_rule("not-a-requires");
    args.project = Some("some-project".to_string());
    args.check_kind = Some("forbidden".to_string());
    args.check_exempt = vec!["to=a@example.test".to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("only check_kind 'requires' takes one"), "{reply}");
}

#[tokio::test]
async fn narrowing_a_rule_that_needs_the_owners_go_takes_no_quote_and_loosening_it_in_other_ways_does() {
    let (dir, db, srv) = mail_rule_server();
    let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
    let quote = owner_says(&dir, &db, message, false);
    assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));

    // Taking the exemption away again is a narrowing: a plain reason is enough.
    let reply = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: MAIL_RULE.to_string(),
                check_kind: Some("requires".to_string()),
                check_literals: vec![MAIL_TOOL.to_string(), "go-owner".to_string()],
                because: Some("the exemption is not wanted after all, so the rule is strict again".to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(matches!(mail_rule_item(&srv).check, Some(Check::Requires { exempt, .. }) if exempt.is_empty()));

    // Dropping the tag, lowering the severity and clearing the check each need his words.
    for args in [
        ReviseArgs { id: MAIL_RULE.to_string(), tags: Some(vec![]), because: Some("not needed any more, says the agent".to_string()), ..Default::default() },
        ReviseArgs { id: MAIL_RULE.to_string(), severity: Some("house_style".to_string()), because: Some("less important now, says the agent".to_string()), ..Default::default() },
        ReviseArgs { id: MAIL_RULE.to_string(), clear_check: true, because: Some("the check is in the way, says the agent".to_string()), ..Default::default() },
    ] {
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
    }
    let item = mail_rule_item(&srv);
    assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()) && item.check.is_some() && item.severity == Some(ItemSeverity::Costly));
}

#[tokio::test]
async fn a_retract_of_a_rule_that_needs_the_owners_go_takes_his_quoted_message_too() {
    let (dir, db, srv) = mail_rule_server();
    let reply = try_retract(&srv, MAIL_RULE, "this rule about mail is not wanted any more, remove it please").await;
    assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go") && reply.contains("`reason`"), "{reply}");
    assert!(!is_retracted(&srv, MAIL_RULE));

    let message = "Ja, haal mail-needs-the-owners-go maar weg, ik wil dat slot niet meer.";
    let quote = owner_says(&dir, &db, message, true);
    let reply = try_retract(&srv, MAIL_RULE, &quote).await;
    assert!(reply.starts_with("retracted"), "{reply}");
    assert!(is_retracted(&srv, MAIL_RULE));
}

/// A resolve that discards a head which cannot be read as a note cannot be judged, so it is
/// refused: it must not be waved through as if it were an ordinary head.
#[test]
fn a_resolve_that_discards_an_unreadable_head_is_refused() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut store = srv.store.lock().unwrap();
    let broken = store
        .append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, "broken-head", None, "this is not a note")
        .unwrap();
    let args = ResolveArgs { id: "broken-head".to_string(), keep: "other-rev".to_string(), discard: vec![broken.this_hash.clone()], because: None };
    let refused = refuse_a_resolve_that_loosens(&store, &args, None, None).expect_err("an unreadable head must be refused");
    assert!(refused.starts_with("REFUSED") && refused.contains(&broken.this_hash) && refused.contains("cannot be read as a note"), "{refused}");
    assert!(!refused.contains("  "), "the message must not carry a run of spaces: {refused}");
}
