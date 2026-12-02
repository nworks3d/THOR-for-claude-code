use super::*;

/// A heavy Orientation with no check and no reason tag is no
/// longer refused for lacking an answer to the old teeth question - it is
/// TRIED like every Rule/Orientation, and with nothing to build a tooth
/// from it lands as a note. Proven at the MCP surface, the door a session
/// really writes through.
#[tokio::test]
async fn a_heavy_orientation_with_no_check_is_tried_and_stored_as_a_note() {
    let srv = server();
    let mut args = base_remember("heavy-orientation-no-check-1");
    args.kind = "orientation".to_string();
    args.tags = vec![];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(reply.contains("teeth: note - "), "{reply}");
    assert!(!reply.contains(model::store::NO_LITERAL_REASON_PREFIX), "no reason tag is asked for: {reply}");
}

/// G8.2 (note half): a rule with nothing in its text or anchors to build
/// a tooth from is stored as a NOTE - the receipt says why, the stored
/// item carries `teeth:note` and no check, and its severity is kept (a
/// note still surfaces at its moment, ranked by it).
#[tokio::test]
async fn a_heavy_checkless_write_with_nothing_to_build_from_is_stored_as_a_note() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("heavy-checkless"))).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(
        reply.contains("teeth: note - nothing in the text or anchors to build a tooth from (no flag, quoted call, backtick span or path)"),
        "{reply}"
    );
    let get_reply = srv.get(Parameters(GetArgs { id: "heavy-checkless".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
    assert!(item.check.is_none());
    assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a note keeps its severity");
    assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "heavy-checkless"), model::store::CurrentVerdict::Note);
}

/// R8.3, the "elsewhere" half (K20): a file check whose project has no
/// registered working copy, written by a session that is not inside that
/// project (here: no session at all), is stored as a NOTE with the check
/// kept pending in its record - never refused, never hung untried.
#[tokio::test]
async fn a_file_check_with_no_registered_working_copy_is_stored_as_a_note_with_it_pending() {
    let srv = server_knowing(&["gamma"]);
    let mut args = base_remember("heavy-contains");
    // A contains check answers the teeth question itself: no "nothing can
    // catch this" reason beside it.
    args.tags = vec![];
    args.project = Some("gamma".to_string());
    args.text = "README.md must keep its TODO list".to_string();
    args.check_kind = Some("contains".to_string());
    args.check_path = Some("README.md".to_string());
    args.check_literal = Some("TODO".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(
        reply.contains(
            "teeth: note - this file check could not be tried here because 'gamma' has no registered working copy on \
                 this machine; THOR tries it again"
        ),
        "{reply}"
    );
    let get_reply = srv.get(Parameters(GetArgs { id: "heavy-contains".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.check.is_none(), "a pending check is never on the item");
    assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
}

/// FIELD TEST 2: a fold retracted a rule whose check still
/// held and nothing said so - the guard was simply gone. The reply now
/// warns and names the check that goes with it.
#[tokio::test]
async fn retracting_a_rule_whose_check_holds_warns_and_names_the_check() {
    let srv = server();
    let args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "guarded-1".to_string(),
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
    let mut survivor = args.clone();
    survivor.id = "push-rules".to_string();
    survivor.text = "never force-push, the --force flag is refused".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    // N4: no survivor yet, so the check would be lost: refused, nothing retracted.
    let reason = "folded into 'push-rules': it carries the --force point now".to_string();
    let reply = srv
        .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason: reason.clone() }))
        .await;
    assert!(reply.contains("names no live item whose check covers it"), "{reply}");
    assert!(reply.contains("mcp__thor__revise(id:"), "the refusal prints the revise that carries the check over: {reply}");
    // With a live survivor that carries the same check, it goes through.
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(survivor)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason })).await;
    assert!(reply.starts_with("retracted guarded-1"), "{reply}");
    assert!(reply.contains("WARNING: its check held"), "{reply}");
    assert!(reply.contains("forbidden '--force'"), "the reply names the lost check: {reply}");
}

