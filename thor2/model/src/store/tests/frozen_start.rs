use super::*;

/// A SECOND EVALUATION OF A PROJECT ON THE SAME DAY
/// Every text named `eval-<project>-<date>`, which the first
/// evaluation's report already held, so the second one could only
/// overwrite it and never closed. The free id is now named, a filing under
/// the taken one is refused with that id, and filing under it closes the
/// evaluation while the first report stays as it was.
#[test]
fn a_second_evaluation_on_the_same_day_is_told_the_next_free_id_and_closes_under_it() {
    let mut store = EventStore::in_memory().unwrap();
    let day = "2026-11-18";
    let plain = format!("eval-p-{day}");
    assert_eq!(free_evaluation_report_id(&store, "p", day), plain, "nothing holds it yet");

    file_now(&mut store, &eval_report(&plain, "p")).expect("the first evaluation files its report");
    let first_text = show(&store, &plain).unwrap().text;
    assert_eq!(free_evaluation_report_id(&store, "p", day), format!("{plain}-2"));
    assert_eq!(free_evaluation_report_id(&store, "q", day), format!("eval-q-{day}"), "another project is untouched");

    let second = record_start(&mut store, "s", "p");
    assert!(evaluation_still_open(&store, &second, now_unix_secs()));
    let refused = report_id_taken_refusal(&store, &second, &plain, day).expect("the earlier report's id is refused");
    assert!(refused.fix.contains(&format!("'{plain}-2'")) && refused.fix.contains("nothing was written"), "{}", refused.fix);
    assert!(refused.problem.contains(&plain), "{}", refused.problem);
    assert_eq!(report_id_taken_refusal(&store, &second, &format!("{plain}-2"), day), None, "the free id is fine");

    file_in(&mut store, &eval_report(&format!("{plain}-2"), "p"), &second).expect("the free id files");
    assert!(!evaluation_still_open(&store, &second, now_unix_secs()), "filing under -2 closes the second evaluation");
    assert_eq!(show(&store, &plain).unwrap().text, first_text, "the first report is untouched");
    assert_eq!(free_evaluation_report_id(&store, "p", day), format!("{plain}-3"));
    assert_eq!(
        report_id_taken_refusal(&store, &second, &format!("{plain}-2"), day),
        None,
        "a correction of the evaluator's own report of this evaluation stays allowed"
    );
}

/// A report id with two heads fails `show`, and it must still count as
/// taken: otherwise another evaluation could be filed under it. A diverged
/// id is taken, with the usual refusal.
#[test]
fn a_diverged_report_id_counts_as_taken_and_names_the_next_free_id() {
    let mut store = EventStore::in_memory().unwrap();
    let day = "2026-11-18";
    let id = format!("eval-p-{day}");
    store.append_event("s1", "l1", "test", EventKind::FactCreated, &id, None, "not json").unwrap();
    store.append_event("s1", "l1", "test", EventKind::FactRevised, &id, Some("stale"), "also not json").unwrap();
    assert!(matches!(show(&store, &id), Err(ReadError::Diverged(_))), "the fixture is diverged");

    let start = record_start(&mut store, "s", "p");
    let refused = report_id_taken_refusal(&store, &start, &id, day).expect("a diverged id is taken");
    assert!(refused.fix.contains(&format!("'{id}-2'")) && refused.fix.contains("nothing was written"), "{}", refused.fix);
    assert!(refused.problem.contains(&id), "{}", refused.problem);
    assert_eq!(report_id_taken_refusal(&store, &start, &format!("{id}-2"), day), None, "the next id is free");
}

