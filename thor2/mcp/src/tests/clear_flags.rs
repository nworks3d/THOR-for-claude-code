use super::*;

#[tokio::test]
async fn clear_severity_flag_clears_a_populated_severity() {
    // The flag-spelled twin of `revise_clearing_a_populated_severity_
    // succeeds` above. Fails if `clear_severity` regresses to a no-op
    // (the merge dropped, or never wired into `severity_arg`): the reply
    // would still say "revised" (the call is otherwise valid) but
    // `item.severity` would still read back as `irreversible`.
    let srv = server_knowing(&["thor2"]);
    let mut args = base_remember("clear-severity-flag-1");
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-severity-flag-1".to_string(),
            clear_severity: true,
            because: Some("the fixture is only about the clear flag".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-flag-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, None, "clear_severity must actually clear the field");
    assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
}

#[tokio::test]
async fn clear_project_flag_clears_a_populated_project() {
    // The flag-spelled twin of `revise_clearing_a_populated_project_
    // succeeds` above. Fails the same way: a reverted `clear_project`
    // still replies "revised" but leaves `item.project` at "thor2".
    let srv = server_knowing(&["thor2"]);
    let mut args = base_remember("clear-project-flag-1");
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-project-flag-1".to_string(),
            clear_project: true,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-flag-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.project, None, "clear_project must actually clear the field");
}

#[tokio::test]
async fn clear_expires_flag_clears_a_populated_expires() {
    // The flag-spelled twin of `revise_clearing_a_populated_expires_
    // succeeds` above; same Report fixture, for the same reason (only a
    // Report may carry expires at all).
    let srv = server_knowing(&["test-project"]);
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-flag-1"))).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-expires-flag-1".to_string(),
            clear_expires: true,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-flag-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.expires, None, "clear_expires must actually clear the field");
}

#[tokio::test]
async fn clear_key_flag_clears_a_populated_key() {
    // The flag-spelled twin of `revise_clearing_a_populated_key_
    // succeeds` above; a Rule on purpose, not a Lookup, for the same
    // reason that sibling test gives (a Lookup REQUIRES a key, which
    // would confound this test with a different refusal).
    let srv = server();
    let mut args = base_remember("clear-key-flag-1");
    args.key = Some("some-lookup-key".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-key-flag-1".to_string(),
            clear_key: true,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-flag-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.key, None, "clear_key must actually clear the field");
}

#[tokio::test]
async fn clear_falsifier_flag_clears_a_populated_falsifier() {
    // The flag-spelled twin of `revise_clearing_a_populated_falsifier_
    // succeeds` above; a Report on purpose, not a Rule/Orientation
    // (those two REQUIRE a falsifier, which would confound this test).
    let srv = server_knowing(&["test-project"]);
    let mut args = blank_report("clear-falsifier-flag-1");
    args.falsifier = Some("this incident happens again within a week".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-falsifier-flag-1".to_string(),
            clear_falsifier: true,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-flag-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.falsifier, None, "clear_falsifier must actually clear the field");
}

// `clear_check` has no standalone "clears the field" test of its own:
// clearing a POPULATED check on a Rule/Orientation is always a
// weakening (see `weakenings` in model::gate), so the two tests right
// below - refused with no `because`, accepted and named with one - are
// that test, and a third copy would prove nothing the second does not.

#[tokio::test]
async fn clear_check_flag_on_a_checked_rule_with_no_because_is_refused_by_ground_28() {
    // The flag-spelled twin of `revise_refuses_weakening_a_checked_
    // rule_with_no_because` above: GROUND 28 must fire identically
    // whichever spelling asked for the clear, because `clear_check` is
    // folded into `check_kind` (see the `revise` handler's own comment
    // on `check_kind_arg`) before `weakenings` ever runs - the two
    // spellings build the exact same `updated` item. Fails if
    // `clear_check` bypassed that fold instead of joining it: the reply
    // would start with "revised" instead of "REFUSED", proving a clear
    // could take the teeth off a proof-backed rule with no reason
    // recorded anywhere - the whole hole ground 28 exists to close.
    let srv = server();
    let mut args = base_remember("clear-check-flag-no-because-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-check-flag-no-because-1".to_string(),
            clear_check: true,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("REFUSED"), "{reply}");
    assert!(
        reply.contains("this clears the check of a rule that can refuse a write"),
        "the refusal must name the weakening GROUND 28 saw: {reply}"
    );
    assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-no-because-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.check.is_some(), "a refused weakening must change nothing");
}

#[tokio::test]
async fn clear_check_flag_on_a_checked_rule_with_a_because_is_accepted_and_named() {
    // The flag-spelled twin of `revise_accepts_weakening_a_checked_
    // rule_with_a_because_and_the_reply_names_it` above, and also this
    // flag's own "clears the field" proof (see the comment above these
    // two tests on why that is one test, not two).
    let srv = server();
    let mut args = base_remember("clear-check-flag-with-because-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-check-flag-with-because-1".to_string(),
            clear_check: true,
            because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(reply.contains("weakened: check cleared"), "the reply must name the weakening: {reply}");
    assert!(
        reply.contains("because: the roadmap file check is redundant now that CI verifies it"),
        "the reply must echo the reason back: {reply}"
    );

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-with-because-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, None, "clear_check must actually clear the field");
}