/// THE PRIMARY CLAIM: a fact whose check bites through THOR's own trial
/// is stored WIRED, labelled by the trial, never the writer - and never
/// proven, because every form was built from its own literal. Proof comes
/// from the log (a real refusal under the check).
#[tokio::test]
async fn remember_with_a_reachable_forbidden_check_is_stored_wired_never_proven() {
    let srv = server();
    let args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "proven-1".to_string(),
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
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(!reply.contains("teeth: proven guard"), "{reply}");
    assert!(reply.contains("git push --force (refused)") && reply.contains("git push (let through)"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "proven-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
    assert!(!item.tags.iter().any(|t| t == model::store::TEETH_PROVEN_TAG), "{:?}", item.tags);
    assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "proven-1"), model::store::CurrentVerdict::RuleWired);
}

/// A check that has bitten a real call on record is PROVEN at a write
/// that keeps it - but only a refusal made AFTER the check was set counts
/// (K6): the one predicate, `serve::attest::is_field_refusal`, never lets
/// a refusal from before a check vouch for it. So a refusal recorded
/// before the rule existed leaves `remember` wired, and the same refusal
/// made under the stored check makes the next trial (a text change that
/// keeps the check) proven.
#[tokio::test]
async fn remember_is_proven_when_the_log_already_holds_a_real_refusal_under_the_check() {
    let srv = server();
    let transcripts = tempfile::tempdir().unwrap();
    {
        let mut s = srv.store.lock().unwrap();
        serve::attest::fixture::field_refusal(
            &mut s,
            transcripts.path(),
            FIXTURE_SESSION,
            "real-1",
            "toolu_real1",
            "Bash",
            serde_json::json!({"command": "git push --force origin main"}),
            "git push --force origin main",
        );
    }
    let args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "real-1".to_string(),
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
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("teeth: wired, not proven"), "a refusal from before the check vouches for nothing: {reply}");
    {
        let mut s = srv.store.lock().unwrap();
        serve::attest::fixture::field_refusal(
            &mut s,
            transcripts.path(),
            FIXTURE_SESSION,
            "real-1",
            "toolu_real2",
            "Bash",
            serde_json::json!({"command": "git push --force origin main"}),
            "git push --force origin main",
        );
    }
    // Read BEFORE any rewrite: the stored label still says wired, `get` says what the log holds now.
    let shown = srv.get(Parameters(GetArgs { id: "real-1".to_string(), fired: None })).await;
    assert!(shown.contains("teeth:proven-guard") && !shown.contains("teeth:wired-not-proven"), "{shown}");
    let mut args = bare_revise("real-1");
    args.text = Some("never force-push with --force, on any branch".to_string());
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("teeth: proven guard") && reply.contains("git push --force origin main"), "{reply}");
    assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "real-1"), model::store::CurrentVerdict::RuleProven);
}