/// A point in the OWNER QUEUE - its subject carried by a valid
/// evaluation, still blocked at the next start - holds no filing: the
/// report of that next evaluation files. It counts against the owner's
/// budget, and only more than `OPEN_POINTS_OWNER_BUDGET` of them open the
/// owner's session with the banner.
#[test]
fn a_point_in_the_owner_queue_does_not_hold_the_filing() {
    let mut store = EventStore::in_memory().unwrap();
    let blocker = Blocker::NoWorkingCopy { project: "q".to_string() };
    let mut held = heavy_command_rule("q-file", "q");
    held.check = Some(Check::Contains { path: "README.md".to_string(), literal: "alpha line".to_string() });
    legacy(&mut store, &held);
    let machine = SystemActor::new(EVAL_MACHINE_ACTOR);
    let point_id = machine_point_id("q", &blocker);
    write_machine_point(&mut store, machine, "s1", "q", &blocker, "fixture point: no working copy of q").unwrap();
    let carried = |carried_by: Vec<Carrier>| MachinePass {
        blocked: 1,
        items: vec![machine_item("q-file", MachineOutcome::Blocked, "no working copy", Some(&blocker))],
        points: vec![MachinePoint {
            id: point_id.clone(),
            blocker: MachineBlocker::of(&blocker),
            rules: vec!["q-file".to_string()],
            carried_by,
        }],
        ..MachinePass::default()
    };
    let first = record_start_only(&mut store, "s1", "q");
    record_evaluation_batch(&mut store, machine, &first, "fixture, decided", vec![], 0, vec![], carried(vec![])).unwrap();
    assert!(owner_queue(&store, "q").unwrap().is_empty(), "no valid evaluation has carried it yet");

    // The validator's record of a valid filing while the point held.
    let validation = EvaluationValidation {
        valid: true,
        why: String::new(),
        drift: false,
        report: "eval-q-1".to_string(),
        report_seq: 1,
        project: Some("q".to_string()),
        session: "s1".to_string(),
        agent: None,
        started_seq: Some(first.frozen.started_seq),
        filed_seq: Some(first.frozen.started_seq + 2),
        filed_at: Some("2026-09-29T10:00:00Z".to_string()),
        machine_sha256: Some("x".to_string()),
        verdicts: VerdictShares::default(),
        carry: vec![CarryEntry { subject: "q".to_string(), carried: 0, session: "s1".to_string(), agent: None }],
    };
    let validator = SystemActor::new(EVAL_VALIDATOR_ACTOR);
    assert!(record_evaluation_validation(&mut store, validator, &validation).unwrap().is_some());
    assert!(record_evaluation_validation(&mut store, validator, &validation).unwrap().is_none(), "recorded once");
    let err = record_evaluation_validation(&mut store, machine, &validation).unwrap_err().to_string();
    assert!(err.contains("eval-validator only"), "{err}");

    let queue = owner_queue(&store, "q").unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!((queue[0].0.id.as_str(), queue[0].1.len()), (point_id.as_str(), 1));
    assert_eq!(carriers_in_words(&queue[0].1), "session s1 on 2026-09-29");
    assert_eq!(owner_queue_banner("q", queue.len()), None, "within the budget: no banner");
    assert_eq!(owner_queue_banner("q", OPEN_POINTS_OWNER_BUDGET), None);
    assert_eq!(
        owner_queue_banner("q", OPEN_POINTS_OWNER_BUDGET + 1),
        Some(format!(
            "[THOR] {} open points wait on YOU in q (budget {OPEN_POINTS_OWNER_BUDGET}) - each one says what to do, step by step",
            OPEN_POINTS_OWNER_BUDGET + 1
        ))
    );

    // The next evaluation, the point in the owner queue: the report files.
    let carriers = carriers_of(&store, "q", "q", i64::MAX);
    let second = record_start_only(&mut store, "s2", "q");
    let second = record_evaluation_batch(&mut store, machine, &second, "fixture, decided", vec![], 0, vec![], carried(carriers)).unwrap();
    let filed = file_in(&mut store, &eval_report("eval-q-2", "q"), &second).expect("an owner-queue point holds no filing");
    let text = show(&store, "eval-q-2").unwrap().text;
    assert!(
        text.contains(&format!("'{point_id}' about 'q' (no-working-copy): holds 1 rule(s); carried by 1 valid evaluation(s) - in the owner queue: the owner decides - the last 1: session s1 on 2026-09-29")),
        "{text}"
    );
    assert!(filed.seq > second.seq);
}

