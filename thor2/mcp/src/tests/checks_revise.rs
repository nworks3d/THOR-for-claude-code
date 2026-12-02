use super::*;

#[tokio::test]
async fn revise_that_omits_all_three_check_fields_keeps_an_existing_check() {
    let srv = server();
    let mut args = base_remember("check-keep-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-keep-1".to_string(),
        text: None,
        severity: Some("costly".to_string()), // change an unrelated field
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "omitting all three check fields must keep the existing check untouched"
    );
}

#[tokio::test]
async fn revise_changing_only_text_does_not_lose_an_existing_check() {
    let srv = server();
    let mut args = base_remember("check-keep-2");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-keep-2".to_string(),
        text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-2".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "a text-only revise must not lose the existing check"
    );
}

#[tokio::test]
async fn revise_with_an_empty_check_kind_on_an_item_with_no_check_stays_cleared() {
    // The one case clearing can succeed against the write gate's own
    // field-preservation rule (ground 9, model::gate::revise): when
    // there was never a check to preserve in the first place,
    // existing.check.is_some is false, so ground 9 never fires. See
    // this file's own note (in build_check's caller, `revise`) and the
    // task report for the populated-check case, which ground 9 refuses
    // unconditionally today - the same way it already refuses clearing
    // ANY other populated optional field (severity/project/tags/
    // expires/key/falsifier all show the identical shape in `model/src/gate/revise.rs`).
    let srv = server();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("check-clear-noop-1"))).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-clear-noop-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("".to_string()),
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-noop-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, None);
}

#[tokio::test]
async fn revise_refuses_weakening_a_checked_rule_with_no_because() {
    let srv = server();
    let mut args = base_remember("weaken-no-because-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "weaken-no-because-1".to_string(),
            check_kind: Some("".to_string()), // clearing a real check with no `because`
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("REFUSED"), "{reply}");
    assert!(
        reply.contains("this clears the check of a rule that can refuse a write"),
        "the refusal must name the weakening GROUND 28 saw: {reply}"
    );
    assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "weaken-no-because-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.check.is_some(), "a refused weakening must change nothing");
}

#[tokio::test]
async fn revise_accepts_weakening_a_checked_rule_with_a_because_and_the_reply_names_it() {
    let srv = server();
    let mut args = base_remember("weaken-with-because-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "weaken-with-because-1".to_string(),
            check_kind: Some("".to_string()),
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
}

#[tokio::test]
async fn revise_that_omits_all_four_check_fields_keeps_an_existing_absent_all_set_untouched() {
    // Why: `check_literals` is a `Vec`, not an
    // `Option` - if the "omit everything keeps the existing check"
    // condition in this crate's own `revise` forgot to also require
    // `args.check_literals.is_empty()`, an unrelated revise (changing
    // only, say, severity) would fall into the "replace the check
    // wholesale" branch instead, calling `build_check` with `check_kind:
    // None` and refusing the whole revise outright.
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
    let mut args = base_remember("check-keep-absent-all-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
    args.check_kind = Some("absent_all".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

    let revise_args = ReviseArgs {
        because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-keep-absent-all-1".to_string(),
        text: None,
        severity: Some("costly".to_string()), // change an unrelated field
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-absent-all-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
    assert_eq!(
        item.check,
        Some(Check::AbsentAll {
            path: "docs/STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
        }),
        "omitting all four check fields must keep the existing set untouched, not just one entry of it"
    );
}

#[tokio::test]
async fn revise_replaces_a_single_literal_check_with_an_absent_all_set() {
    // The "replace wholesale" branch, proven for the set form: swapping
    // a Check::Absent for a Check::AbsentAll is an ordinary correction,
    // not a drop (mirrors `a_revise_that_changes_the_check_form_is_
    // accepted` in `model/src/gate/tests/check_shape.rs`, one layer down).
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
    let mut args = base_remember("check-upgrade-to-set-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
    args.check_kind = Some("absent".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literal = Some("\u{2014}".to_string());
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

    let revise_args = ReviseArgs {
        because: Some("widening the typography check from one dash to the whole forbidden set".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-upgrade-to-set-1".to_string(),
        text: Some("docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string()),
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("absent_all".to_string()),
        check_path: Some("docs/STYLE.md".to_string()),
        check_literal: None,
        check_literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-upgrade-to-set-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(Check::AbsentAll {
            path: "docs/STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
        })
    );
}

// -------------------------------------------------------------- forbidden
//
// The path-less SET form (check_kind "forbidden", paired with
// check_literals and NO check_path): a standing prohibition with
// nothing to anchor to, unlike absent_all's own file-anchored set - see
// `Check::Forbidden`'s own doc comment and this task's own report (the
// owner's typography rule, applying everywhere rather than to one
// directory as a currency-proof formality, is the concrete case this
// exists for). Each test below is named after the exact defect it
// prevents, mirroring the absent_all section above.

#[tokio::test]
async fn revise_that_omits_all_four_check_fields_keeps_an_existing_forbidden_set_untouched() {
    // The Forbidden counterpart to `revise_that_omits_all_four_check_
    // fields_keeps_an_existing_absent_all_set_untouched` above: proves
    // the same "check_literals is a Vec, not an Option" omit convention
    // holds for the path-less form too.
    let srv = server();
    let mut args = base_remember("check-keep-forbidden-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-keep-forbidden-1".to_string(),
        text: None,
        severity: Some("costly".to_string()), // change an unrelated field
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-forbidden-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
    assert_eq!(
        item.check,
        Some(Check::Forbidden {
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
        }),
        "omitting all four check fields must keep the existing set untouched, not just one entry of it"
    );
}

#[tokio::test]
async fn revise_replaces_an_absent_all_check_with_a_forbidden_one() {
    // The "replace wholesale" branch, proven across the one boundary
    // that is new here: FROM a check that carries a path TO one that
    // carries none at all - mirrors `revise_replaces_a_single_literal_
    // check_with_an_absent_all_set` above, and the same swap
    // `model/src/gate/tests/check_shape.rs`'s own `a_revise_that_swaps_a_path_carrying_check_for_a_
    // path_less_forbidden_one_is_accepted` proves one layer down; this
    // is the same property proven through the real MCP tool surface.
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
    let mut args = base_remember("check-downgrade-to-forbidden-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
    args.check_kind = Some("absent_all".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literals = vec!["\u{2014}".to_string()];
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

    let revise_args = ReviseArgs {
        because: Some("fixture: the rule no longer depends on one file, so it drops the path-carrying form".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-downgrade-to-forbidden-1".to_string(),
        text: Some("never write an em dash (U+2014), anywhere".to_string()),
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("forbidden".to_string()),
        check_path: None,
        check_literal: None,
        check_literals: vec!["\u{2014}".to_string()],
        check_exempt: vec![],
        moments: None,
        targets: Some(vec![]),
        always: Some(true),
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-downgrade-to-forbidden-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, Some(Check::Forbidden { literals: vec!["\u{2014}".to_string()] }));
}