/// R8.5 (K19): an anchor that already carries the literal it forbids is a
/// WHOLE-COMMAND BAN, tried as one - its own call refused, a mention and
/// the shorter anchor let through - and stored wired on the rule track,
/// with the cleaner anchor printed as advice. The retired
/// `teeth:anchor-collapsed` label is never written.
#[tokio::test]
async fn remember_with_a_collapsed_anchor_is_stored_as_a_whole_command_ban() {
    let srv = server();
    let args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "collapsed-1".to_string(),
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
        targets: vec![TargetArg { kind: "command".to_string(), value: "git push --force".to_string() }],
        always: false,
    };
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(reply.contains("teeth: wired, not proven - a whole-command ban: refuses 'git push --force x'"), "{reply}");
    assert!(reply.contains("'echo git push --force'") && reply.contains("'git --version'") && reply.contains("'git push'"), "{reply}");
    assert!(
        reply.contains("Advice: bind to 'git push' with the literal '--force' - THOR tried exactly that and it bites"),
        "{reply}"
    );
    let get_reply = srv.get(Parameters(GetArgs { id: "collapsed-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
    assert!(!item.tags.iter().any(|t| t == model::store::TEETH_ANCHOR_COLLAPSED_TAG), "{:?}", item.tags);
    assert!(item.check.is_some(), "a ban is on the rule track with its check");
}

/// A `Forbidden` check that reaches nothing (a path anchor only) does not
/// bite: it is NOT stored, and with nothing in the text to
/// build a tooth from the rule lands as a note that quotes the dropped
/// check and why.
#[tokio::test]
async fn remember_with_an_unreachable_forbidden_check_drops_it_and_stores_a_note() {
    let srv = server_knowing(&["p"]);
    let mut args = RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "unreachable-1".to_string(),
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
    args.project = Some("p".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "some/file.rs".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(reply.contains("teeth: note - your check (forbidden '--force') was not stored: nothing could be tried"), "{reply}");
    let item: Item = serde_json::from_str(&srv.get(Parameters(GetArgs { id: "unreachable-1".to_string(), fired: None })).await).unwrap();
    assert!(item.check.is_none());
    assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG));
}

/// G8.10 (PR box, MCP half): a revise that changes only the TEXT of a
/// wired rule changes what a trial tried, so it reruns the trial - the old
/// label is never carried, the new record is written with the revise.
#[tokio::test]
async fn revise_that_changes_only_text_reruns_the_trial_and_never_carries_the_old_label() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: "stable-1".to_string(),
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
    })).await;
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    let seq_before = model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len();

    let mut args = bare_revise("stable-1");
    args.text = Some("never force-push with --force, not even on a branch".to_string());
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(reply.contains("teeth: wired, not proven"), "the text change was tried again: {reply}");
    assert!(!reply.contains("teeth unchanged"), "{reply}");
    assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "stable-1"), model::store::CurrentVerdict::RuleWired);
    assert_eq!(model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len(), seq_before + 1);
}