#[test]
fn start_record_round_trips_its_frozen_lists() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("rt-judge", "rt"));
    serve_in(&mut store, "rt-session", "rt-judge", JUDGEMENT_DEBT_AFTER);
    legacy_thinly_answered(&mut store, "rt-owed", Some("rt"));
    declare(&mut store, "s", "l", "a", &open_point("open-rt-1", "rt")).unwrap();
    let start = record_start(&mut store, "rt-session", "rt");

    assert_eq!(start.id, format!("evaluation-start-rt-{}", start.frozen.started_seq));
    assert_eq!(start.seq, start.frozen.started_seq + 1, "written right at the tip it froze");
    assert_eq!(start.frozen.judgement, vec!["rt-judge".to_string()]);
    assert_eq!(start.frozen.batch, Some(vec!["rt-owed".to_string()]));
    assert_eq!(start.frozen.batch_later, 0);
    assert_eq!(start.frozen.a4_list, Some(vec![]));
    assert_eq!(start.frozen.open_points, vec!["open-rt-1".to_string()]);
    assert_eq!(start.frozen.machine.as_ref().map(|m| m.needs_agent), Some(1));

    assert_eq!(open_evaluation_start(&store, "rt-session", "rt"), Some(start.clone()), "read back from the log");
    assert_eq!(evaluation_starts_of_session(&store, "rt-session"), vec![start.clone()]);
    assert_eq!(open_evaluation_start(&store, "another-session", "rt"), None);
    // Two events, both by eval-machine in the evaluating session: the
    // start record with no batch, then the ONE revise that adds it.
    let events = store.get_events_by_entity(&start.id).unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![EventKind::FactCreated, EventKind::FactRevised]);
    assert!(events.iter().all(|e| e.actor == EVAL_MACHINE_ACTOR && e.session_id == "rt-session"));
    assert!(!events[0].body.contains("\"batch\":"), "the start record is written before the batch exists: {}", events[0].body);
    assert!(frozen_of(&events[0].body).is_some_and(|f| !f.decided() && f.judgement == start.frozen.judgement));
    assert_eq!(start.batch_seq, Some(events[1].seq));
    let event = events.last().unwrap();
    assert!(event.body.ends_with(&format!(",\"frozen\":{}}}", serde_json::to_string(&start.frozen).unwrap())), "{}", event.body);
    let item = show(&store, &start.id).unwrap();
    assert_eq!((item.kind, item.tags.clone()), (Kind::Report, vec![EVALUATION_START_TAG.to_string()]));

    // Only eval-machine writes one, and never twice on one id.
    let again = Item { text: "again".to_string(), ..item.clone() };
    assert!(record_evaluation_start(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &again, &start.frozen).is_err());
    let other = Item { id: evaluation_start_id("rt", 999_999), ..item.clone() };
    assert!(record_evaluation_start(&mut store, SystemActor::new("retest"), &other, &start.frozen).is_err());
    let err = declare(&mut store, "s", "l", "mcp", &other).unwrap_err();
    assert!(err.to_string().contains("does not begin with 'evaluation-start-'"), "{err}");
    assert_eq!(evaluation_starts_of_session(&store, "rt-session").len(), 1);
}

/// A verdict outside an attested THOR call - a `serve mark` from a
/// shell - before the start cannot shrink the frozen list; an attested
/// one can.
#[test]
fn an_unattested_verdict_does_not_shrink_the_frozen_list() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ua-1", "ua-2", "ua-3"] {
        declare_noted(&mut store, &light_command_rule(id, "ua"));
        serve_in(&mut store, "ua-session", id, JUDGEMENT_DEBT_AFTER);
    }
    mark_verified(&mut store, "ua-1", "shell", false);
    store.append_event("shell", "shell", "cli", EventKind::ItemMarkedNoise, "ua-2", None, "{}").unwrap();
    mark_verified(&mut store, "ua-3", "ua-session", true);
    let start = record_start(&mut store, "ua-session", "ua");
    assert_eq!(start.frozen.judgement, vec!["ua-1".to_string(), "ua-2".to_string()], "only the attested verdict cleared its item");
}

#[test]
fn verdict_from_another_session_does_not_settle_the_judgement_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("vs-item", "vs"));
    serve_in(&mut store, "vs-session", "vs-item", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "vs-session", "vs");
    assert_eq!(start.frozen.judgement, vec!["vs-item".to_string()]);

    mark_verified(&mut store, "vs-item", "another-session", true);
    mark_verified(&mut store, "vs-item", "vs-session", false);
    let err = file_in(&mut store, &eval_report("eval-vs-1", "vs"), &start).unwrap_err();
    assert!(err.to_string().contains("'vs-item'"), "another session's verdict, and an unattested one, settle nothing: {err}");

    mark_verified(&mut store, "vs-item", "vs-session", true);
    file_in(&mut store, &eval_report("eval-vs-1", "vs"), &start).expect("this session's attested verdict settles it");
}

