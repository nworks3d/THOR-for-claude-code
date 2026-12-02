use super::*;

/// `tags` without THOR's own `teeth:` label - the label every tried
/// Rule/Orientation carries which a test about the
/// writer's own tags does not care about.
fn teeth_free(tags: &[String]) -> Vec<String> {
    tags.iter().filter(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX)).cloned().collect()
}

/// THE LABEL IS NOT THE WRITER'S: an explicit `tags: []` clear - the
/// harness-level way to clear the whole list - clears every tag of the
/// writer's, and THOR's own label survives, because a tags-only revise
/// runs no trial and keeps the verdict it had (G8.8).
#[tokio::test]
async fn revise_clearing_tags_on_a_checked_item_still_keeps_the_existing_teeth_tag() {
    let srv = server();
    let mut args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "stable-checked-1".to_string(),
        kind: "rule".to_string(),
        text: "never force-push with --force".to_string(),
        severity: Some("irreversible".to_string()),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a force-push lands with no incident".to_string()),
        check_kind: Some("forbidden".to_string()),
        check_path: None,
        check_literal: None,
        check_literals: vec!["--force".to_string()],
        check_exempt: vec![],
        moments: vec![],
        targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
        always: false,
    };
    args.tags = vec!["gotcha".to_string()];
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
    // Ground 11 (`gate::shape_problems`) asks a Rule the "no-literal"
    // question whenever it is heavy (irreversible/costly severity) OR
    // its own text names something concrete, unless it carries a check
    // or already answered the question in its tags. House style plus
    // base_remember's plain default text ("never force-push to main",
    // which names nothing concrete on its own - see that fixture's own
    // comment) keeps BOTH halves of that OR false, so this fixture's
    // tags can be anything this test wants them to be, not specifically
    // the no-literal reason base_remember sets.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string(), "ci".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "keep-tags-1".to_string(),
        // Same edit `revise_updates_text_and_keeps_untouched_fields`
        // uses: plain prose, nothing that reads as a command, flag or
        // path - ground 11 (see `gate::shape_problems`) reruns on the
        // REVISED text too, and a literal-looking edit here would
        // refuse this call for an unrelated reason, not the one this
        // test is about.
        text: Some("never force-push to main, ever".to_string()),
        severity: None,
        project: None,
        tags: None, // omitted - must keep the current tags untouched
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
    // See the sibling test above on why this needs to be house_style,
    // not just a lighter tag: ground 11 keys on severity OR a literal
    // in the text, and this fixture's tags replace base_remember's own
    // no-literal answer.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string(), "ci".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-tags-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: Some(vec![]), // deliberate clear, per the documented convention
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
    // See the first tags test above on why this needs to be house_style.
    args.severity = Some("house_style".to_string());
    args.tags = vec!["safety".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "replace-tags-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: Some(vec!["reviewed".to_string(), "ci".to_string()]),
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

// -------------------------------------------------------- clear_* flags
//
// Why: bitten twice through this real tool surface
// Every clearing test above types the
// field's own empty string, the one spelling `ReviseArgs`' doc comments
// have ever documented - and an assistant's own tool-call layer drops
// that empty-string argument before it ever reaches this server, so the
// documented clear was never actually reachable from the very caller the
// documentation is written for. Both sessions gave up, retracted the
// rule they meant to correct, and stored a fresh one with no check -
// silently losing its history instead of fixing it. `clear_severity`,
// `clear_project`, `clear_expires`, `clear_key`, `clear_falsifier` and
// `clear_check` (see `merge_clear_flag`'s own doc comment) are the fix: a
// plain JSON boolean survives every tool-call layer this crate has
// measured a string getting dropped by, folded into the exact same
// `ClearedFields` handling the empty string has always used - never a
// second mechanism. Each test below is named after the exact property it
// pins, and fails when the fix it names is reverted.