/// THE ADVICE THE FILING GATE GIVES MUST WORK. A rule stored
/// before the trial existed has no verdict; the filing refusal tells the
/// writer that a revise naming only its id runs THOR's trial on it as it
/// stands. End to end: refused, bare revise (tried: wired), still refused
/// (wired is carried by an open point or a real refusal), a real refusal
/// under the check, filed.
#[tokio::test]
async fn a_bare_revise_of_an_undecided_heavy_rule_runs_the_trial_and_its_verdict_settles_filing() {
    // The session this server writes for: a filing needs one.
    // Not UUID-shaped, so no transcript is ever looked for.
    const EVALUATOR: &str = "lib-evaluator";
    let srv = server_knowing(&["test-project"])
        .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
    let transcripts = tempfile::tempdir().unwrap();
    {
        let mut s = srv.store.lock().unwrap();
        let mut previous = model::store::show(&s, "seed-test-project").unwrap();
        previous.id = "eval-previous".to_string();
        previous.text = "the previous evaluation of test-project".to_string();
        previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_previous").unwrap();
    }
    // Written straight into the log, the way every rule stored before the
    // trial existed got there: no record, no label.
    seed_raw(
        &srv,
        &Item {
            id: "legacy-guard".to_string(),
            kind: Kind::Rule,
            text: "never force-push with --force".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
            severity: Some(Severity::Irreversible),
            project: Some("test-project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check: Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
        },
    );
    srv.store
        .lock()
        .unwrap()
        .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "legacy-guard", None, "{}")
        .unwrap();
    let report = |id: &str| RememberArgs {
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        text: format!("evaluation {id} of test-project\nTHOR-CHANGE: none"),
        ..blank_report(id)
    };

    // A real refusal on record settles nothing: only a verdict.
    let transcripts = tempfile::tempdir().unwrap();
    {
        let mut s = srv.store.lock().unwrap();
        serve::attest::fixture::field_refusal(
            &mut s,
            transcripts.path(),
            FIXTURE_SESSION,
            "legacy-guard",
            "toolu_legacy1",
            "Bash",
            serde_json::json!({"command": "git push --force origin main"}),
            "git push --force origin main",
        );
    }
    // The evaluation starts, and hands the undecided rule to the agent.
    serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
    // A call Claude Code makes: its `_meta` names the tool call.
    let called = |id: &str| {
        let mut meta = Meta::new();
        meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
        meta
    };
    let refused = srv.remember(called("toolu_file1"), RawArgs::default(), Parameters(report("eval-new"))).await;
    assert!(refused.contains("REFUSED") && refused.contains("legacy-guard"), "{refused}");
    assert!(refused.contains("retest --id 'legacy-guard'"), "the way on is named: {refused}");
    assert!(refused.contains("mcp__thor__revise with only the rule's id"), "{refused}");

    let reply = srv.revise(called("toolu_revise1"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(reply.contains("teeth: proven"), "a bare revise of an undecided rule runs the trial, and the refusal proves it: {reply}");
    assert_eq!(
        model::store::current_verdict(&srv.store.lock().unwrap(), "legacy-guard"),
        model::store::CurrentVerdict::RuleProven
    );
    // A second bare revise runs nothing: the record still matches.
    let again = srv.revise(called("toolu_revise2"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
    assert!(again.contains("teeth unchanged: the trial at log seq"), "{again}");
    // Those revises are this turn's own: checked when the turn ends.
    let waiting = srv.remember(called("toolu_file2"), RawArgs::default(), Parameters(report("eval-new"))).await;
    assert!(waiting.contains(model::store::TURN_NOT_ENDED), "{waiting}");
    // The turn ends: the Stop records both calls as attested.
    assert_eq!(serve::attest::fixture::attest_every_write(&mut srv.store.lock().unwrap(), EVALUATOR), 2);
    let filed = srv.remember(called("toolu_file3"), RawArgs::default(), Parameters(report("eval-new"))).await;
    assert!(filed.starts_with("stored "), "the trial's verdict settles it, so filing goes through: {filed}");
    assert!(filed.contains("teeth: 1 rule(s) on the frozen batch and A4 list, all settled."), "{filed}");
    // A side door files nothing, whatever is settled.
    let side = srv.remember(Meta::new(), RawArgs::default(), Parameters(report("eval-newer"))).await;
    assert!(side.contains("not coming through a THOR tool call") && side.contains("no toolUseId in the call's _meta"), "{side}");
}

/// Severity is part of what a trial tries (its fingerprint), so a revise
/// that changes ONLY the severity runs the trial again - lowering it is no
/// way around one, and raising it is tried like any change.
#[tokio::test]
async fn a_revise_that_only_changes_severity_runs_the_trial_again() {
    let srv = server();
    let mut args = base_remember("raised-1");
    args.severity = Some("house_style".to_string());
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(stored.starts_with("stored ") && stored.contains("teeth: note - "), "{stored}");
    let first = model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len();

    let mut raise = bare_revise("raised-1");
    raise.severity = Some("irreversible".to_string());
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(raise)).await;
    assert!(reply.starts_with("revised"), "{reply}");
    assert!(reply.contains("teeth: note - "), "a severity change runs the trial: {reply}");
    assert!(!reply.contains("teeth unchanged"), "{reply}");
    assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "raised-1"), model::store::CurrentVerdict::Note);
    assert_eq!(model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len(), first + 1);
}
// ------------------------------------------------- remember/get round trip

/// A Bash call of the record of real calls (`serve::corpus`), `days_ago`
/// days back, in a folder of the fixture.
fn real_bash_call(id: &str, command: &str, days_ago: i64, cwd: &std::path::Path) -> serve::corpus::CallRow {
    serve::corpus::CallRow {
        k: "c".into(),
        id: id.into(),
        t: serve::time::now_unix() - days_ago * 86_400,
        s: "sess0001".into(),
        a: false,
        tool: "Bash".into(),
        cwd: cwd.to_string_lossy().to_string(),
        p: None,
        d: None,
        input: serde_json::json!({"command": command}),
        r: vec![],
        oth: false,
        ok: Some(true),
        h: true,
        cut: false,
        b: String::new(),
    }
}

fn a_forbid_acme_wipe_rule(id: &str) -> RememberArgs {
    RememberArgs {
        id: id.to_string(),
        kind: "rule".to_string(),
        text: "Never run acme-tool with --wipe: it erases the demo volume.".to_string(),
        severity: Some("costly".to_string()),
        tags: vec![],
        falsifier: Some("an acme-tool wipe of the demo volume turns out to be harmless".to_string()),
        check_kind: Some("forbidden".to_string()),
        check_literals: vec!["--wipe".to_string()],
        check_exempt: vec![],
        targets: vec![TargetArg { kind: "command".to_string(), value: "acme-tool".to_string() }],
        always: false,
        ..base_remember(id)
    }
}

/// The owner's standard: a rule is tried against what really
/// happened. At write time the reply says how many real calls of the last
/// 30 days the new rule would have refused, with up to three, and never
/// refuses for it.
#[tokio::test]
async fn a_remember_of_a_rule_that_can_refuse_says_how_many_real_calls_it_would_have_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());
    witness_owner_go_in(&db);
    let rows = [
        real_bash_call("toolu_1", "acme-tool --wipe cache", 3, dir.path()),
        real_bash_call("toolu_2", "acme-tool --wipe all", 2, dir.path()),
        real_bash_call("toolu_3", "acme-tool list", 2, dir.path()),
        real_bash_call("toolu_4", "ls", 1, dir.path()),
    ];
    let text: String = rows.iter().map(|r| format!("{}\n", serde_json::to_string(r).unwrap())).collect();
    std::fs::write(serve::corpus::calls_path(&db), text).unwrap();

    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
    assert!(reply.starts_with("stored "), "informing never refuses: {reply}");
    assert!(
        reply.contains("note: real calls: this rule would refuse 2 of 4 real calls in the last 30 days (2 of them ran fine when they were made)"),
        "{reply}"
    );
    assert_eq!(reply.matches("\n    e.g. ").count(), 2, "{reply}");
    assert!(reply.contains("acme-tool --wipe cache") && reply.contains("acme-tool --wipe all"), "{reply}");

    // A fact that is not a rule with a check says nothing of the kind.
    let plain = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("plain-note", "acme-tool"))).await;
    assert!(plain.starts_with("stored ") && !plain.contains("real calls:"), "{plain}");
}

