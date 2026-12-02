use super::*;

#[tokio::test]
async fn remember_refuses_a_caller_supplied_teeth_tag_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("forged-1");
    args.tags = vec![model::store::TEETH_PROVEN_TAG.to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("invalid 'tags'"), "{reply}");
    assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
}

#[tokio::test]
async fn revise_refuses_a_caller_supplied_teeth_tag_and_changes_nothing() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("forged-2"))).await;
    let mut args = bare_revise("forged-2");
    args.tags = Some(vec![model::store::TEETH_INFORMING_TAG.to_string()]);
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("invalid 'tags'"), "{reply}");
    assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");
}

/// An evaluation start record is THOR's own. A remember on an
/// id beginning with 'evaluation-start-', or carrying its tag, is refused
/// with the way on, and writes nothing.
#[tokio::test]
async fn remember_with_an_evaluation_start_id_is_refused_and_writes_nothing() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("evaluation-start-x"))).await;
    assert!(reply.contains("invalid 'id'"), "{reply}");
    assert!(reply.contains("Give your own item an id that does not begin with 'evaluation-start-'"), "{reply}");

    let mut args = base_remember("a-start-of-my-own");
    args.tags = vec![model::store::EVALUATION_START_TAG.to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("invalid 'tags'") && reply.contains("Drop 'evaluation-start' from the tags"), "{reply}");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
}

/// FIELD TEST 13, D1: a tool server older than the installed checker
/// refuses to FILE an evaluation report (it would be on file and dead),
/// before it writes, with the plain fix. Nothing else is touched.
#[test]
fn a_report_is_refused_when_the_installed_checker_reads_another_renderer_format() {
    let mut report = remembered_item(&base_remember("eval-demo-2026-10-08")).unwrap();
    report.kind = Kind::Report;
    report.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
    let newer = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV + 1);
    let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(newer.clone())).unwrap_err();
    assert!(refused.starts_with("REFUSED: this tool server renders the evaluation machine section in format"), "{refused}");
    assert!(refused.contains("restart Claude") && refused.contains("Nothing was written"), "{refused}");
    let same = format!(
        "serve 2.5.0 (build 0123456789ab, renderer {}, filing {})\n",
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV
    );
    assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(same.clone())).is_ok());
    // ANOTHER BUILD, THE SAME FORMATS: a small fix install (another build id, another version
    // even) changes neither number, so a tool server started before it still files, and it counts.
    let other_build = format!(
        "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV
    );
    assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(other_build.clone())).is_ok());
    // A different FILING format refuses, with the same renderer.
    let other_filing = format!(
        "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV + 1
    );
    let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(other_filing.clone())).unwrap_err();
    assert!(refused.contains("filing format") && refused.contains("would not count"), "{refused}");
    // An older checker that prints no filing number is judged on the renderer alone.
    let no_filing = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV);
    assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(no_filing.clone())).is_ok());
    assert!(refuse_a_filing_the_checker_would_not_count(&report, || None).is_ok(), "no checker to ask: nothing refused");
    // A report that is not an evaluation filing never even asks.
    report.tags.clear();
    assert!(refuse_a_filing_the_checker_would_not_count(&report, || panic!("asked for a plain report")).is_ok());
}

