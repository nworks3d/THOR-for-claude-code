use super::*;

#[tokio::test]
async fn revise_clearing_check_kind_while_also_giving_check_path_is_refused_and_changes_nothing() {
    let srv = server();
    let mut args = base_remember("check-clear-refuse-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-clear-refuse-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("".to_string()),
        check_path: Some("OTHER.md".to_string()),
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
    assert!(reply.contains("invalid check"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-refuse-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "a refused clear attempt must change nothing"
    );
}

/// THE PROPERTY THIS PINS, UPDATED: this test
/// does not pin the OPPOSITE - `model::gate::revise`'s ground 9
/// preservation) refusing a deliberate clear of a populated `check`
/// unconditionally, with no exception for "the caller meant to clear
/// it". That was real, and empirically the same for severity/project/
/// expires/key/falsifier too (see the six tests below this one) - but it
/// contradicted the documented "empty string clears it" convention this
/// crate's own INSTRUCTIONS and every one of these fields' `ReviseArgs`
/// doc comments promise. The fix is `model::gate::ClearedFields`: ground
/// 9 itself is untouched (still unconditional, still proven by
/// `model/src/gate/tests/check_shape.rs`'s own `a_revise_that_drops_the_check_is_refused` test,
/// unchanged) - this crate's `revise` handler now tells it, per field,
/// which drops were asked for, so a deliberate clear succeeds while an
/// unnamed one is still refused exactly as before (see `clearing_one_
/// field_does_not_excuse_an_unnamed_field_from_also_vanishing` in
/// `model/src/gate/tests/moments_and_cleared.rs` for that other half, proven at the gate layer).
#[tokio::test]
async fn revise_clearing_a_populated_check_succeeds() {
    let srv = server();
    let mut args = base_remember("check-clear-populated-1");
    args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-clear-populated-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("".to_string()), // deliberate clear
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
}

// ------------------------------------------------- weakening a checked rule
//
// Why: through THIS real
// tool surface, not `model::gate::revise_weakening` in isolation - the
// gate-level tests in `model/src/gate/tests/weakening.rs` already prove the classifier
// itself; these prove the MCP layer actually wires `because` through to
// it, and that a successful weakening reply names what happened rather
// than reading exactly like any other "revised" reply.

#[tokio::test]
async fn revise_clearing_a_populated_forbidden_check_succeeds() {
    // The Forbidden counterpart to `revise_clearing_a_populated_check_
    // succeeds` (which uses PathExists): ground 9's field-preservation
    // check must not confuse a DELIBERATE clear with a silent drop for
    // the path-less form either.
    let srv = server();
    let mut args = base_remember("check-clear-populated-forbidden-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "never write an em dash (U+2014), anywhere".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_literals = vec!["\u{2014}".to_string()];
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: Some("the em dash rule is now enforced by the shared style linter instead".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "check-clear-populated-forbidden-1".to_string(),
        text: None,
        severity: None,
        project: None,
        // Clearing the check of a heavy rule takes the reason that
        // nothing can catch its mistake, in the same call.
        tags: Some(base_remember("unused").tags),
        expires: None,
        key: None,
        falsifier: None,
        check_kind: Some("".to_string()), // deliberate clear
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

    let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-forbidden-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
}

// ---------------------------------------- clearing the other five fields
//
// JOB 1 then JOB 2. Before JOB 2's fix, each of
// these five tests proved (empirically, through this same real
// `ThorMcpServer::revise` path, not `gate::revise` in isolation) that a
// deliberate clear was refused exactly like `check`'s above - the crate's
// own INSTRUCTIONS constant, and every one of these fields' own
// `ReviseArgs` doc comments, promise "omit keeps, empty string clears",
// but ground 9 in `model/src/gate/revise.rs` compared `existing`/`updated`
// unconditionally, with no channel for "the caller asked for this" to
// reach it. `model::gate::ClearedFields` is the fix (see `check`'s test
// above for the full explanation) - each test below now proves the
// documented convention actually holds, per field.

#[tokio::test]
async fn revise_clearing_a_populated_severity_succeeds() {
    let srv = server_knowing(&["thor2"]);
    let mut args = base_remember("clear-severity-1");
    // A second field, left alone by this revise, to prove clearing one
    // field never disturbs a sibling that was never named.
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        // clearing a heavy rule's severity is a weakening
        // even with no check, so it owes one sentence of why.
        because: Some("the fixture is only about the clear convention".to_string()),
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-severity-1".to_string(),
        text: None,
        severity: Some("".to_string()), // deliberate clear, per the documented convention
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
    assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, None, "a deliberate clear must actually clear the field");
    assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
}

#[tokio::test]
async fn revise_clearing_a_populated_project_succeeds() {
    let srv = server_knowing(&["thor2"]);
    let mut args = base_remember("clear-project-1");
    // A REAL project name on purpose, never "global"/"null"/"-" - those
    // spellings already normalise to None on both sides of the
    // comparison before ground 9 ever runs (see the test
    // `repairing_an_already_stored_global_is_not_a_dropped_field` in
    // `model/tests/the_global_tier_is_never_a_project.rs`), which would prove that
    // pre-existing repair path, not the ClearedFields one this test
    // means to prove.
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-project-1".to_string(),
        text: None,
        severity: None,
        project: Some("".to_string()), // deliberate clear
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
    assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.project, None, "a deliberate clear must actually clear the field");
}

/// Why: the documented way to clear a field being
/// unreachable by the very agent the documentation is written for.
/// Measured six times an empty string does not survive
/// the MCP call layer - the value disappears and the request never
/// arrives as valid JSON. A promise nobody can use is worse than no
/// promise, so a whitespace-only value clears too. No legitimate case is
/// lost: none of the clearable fields has any use for a value made of
/// spaces.
#[tokio::test]
async fn a_whitespace_only_value_clears_a_field_just_like_an_empty_string() {
    let srv = server_knowing(&["thor2"]);
    let mut args = base_remember("clear-project-ws");
    args.project = Some("thor2".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-project-ws".to_string(),
        text: None,
        severity: None,
        project: Some("   ".to_string()), // the reachable spelling of a clear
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
    assert!(reply.starts_with("revised"), "a whitespace-only value must clear, got: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-ws".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.project, None, "the field must actually be cleared, not set to whitespace");
}

#[tokio::test]
async fn revise_clearing_a_populated_expires_succeeds() {
    let srv = server_knowing(&["test-project"]);
    // Only a Report may carry expires (gate::declare ground 2) -
    // blank_report already sets expires: Some ("").
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-1"))).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-expires-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: Some("".to_string()), // deliberate clear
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

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.expires, None, "a deliberate clear must actually clear the field");
}

#[tokio::test]
async fn revise_clearing_a_populated_key_succeeds() {
    let srv = server();
    // A Rule on purpose, not a Lookup: a Lookup REQUIRES a key
    // (gate::declare ground 6), so clearing it there would still be
    // refused by declare(updated) regardless of ground 9, confounding
    // what this test means to isolate. Nothing refuses a non-Lookup
    // carrying a key - it is simply meaningless there, per
    // RememberArgs' own doc comment.
    let mut args = base_remember("clear-key-1");
    args.key = Some("some-lookup-key".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-key-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: Some("".to_string()), // deliberate clear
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

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.key, None, "a deliberate clear must actually clear the field");
}

#[tokio::test]
async fn revise_clearing_a_populated_falsifier_succeeds() {
    let srv = server_knowing(&["test-project"]);
    // A Report on purpose, not a Rule/Orientation: those two REQUIRE a
    // falsifier (gate::declare ground 10), so clearing it there would
    // still be refused by declare(updated) regardless of ground 9,
    // confounding what this test means to isolate - a Report may carry
    // one, but is never required to.
    let mut args = blank_report("clear-falsifier-1");
    args.falsifier = Some("this incident happens again within a week".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-falsifier-1".to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: Some("".to_string()), // deliberate clear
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

    let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.falsifier, None, "a deliberate clear must actually clear the field");
}

/// THE PROPERTY THE SIX TESTS ABOVE DO NOT COVER: none of them can, by
/// construction, exercise an ACCIDENTAL drop - the raw MCP arguments
/// already distinguish "omitted" from "explicit empty string" before an
/// `Item` is ever built, so nothing reaches `revise` able to drop a
/// field without also setting its `ClearedFields` flag. That other half
/// (a field named cleared never excuses a DIFFERENT, unnamed field from
/// also vanishing) is proved directly against `model::gate::revise` and
/// `ClearedFields::baseline` in `model/src/gate/tests/moments_and_cleared.rs`'s `cleared_fields` tests -
/// see `clearing_one_field_does_not_excuse_an_unnamed_field_from_also_
/// vanishing` there. This test instead pins the ordinary, most likely
/// accidental-drop shape AT THIS CRATE'S OWN BOUNDARY: a bindings-drop
/// (the one field left with no "empty clears it" convention at all - an
/// empty binding list is always refused, on purpose, same as `tags` used
/// to be before it got one - see the tags-clearing tests below) must
/// still be refused exactly as before, proving a deliberate clear of one
/// field never widens the door for a different, unnamed field.
///
/// The fixture is an Orientation, not a Rule, for the same reason the
/// sibling test above uses one: a Rule with zero bindings is refused by
/// `gate::declare`'s own ground before ground 9 ever gets a turn.
#[tokio::test]
async fn clearing_severity_in_the_same_revise_that_drops_bindings_still_refuses_the_bindings_drop() {
    let srv = server();
    let mut args = base_remember("clear-severity-keep-bindings-refusal-1");
    args.kind = "orientation".to_string();
    // Same reason as the sibling test above: a light rule isolates ground 9.
    args.severity = Some("house_style".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let revise_args = ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: "clear-severity-keep-bindings-refusal-1".to_string(),
        text: None,
        severity: Some("".to_string()), // deliberate, legitimate clear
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
        // Never had a clear convention - still a silent drop (see the
        // sibling test above on why naming any one of the three empties
        // all three).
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
    assert!(reply.contains("REFUSED"), "expected the bindings drop to still be refused, got: {reply}");
    assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

    let get_reply =
        srv.get(Parameters(GetArgs { id: "clear-severity-keep-bindings-refusal-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.severity, Some(ItemSeverity::HouseStyle), "a refused revise must change nothing");
    assert!(!item.bindings.is_empty(), "a refused revise must change nothing, bindings included");
}

// -------------------------------------------------------------- tags
//
// Why: an item whose only tag is stale must be able to lose that tag through
// `revise`. `tags: []` is refused unconditionally by ground 9 (see the two tests
// above on why `tags` sits apart from `bindings`), even though
// `Option<Vec<String>>` already tells "omitted" apart from "given, but empty"
// without any help from the model crate. `tags_cleared` (in `revise` itself) is the
// fix; each test below pins one leg of the resulting convention.

#[tokio::test]
async fn a_plain_revise_with_no_clear_flags_leaves_every_field_unchanged() {
    // THE PROPERTY THAT MAKES THE SIX FLAGS SAFE TO ADD: a revise that
    // never mentions any of them must behave EXACTLY as it did before
    // they existed - every `clear_*` bool defaults to `false`, and
    // `merge_clear_flag` must be a true no-op on `false`. Fails if any
    // default flipped to `true`, or if the merge changed a value it was
    // never asked to touch: the text edit below would still land
    // (proving the call itself works) but one of severity/project/key/
    // check would no longer match the fixture's own values.
    let srv = server_knowing(&["thor2"]);
    let mut args = roadmap_rule("plain-revise-no-flags-1");
    args.project = Some("thor2".to_string());
    args.key = Some("some-key".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "plain-revise-no-flags-1".to_string(),
            text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(!reply.contains("weakened"), "an ordinary edit must not be read as a weakening: {reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "plain-revise-no-flags-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
    assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
    assert_eq!(item.project, Some("thor2".to_string()), "untouched field must be kept");
    assert_eq!(item.key, Some("some-key".to_string()), "untouched field must be kept");
    assert_eq!(
        item.check,
        Some(roadmap_check()),
        "untouched field must be kept"
    );
}

// ----------------------------------------------------------- pin/unpin