#[tokio::test]
async fn clear_severity_together_with_a_real_severity_is_refused_naming_the_conflict() {
    // Fails if `merge_clear_flag`'s own conflict check is reverted (or
    // its call site stops passing `args.clear_severity` through): the
    // flag and the value would stop contradicting each other, and this
    // reply would start with "revised" - silently picking a winner
    // instead of refusing the contradiction outright.
    let srv = server();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("clear-severity-conflict-1"))).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-severity-conflict-1".to_string(),
            clear_severity: true,
            severity: Some("costly".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'severity'"), "{reply}");
    assert!(reply.contains("clear_severity"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a refused revise must change nothing");
}

#[tokio::test]
async fn clear_project_together_with_a_real_project_is_refused_naming_the_conflict() {
    let srv = server_knowing(&["thor2", "other-project"]);
    let mut args = base_remember("clear-project-conflict-1");
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-project-conflict-1".to_string(),
            clear_project: true,
            project: Some("other-project".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'project'"), "{reply}");
    assert!(reply.contains("clear_project"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.project, Some("thor2".to_string()), "a refused revise must change nothing");
}

#[tokio::test]
async fn clear_expires_together_with_a_real_expires_is_refused_naming_the_conflict() {
    let srv = server_knowing(&["test-project"]);
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-conflict-1"))).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-expires-conflict-1".to_string(),
            clear_expires: true,
            expires: Some("2028-01-01".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'expires'"), "{reply}");
    assert!(reply.contains("clear_expires"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.expires, Some(FAR_FUTURE_EXPIRY.to_string()), "a refused revise must change nothing");
}

#[tokio::test]
async fn clear_key_together_with_a_real_key_is_refused_naming_the_conflict() {
    let srv = server();
    let mut args = base_remember("clear-key-conflict-1");
    args.key = Some("some-lookup-key".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-key-conflict-1".to_string(),
            clear_key: true,
            key: Some("another-key".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'key'"), "{reply}");
    assert!(reply.contains("clear_key"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.key, Some("some-lookup-key".to_string()), "a refused revise must change nothing");
}

#[tokio::test]
async fn clear_falsifier_together_with_a_real_falsifier_is_refused_naming_the_conflict() {
    let srv = server_knowing(&["test-project"]);
    let mut args = blank_report("clear-falsifier-conflict-1");
    args.falsifier = Some("this incident happens again within a week".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-falsifier-conflict-1".to_string(),
            clear_falsifier: true,
            falsifier: Some("a different falsifier entirely".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'falsifier'"), "{reply}");
    assert!(reply.contains("clear_falsifier"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.falsifier,
        Some("this incident happens again within a week".to_string()),
        "a refused revise must change nothing"
    );
}

#[tokio::test]
async fn clear_check_together_with_a_real_check_kind_is_refused_naming_the_conflict() {
    // `clear_check`'s own conflict check, separate from the
    // check_path/check_literal/check_literals one below: asking to
    // clear the check while also naming a REAL check_kind to replace it
    // with is the same contradiction the other five flags refuse, just
    // spelled on the one field whose empty-string convention lives on
    // `check_kind` rather than on a field of its own.
    let srv = server();
    let mut args = base_remember("clear-check-conflict-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-check-conflict-1".to_string(),
            clear_check: true,
            check_kind: Some("forbidden".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("invalid 'check_kind'"), "{reply}");
    assert!(reply.contains("clear_check"), "the refusal must name the flag: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "a refused revise must change nothing"
    );
}

#[tokio::test]
async fn clear_check_together_with_a_check_path_is_refused_and_changes_nothing() {
    // The flag-spelled twin of `revise_clearing_check_kind_while_also_
    // giving_check_path_is_refused_and_changes_nothing` above: proves
    // `clear_check` is folded into `check_kind` BEFORE that same
    // check_path/check_literal/check_literals conflict branch runs,
    // rather than a second, separate check that might disagree with it.
    // Fails if `clear_check` skipped that fold: the reply would start
    // with "revised" and check_path would silently replace the check
    // instead of being refused alongside the clear. The reply is checked
    // against the CONFLICT branch's own wording, not merely "invalid
    // check" - `check_kind: None, check_path: Some(_)` alone is ALSO
    // refused, by a different ground with the same "invalid check"
    // prefix, which would let this test pass for the wrong reason if
    // `clear_check` silently stopped reaching this branch at all.
    let srv = server();
    let mut args = base_remember("clear-check-path-conflict-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "clear-check-path-conflict-1".to_string(),
            clear_check: true,
            check_path: Some("OTHER.md".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("clearing a check takes none of them"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-path-conflict-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "a refused clear attempt must change nothing"
    );
}
