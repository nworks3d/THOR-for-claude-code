use super::*;

/// `tags` without THOR's own `teeth:` label, which every tried rule or orientation carries
/// and a test about the writer's own tags does not care about.
fn teeth_free(tags: &[String]) -> Vec<String> {
    tags.iter().filter(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX)).cloned().collect()
}

/// The label is not the writer's: an explicit `tags: []` clears every tag of the writer's
/// and THOR's own label survives, because a tags-only revise runs no trial and keeps the
/// verdict it had.
#[tokio::test]
async fn revise_clearing_tags_on_a_checked_item_still_keeps_the_existing_teeth_tag() {
    let srv = server();
    let args = RememberArgs {
        text: "never force-push with --force".to_string(),
        tags: vec!["gotcha".to_string()],
        falsifier: Some("a force-push lands with no incident".to_string()),
        check_kind: Some("forbidden".to_string()),
        check_literals: vec!["--force".to_string()],
        targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
        always: false,
        ..base_remember("stable-checked-1")
    };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored "));
    let before_item: Item =
        serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
    assert_eq!(before_item.tags, vec!["gotcha".to_string(), model::store::TEETH_WIRED_TAG.to_string()], "fixture sanity");

    let mut args = bare_revise("stable-checked-1");
    args.tags = Some(vec![]); // an explicit clear, never a caller-supplied teeth tag
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(reply.contains("tags cleared"), "{reply}");
    assert!(reply.contains("teeth unchanged: the trial at log seq"), "{reply}");

    let after_item: Item =
        serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
    assert_eq!(after_item.tags, vec![model::store::TEETH_WIRED_TAG.to_string()], "only the writer's tags are cleared");
    assert_eq!(
        model::store::current_verdict(&srv.store.lock().unwrap(), "stable-checked-1"),
        model::store::CurrentVerdict::RuleWired
    );
}

#[tokio::test]
async fn revise_that_omits_tags_keeps_the_current_tags() {
    let srv = server();
    let mut args = base_remember("keep-tags-1");
    // The gate (`gate::shape_problems`) asks a rule whether it can name a literal when it is
    // heavy or its text names something concrete, unless it carries a check or already
    // answered in its tags. House style plus the fixture's plain text keep both false, so
    // the tags here can be anything the test wants.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string(), "ci".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    // Plain prose: the gate reruns its shape checks on the revised text, and a
    // literal-looking edit would refuse this call for an unrelated reason.
    let revise_args = ReviseArgs { text: Some("never force-push to main, ever".to_string()), ..bare_revise("keep-tags-1") };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
    assert!(reply.starts_with("revised"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "keep-tags-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        teeth_free(&item.tags),
        vec!["safety".to_string(), "ci".to_string()],
        "an omitted tags field must keep the current tags"
    );
}

#[tokio::test]
async fn revise_clearing_a_populated_tags_list_succeeds_and_the_reply_says_so() {
    let srv = server();
    let mut args = base_remember("clear-tags-1");
    // House style, as in the test above: the tags replace the fixture's own answer to the
    // gate's literal question, so the rule must not be heavy.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string(), "ci".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        tags: Some(vec![]),
        ..bare_revise("clear-tags-1")
    };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
    assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");
    assert!(reply.contains("tags cleared"), "expected the reply to say tags were cleared, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-tags-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.tags,
        vec![model::store::TEETH_NOTE_TAG.to_string()],
        "a deliberate clear clears every tag of the writer's; THOR's own label is not the writer's to clear"
    );
}

#[tokio::test]
async fn revise_with_a_new_tags_list_replaces_the_whole_set() {
    let srv = server();
    let mut args = base_remember("replace-tags-1");
    // House style, as in the first tags test above.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        tags: Some(vec!["reviewed".to_string(), "ci".to_string()]),
        ..bare_revise("replace-tags-1")
    };
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    // A replace is not a clear, so the reply must not claim one.
    assert!(!reply.contains("tags cleared"), "a replace is not a clear: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "replace-tags-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        teeth_free(&item.tags),
        vec!["reviewed".to_string(), "ci".to_string()],
        "a new list must replace the whole set, old tags included"
    );
}