/// R14.4: open points are written and closed by THOR itself. A
/// remember carrying the tag `open-point` - or an `about:` or `blocker:`
/// tag - is refused with the way on, and writes nothing; so is a revise
/// that would put one on an existing item. A legacy open point already in
/// the store can still be corrected and retracted.
#[tokio::test]
async fn remember_with_the_open_point_tag_is_refused() {
    let srv = server();
    for tag in ["open-point", "about:fx-heavy-02", "blocker:no-working-copy"] {
        let mut args = base_remember("open-fx-heavy-02");
        args.tags = vec![tag.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(
            reply.starts_with("REFUSED: open points are written and closed by THOR itself; settle the rule instead - the start note says how"),
            "{tag}: {reply}"
        );
        assert!(reply.contains("mcp__thor__revise with only the rule's id"), "the way on is one the agent can run: {reply}");
    }
    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");

    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
    let mut args = bare_revise("plain-item");
    args.tags = Some(vec!["open-point".to_string()]);
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("REFUSED: open points are written and closed by THOR itself"), "{reply}");
    let tags = model::store::show(&srv.store.lock().unwrap(), "plain-item").unwrap().tags;
    assert!(!tags.contains(&"open-point".to_string()), "nothing changed: {tags:?}");

    // A legacy point (what an agent filed before this build), written raw:
    // a revise that keeps the tag it already has is not adding one.
    {
        let mut store = srv.store.lock().unwrap();
        let legacy = Item {
            id: "open-legacy-1".to_string(),
            kind: Kind::Report,
            text: "fx-heavy-02 still needs a real call, later.".to_string(),
            bindings: vec![],
            severity: None,
            project: Some("demo".to_string()),
            tags: vec!["open-point".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let body = model::store::canonical_body(&legacy).unwrap();
        store.append_event("s", "l", "mcp", thor_core::event_store::EventKind::FactCreated, &legacy.id, None, &body).unwrap();
    }
    let mut args = bare_revise("open-legacy-1");
    args.tags = Some(vec!["open-point".to_string(), "carried:1".to_string()]);
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("revised 'open-legacy-1'"), "{reply}");
    let reply = srv
        .retract(
            Meta::new(),
            RawArgs::default(),
            Parameters(RetractArgs { id: "open-legacy-1".to_string(), reason: "resolved: the rule has its verdict now".to_string() }),
        )
        .await;
    assert!(reply.starts_with("retracted open-legacy-1"), "a legacy point is still closed by a retraction: {reply}");
}

/// R14.6: THOR's own open point closes itself; a retract of it
/// is refused and writes nothing - and so is a remember or a revise on
/// its id.
#[tokio::test]
async fn retract_of_a_machine_point_is_refused() {
    let srv = server();
    let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
    let retract = |id: &str| RetractArgs { id: id.to_string(), reason: "the project is registered now, closing it by hand".to_string() };
    for id in ["open-no-working-copy-fxp", "open-working-tree-differs-fxp-notes-md"] {
        let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(retract(id))).await;
        assert!(
            reply.starts_with("REFUSED: this open point is THOR's own; it closes itself when its subject settles"),
            "{id}: {reply}"
        );
    }
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("open-no-working-copy-fxp"))).await;
    assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("open-no-working-copy-fxp"))).await;
    assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
    assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing written");
}

/// The same for a revise that would put the start tag on an existing item.
#[tokio::test]
async fn revise_onto_the_evaluation_start_tag_is_refused() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
    let mut args = bare_revise("plain-item");
    args.tags = Some(vec![model::store::EVALUATION_START_TAG.to_string()]);
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("invalid 'tags'") && reply.contains("only THOR writes it"), "{reply}");
    // And a revise of a start record itself, whatever it names.
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("evaluation-start-demo-7"))).await;
    assert!(reply.contains("invalid 'id'") && reply.contains("nothing else may change it"), "{reply}");
}

/// a second evaluation of a project filed under the
/// id of the first one's report. `remember` said "stored" but overwrote
/// the earlier report and the evaluation stayed open. Now the filing is
/// refused with nothing written and the free id named; under that id it
/// files, closes the evaluation, and the earlier report is untouched.
#[tokio::test]
async fn a_filing_under_an_earlier_evaluations_report_id_is_refused_with_the_free_id() {
    const EVALUATOR: &str = "lib-second-evaluator";
    let srv = server_knowing(&["test-project"])
        .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
    let transcripts = tempfile::tempdir().unwrap();
    let earlier_text;
    {
        let mut s = srv.store.lock().unwrap();
        let mut previous = model::store::show(&s, "seed-test-project").unwrap();
        previous.id = "eval-earlier-today".to_string();
        previous.text = "the first evaluation of test-project today".to_string();
        previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_earlier").unwrap();
        earlier_text = model::store::show(&s, "eval-earlier-today").unwrap().text;
    }
    serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
    let called = |id: &str| {
        let mut meta = Meta::new();
        meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
        meta
    };
    let report = |id: &str| RememberArgs {
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        text: format!("the second evaluation, filed as {id}"),
        ..blank_report(id)
    };
    let events_before = srv.store.lock().unwrap().get_next_seq().unwrap();

    let refused = srv.remember(called("toolu_taken"), RawArgs::default(), Parameters(report("eval-earlier-today"))).await;
    let free = {
        let s = srv.store.lock().unwrap();
        let start = model::store::open_evaluation_start(&s, EVALUATOR, "test-project").expect("still open");
        model::store::free_evaluation_report_id(&s, "test-project", &serve::eval_session::started_on(&start.frozen))
    };
    assert!(refused.starts_with("REFUSED") && refused.contains("'eval-earlier-today' already holds an evaluation report"), "{refused}");
    assert!(refused.contains(&format!("'{free}'")) && refused.contains("nothing was written"), "the free id is named: {refused}");
    {
        let s = srv.store.lock().unwrap();
        assert_eq!(s.get_next_seq().unwrap(), events_before, "nothing was written");
        assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is untouched");
    }

    let filed = srv.remember(called("toolu_free"), RawArgs::default(), Parameters(report(&free))).await;
    assert!(filed.starts_with("stored "), "{filed}");
    let s = srv.store.lock().unwrap();
    assert_eq!(model::store::open_evaluation_start(&s, EVALUATOR, "test-project"), None, "filing under the free id closes it");
    assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is still untouched");
}