/// Folding a listed item into another (an attested retract) settles
/// it; the same retract from a shell does not; a listed item pinned
/// mid-evaluation is skipped. None of them holds the filing for good: the
/// unattested one can still be skipped with a reason.
#[test]
fn an_attested_retract_after_the_start_settles_a_listed_item() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ar-folded", "ar-shell", "ar-pinned"] {
        declare_noted(&mut store, &light_command_rule(id, "ar"));
        serve_in(&mut store, "ar-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "ar-session", "ar");
    assert_eq!(start.frozen.judgement.len(), 3);

    let folded = retract(&mut store, "ar-session", "l", "mcp", "ar-folded", "folded into 'ar-pinned'", None).unwrap();
    attest(&mut store, "ar-session", "ar-folded", folded.seq);
    let mut pinned = show(&store, "ar-pinned").unwrap();
    let before = pinned.clone();
    pinned.bindings.push(Binding::Always);
    let pin = revise(&mut store, "ar-session", "l", "mcp", &before, &pinned).unwrap();
    attest(&mut store, "ar-session", "ar-pinned", pin.seq);

    let judgement = evaluation_judgement_owed(&store, &start, &[]).unwrap();
    assert_eq!(judgement.settled, vec!["ar-folded".to_string()]);
    assert_eq!(judgement.owed, vec!["ar-shell".to_string()], "nothing was done about this one yet");
    assert!(!judgement.owed.contains(&"ar-pinned".to_string()) && !judgement.settled.contains(&"ar-pinned".to_string()), "pinned: skipped");
    assert!(frozen_writes_in_window(&store, &start, None).unwrap().outside.is_empty(), "attested writes are no side door");

    let mut skipping = eval_report("eval-ar-1", "ar");
    skipping.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}ar-shell:its command is gone and I never saw it fire"));
    file_in(&mut store, &skipping, &start).expect("the one left owed can be skipped with a reason");
}