#[tokio::test]
async fn a_store_with_no_record_of_real_calls_gets_no_note_and_is_not_refused() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::new(&dir.path().join("thor.db")).unwrap());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
    assert!(reply.starts_with("stored ") && !reply.contains("real calls:"), "{reply}");
}

// ------------------------------------------------ the owner's rule for unpinning

#[tokio::test]
async fn remember_of_a_report_with_a_decision_still_writes_and_replies_with_the_proposal() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut args = blank_report("mobile-vikings-notes");
    args.project = Some("some-project".to_string());
    args.text = "Mobile Vikings sends one invoice a month. From now on the invoice is paid by hand.".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored 'mobile-vikings-notes'"), "{reply}");
    assert!(reply.contains("[THOR] This Report holds 1 sentence(s)"), "{reply}");
    assert!(reply.contains("From now on the invoice is paid by hand."), "{reply}");
    assert!(reply.contains("project:\"some-project\""), "{reply}");
    assert!(model::store::show(&srv.store.lock().unwrap(), "mobile-vikings-notes").is_ok());
}

#[tokio::test]
async fn remember_of_a_rule_gets_no_proposal() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut args = base_remember("pay-by-hand");
    args.text = "From now on never force-push to main".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored 'pay-by-hand'"), "{reply}");
    assert!(!reply.contains("[THOR] This Report"), "{reply}");
}