/// The same retract from a shell - no stamp of the tool server - is
/// a write to a frozen item behind the evaluation. It settles nothing,
/// the filing is refused naming the item, the log seq and the door, and
/// once the start record is closed as void the session has no evaluation
/// open any more. THOR's own writes in the window (a retest, the machine
/// pass, the attester) never do that.
#[test]
fn a_side_door_write_to_a_frozen_item_refuses_the_filing_and_voids_the_evaluation() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["sd-shell", "sd-machine"] {
        declare_noted(&mut store, &light_command_rule(id, "sd"));
        serve_in(&mut store, "sd-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "sd-session", "sd");
    assert_eq!(start.frozen.judgement.len(), 2);

    // THOR's own writes: a revise by the retest, and the attester's record.
    let rule = show(&store, "sd-machine").unwrap();
    let record = sealed(&rule, RecordedVerdict::Note);
    let by_retest =
        revise_tried_scoped(&mut store, "retest", "retest", SystemActor::new("retest"), &rule, &rule, &rule, None, None, Some(&record), None, None)
            .unwrap();
    assert_eq!(by_retest.actor, "retest");
    mark_verified(&mut store, "sd-machine", "sd-session", true);
    mark_verified(&mut store, "sd-shell", "sd-session", true);
    assert_eq!(frozen_writes_in_window(&store, &start, None).unwrap(), FrozenWrites::default(), "machine writes and verdicts void nothing");
    assert!(check_evaluation_report_filing(&store, &eval_report("eval-sd-1", "sd"), FilingContext::new(INFLIGHT_UNSEEN, start.clone()).as_ref()).is_none());

    let shell = retract(&mut store, "shell", "l", "cli", "sd-shell", "fixture-command-sd-shell no longer exists", None).unwrap();
    let written = frozen_writes_in_window(&store, &start, None).unwrap();
    assert_eq!(written.outside.len(), 1, "{written:?}");
    assert_eq!((written.outside[0].id.as_str(), written.outside[0].seq), ("sd-shell", shell.seq));
    assert!(written.outside[0].door.contains("written by 'cli' with no stamp of THOR's tool server"), "{:?}", written.outside[0]);
    assert_eq!(frozen_writes_in_window(&store, &start, Some(shell.seq - 1)).unwrap().outside.len(), 0, "truncated before it: nothing");

    let err = file_in(&mut store, &eval_report("eval-sd-1", "sd"), &start).unwrap_err().to_string();
    assert!(
        err.starts_with(&format!("'sd-shell' was changed at log seq {} outside an attested THOR call of this evaluation (", shell.seq)),
        "{err}"
    );
    assert!(err.contains("An evaluation whose list was changed behind it cannot count. The next Stop starts a fresh evaluation with a fresh list"), "{err}");
    assert!(show(&store, "eval-sd-1").is_err(), "nothing filed");

    // Closing it: one more revise by eval-machine on the start record.
    assert_eq!(open_evaluation_start(&store, "sd-session", "sd").map(|s| s.id), Some(start.id.clone()));
    let actor = || SystemActor::new(EVAL_MACHINE_ACTOR);
    assert!(record_evaluation_void(&mut store, SystemActor::new("retest"), &start, &written.outside[0]).is_err(), "eval-machine only");
    let void = record_evaluation_void(&mut store, actor(), &start, &written.outside[0]).unwrap();
    assert_eq!(void.frozen.void.as_ref(), Some(&written.outside[0]));
    assert_eq!(void.batch_seq, start.batch_seq, "the batch record's seq stays the batch record's");
    assert_eq!(open_evaluation_start(&store, "sd-session", "sd"), None, "a void evaluation is not open");
    let events = store.get_events_by_entity(&start.id).unwrap();
    assert_eq!(events.len(), 3, "the start, the batch record, the void mark");
    assert!(events.iter().all(|e| e.actor == EVAL_MACHINE_ACTOR));
    assert!(show(&store, &start.id).unwrap().text.contains("THIS EVALUATION IS VOID: 'sd-shell' was changed at log seq"));
    let again = record_evaluation_void(&mut store, actor(), &start, &written.outside[0]).unwrap();
    assert_eq!(again, void, "voided once");
    assert_eq!(store.get_events_by_entity(&start.id).unwrap().len(), 3);
    // Filing under the void record is refused with the same sentence,
    // and the refusal for "nothing open" names why.
    let err = file_in(&mut store, &eval_report("eval-sd-1", "sd"), &void).unwrap_err().to_string();
    assert!(err.starts_with("'sd-shell' was changed at log seq"), "{err}");
    let none = no_open_evaluation_refusal(&store, "sd-session", "sd");
    assert!(none.problem.contains("is void: 'sd-shell' was changed at log seq"), "{}", none.problem);
    // A fresh start has a fresh list: the retracted item is not on it.
    let fresh = record_start(&mut store, "sd-session", "sd");
    assert_eq!(fresh.frozen.judgement, Vec::<String>::new(), "sd-machine was judged, sd-shell is gone");
    file_in(&mut store, &eval_report("eval-sd-1", "sd"), &fresh).expect("the fresh evaluation files");
}

/// A write of the filing turn: stamped as the evaluating session's own
/// THOR call, not verified yet. It counts as not yet attested, and the
/// refusal says to end the turn once - it is never a side door.
#[test]
fn a_write_of_the_filing_turn_is_not_yet_attested_and_the_refusal_says_end_the_turn() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["tn-marked", "tn-folded"] {
        declare_noted(&mut store, &light_command_rule(id, "tn"));
        serve_in(&mut store, "tn-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "tn-session", "tn");
    let stamp = |tool_use_id: &str| Att {
        tool_use_id: Some(tool_use_id.to_string()),
        args_sha256: "fixture".to_string(),
        session_hint: Some("tn-session".to_string()),
        inflight: Some(INFLIGHT_UNSEEN.to_string()),
        side_door: None,
        unpin: None,
    };
    let body = with_att(serde_json::json!({"id": "tn-marked"}).to_string(), Some(&stamp("toolu_mark"))).unwrap();
    let mark = store.append_event("tn-session", "tn-session", "mcp", EventKind::ItemMarkedUseful, "tn-marked", None, &body).unwrap();
    let fold = retract(&mut store, "tn-session", "l", "mcp", "tn-folded", "folded into 'tn-marked'", Some(&stamp("toolu_fold"))).unwrap();

    let judgement = evaluation_judgement_owed(&store, &start, &[]).unwrap();
    assert_eq!(judgement.owed.len(), 2, "{judgement:?}");
    assert_eq!(judgement.unverified, vec![("tn-folded".to_string(), fold.seq), ("tn-marked".to_string(), mark.seq)]);
    let written = frozen_writes_in_window(&store, &start, None).unwrap();
    assert!(written.outside.is_empty(), "a call of this session waiting for its check is no side door: {written:?}");
    assert_eq!(written.pending, vec![("tn-folded".to_string(), fold.seq)]);

    let err = file_in(&mut store, &eval_report("eval-tn-1", "tn"), &start).unwrap_err().to_string();
    assert!(err.contains(TURN_NOT_ENDED), "{err}");
    assert!(err.contains("the verdicts you gave in this turn are checked when the turn ends - end the turn once, then file again"), "{err}");
    assert!(err.contains(&format!("'tn-marked' (its verdict at log seq {})", mark.seq)), "{err}");

    // The turn ends: the Stop records both as attested.
    attest(&mut store, "tn-session", "tn-marked", mark.seq);
    attest(&mut store, "tn-session", "tn-folded", fold.seq);
    file_in(&mut store, &eval_report("eval-tn-1", "tn"), &start).expect("verified, so the report files");
}

/// A write of ANOTHER session in the window, still waiting for its own
/// session's check, is not listed as "checked at the end of this turn" in
/// this session's machine section: that session's Stop attests it.
#[test]
fn another_sessions_pending_write_is_not_listed_as_checked_at_the_end_of_this_turn() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("ow-rule", "ow"));
    serve_in(&mut store, "ow-session", "ow-rule", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "ow-session", "ow");
    let stamp = |session: &str, tool_use_id: &str| Att {
        tool_use_id: Some(tool_use_id.to_string()),
        args_sha256: "fixture".to_string(),
        session_hint: Some(session.to_string()),
        inflight: Some(INFLIGHT_UNSEEN.to_string()),
        side_door: None,
        unpin: None,
    };
    let theirs = with_att(serde_json::json!({"id": "ow-rule"}).to_string(), Some(&stamp("other-session", "toolu_theirs"))).unwrap();
    store.append_event("other-session", "other-session", "mcp", EventKind::ItemMarkedNoise, "ow-rule", None, &theirs).unwrap();
    let ours = with_att(serde_json::json!({"id": "ow-rule"}).to_string(), Some(&stamp("ow-session", "toolu_ours"))).unwrap();
    let mine = store.append_event("ow-session", "ow-session", "mcp", EventKind::ItemMarkedUseful, "ow-rule", None, &ours).unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("checked at the end of this turn: 1 write(s)."), "{section}");
    assert!(section.contains(&format!("at log seq {}: a THOR call not verified yet", mine.seq)), "{section}");
    assert!(!section.contains("toolu_theirs") && section.matches("a THOR call not verified yet").count() == 1, "{section}");
}

/// At the store: a verdict on an item that is NOT on the frozen
/// list settles nothing on it, and neither does an unattested verdict on
/// one that is - a side-door mark, a mark from another session. The list
/// stays owed for exactly those ids, and the evaluation is not voided: a
/// verdict is no write to the item.
#[test]
fn off_list_and_unattested_verdicts_do_not_settle_the_list() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ol-a", "ol-b", "ol-c"] {
        declare_noted(&mut store, &light_command_rule(id, "ol"));
        serve_in(&mut store, "ol-session", id, JUDGEMENT_DEBT_AFTER);
    }
    declare_noted(&mut store, &light_command_rule("ol-off-list", "ol"));
    serve_in(&mut store, "ol-session", "ol-off-list", 3);
    let start = record_start(&mut store, "ol-session", "ol");
    assert_eq!(start.frozen.judgement, vec!["ol-a".to_string(), "ol-b".to_string(), "ol-c".to_string()]);

    // Off the list: an attested verdict of this very session.
    mark_verified(&mut store, "ol-off-list", "ol-session", true);
    // On the list, none attested for this session: a side-door client
    // (recorded unattested), a shell mark with no stamp at all (never
    // recorded), another session's attested verdict.
    mark_verified(&mut store, "ol-a", "ol-session", false);
    store.append_event("shell", "shell", "cli", EventKind::ItemMarkedUseful, "ol-b", None, "{}").unwrap();
    mark_verified(&mut store, "ol-c", "another-session", true);

    let judgement = evaluation_judgement_owed(&store, &start, &[]).unwrap();
    assert_eq!(judgement.owed, vec!["ol-a".to_string(), "ol-b".to_string(), "ol-c".to_string()]);
    assert!(judgement.settled.is_empty() && judgement.unverified.is_empty(), "{judgement:?}");
    assert_eq!(frozen_writes_in_window(&store, &start, None).unwrap(), FrozenWrites::default(), "a verdict voids nothing");
    let err = file_in(&mut store, &eval_report("eval-ol-1", "ol"), &start).unwrap_err().to_string();
    assert!(err.contains("3 item(s) fired in this session"), "{err}");
    for id in ["'ol-a'", "'ol-b'", "'ol-c'"] {
        assert!(err.contains(id), "{id}: {err}");
    }
    assert!(!err.contains("ol-off-list"), "the off-list item is not this report's: {err}");

    // The machine section of the report that does file lists them as
    // side doors, and the three items as skipped.
    let mut skipping = eval_report("eval-ol-1", "ol");
    for id in ["ol-a", "ol-b", "ol-c"] {
        skipping.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}{id}:judged through a side door, never read here"));
    }
    file_in(&mut store, &skipping, &start).expect("skipped with a reason");
    let text = show(&store, "eval-ol-1").unwrap().text;
    assert!(text.contains("totals: 0 useful, 0 noise, 3 skipped"), "{text}");
    let side = text.split("SIDE DOORS: ").nth(1).expect("the side-door block");
    assert!(side.starts_with("2 write(s) outside an attested THOR call during the evaluation itself (log seq "), "{side}");
    assert!(side.contains("- 'ol-a' item_marked_useful at log seq") && side.contains("fixture: no toolUseId in the call's _meta"), "{side}");
    assert!(side.contains("- 'ol-b' item_marked_useful at log seq") && side.contains("written by 'cli' with no stamp"), "{side}");
    assert!(!side.contains("'ol-c'") && !side.contains("ol-off-list"), "an attested call of any session is no side door: {side}");
}

#[test]
fn a_closing_write_conflicts_when_another_writer_got_in_after_the_head_was_read() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start_only(&mut store, "cw-session", "cw");
    let events = store.get_events_by_entity(&start.id).unwrap();
    let head_seen = single_head(&events, &start.id).unwrap();
    // Another writer closes the record first: the head moves on.
    let intervening = decide_start(&mut store, &start, vec![], 0, vec![], vec![]);
    let events_after = store.get_events_by_entity(&start.id).unwrap().len();
    let body = store.get_events_by_entity(&start.id).unwrap().last().unwrap().body.clone();
    let result = append_closing(&mut store, EVAL_MACHINE_ACTOR, &start.frozen.session, &start.id, &head_seen, &body);
    assert!(result.is_err(), "a write on a head that is no longer current must conflict");
    assert_eq!(store.get_events_by_entity(&start.id).unwrap().len(), events_after, "nothing was written over the newer head");
    assert!(show(&store, &start.id).is_ok());
    assert!(intervening.batch_seq.is_some(), "the intervening writer's batch is the one that stands");
}

/// A start record frozen by v2.6.13 has no owner-asked lines: it still reads, with none.
#[test]
fn a_frozen_signals_record_from_before_the_owner_asked_lines_still_reads() {
    let mut value = serde_json::to_value(SignalsSoFar::default()).unwrap();
    let fields = value.as_object_mut().unwrap();
    assert!(fields.remove("owner_asked").is_some() && fields.remove("owner_asked_more").is_some());
    let read: SignalsSoFar = serde_json::from_value(value).expect("the old form is not damage");
    assert!(read.owner_asked.is_empty());
    assert_eq!(read.owner_asked_more, 0);
}
