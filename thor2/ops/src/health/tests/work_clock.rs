use super::*;

// -------------------------------------- the most recently active session
//
// (fifth rewrite, `serve::usefulness`'s own "evaluation
// debt" section): the sidecar now carries every session's own accrued
// work (`ProjectEvalState::sessions`), so `doctor` names the most
// recently active one and how much more accrued work it needs before
// the next evaluation is due - the closest a cold read gets to the
// per-session detail only a real Stop can know for certain.

/// And part G: doctor names the cadence on every run, with the plan
/// it follows - a small plan when nothing is on record, Max when the sidecar
/// says so.
#[test]
fn cadence_clause_names_the_mode_and_the_plan() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    drop(EventStore::new(&db).unwrap());
    assert_eq!(
        cadence_line(&db),
        "evaluation cadence: once a week per project, never daily (smaller plan) - no plan on record, so the cheap weekly rhythm"
    );
    serve::plan::write(&db, serve::plan::Plan::Max, serve::plan::PlanSource::Confirmed).unwrap();
    assert_eq!(
        cadence_line(&db),
        "evaluation cadence: once a week per project, daily while rot is found (Max plan) - plan max (confirmed)"
    );
    let lines = report(&db, None, None, None, None, None, false, Some("thor"));
    let for_project = cadence_line_for(&db, Some("thor"));
    assert!(for_project.starts_with(&cadence_line(&db)), "{for_project}");
    assert!(for_project.contains("daily rhythm now: no evaluation of it counts"), "{for_project}");
    assert!(lines.iter().any(|l| l == &for_project), "{lines:?}");
}

/// A work-clock sidecar that disagrees with the project's
/// transcripts by more than 15 minutes is named with both numbers; one
/// that agrees is not.
#[test]
fn work_clock_line_names_a_sidecar_the_transcripts_contradict() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    drop(EventStore::new(&db).unwrap());
    let root = dir.path().join("projects");
    let checkout = dir.path().join("checkouts").join("thor");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join(".thor-project"), "thor\n").unwrap();
    let session = "5e1f0c3a-0000-4000-8000-00000000d0c7";
    let now = serve::time::now_unix();
    serve::attest::fixture::work_in(&root, session, &checkout, now - 50 * 60, 45);
    let state = |minutes: i64| serve::usefulness::ProjectEvalState {
        sessions: std::collections::BTreeMap::from([(
            session.to_string(),
            serve::usefulness::SessionWorkState { anchor_unix: Some(now - 3600), accrued_secs: minutes * 60, last_event_unix: Some(now), ..Default::default() },
        )]),
        work: serve::usefulness::SessionWorkState { anchor_unix: Some(now - 3600), accrued_secs: minutes * 60, last_event_unix: Some(now), ..Default::default() },
        ..Default::default()
    };
    seed_eval_debt_state(&db, "thor", state(0));
    let line = work_clock_line_in(&db, Some("thor"), Some(&root)).expect("zeroed: the line must speak");
    assert!(line.contains("the work clock sidecar says 0 min, the transcripts say 45 min"), "{line}");
    seed_eval_debt_state(&db, "thor", state(40));
    assert_eq!(work_clock_line_in(&db, Some("thor"), Some(&root)), None, "within 15 minutes: silent");
    assert_eq!(work_clock_line_in(&db, None, Some(&root)), None, "no project: silent");
}

/// The cross-check counts work since the last evaluation (or the last week), so a helper's
/// file that was last written long before that is not opened. A long conversation has hundreds
/// of finished helpers, and reading the tail of each takes most of doctor's time on a large
/// memory. The file here would add an hour if it were read.
#[test]
fn work_clock_line_does_not_open_a_helper_file_finished_before_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    drop(EventStore::new(&db).unwrap());
    let root = dir.path().join("projects");
    let checkout = dir.path().join("checkouts").join("thor");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join(".thor-project"), "thor\n").unwrap();
    let session = "5e1f0c3a-0000-4000-8000-00000000d0c8";
    let now = serve::time::now_unix();
    let main = serve::attest::fixture::work_in(&root, session, &checkout, now - 50 * 60, 45);
    let helpers = main.parent().unwrap().join(session).join("subagents");
    std::fs::create_dir_all(&helpers).unwrap();
    let old = helpers.join("agent-old.jsonl");
    let lines: Vec<String> = (0..=60)
        .map(|minute| {
            let at = serve::time::iso8601_from_unix(now - 3 * 3600 + minute * 60);
            serde_json::json!({"type": "assistant", "timestamp": at, "cwd": checkout.to_string_lossy(), "isSidechain": true}).to_string()
        })
        .collect();
    std::fs::write(&old, lines.join("\n") + "\n").unwrap();
    let finished = std::time::UNIX_EPOCH + std::time::Duration::from_secs((now - 30 * 86_400) as u64);
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(finished).unwrap();
    let work = serve::usefulness::SessionWorkState { anchor_unix: Some(now - 3600), accrued_secs: 40 * 60, last_event_unix: Some(now), ..Default::default() };
    let state = serve::usefulness::ProjectEvalState {
        sessions: std::collections::BTreeMap::from([(session.to_string(), work.clone())]),
        work,
        ..Default::default()
    };
    seed_eval_debt_state(&db, "thor", state);
    assert_eq!(work_clock_line_in(&db, Some("thor"), Some(&root)), None, "40 min against the 45 of the main file: silent");
}

/// A long session's transcript is far bigger than the tail the Stop reads. The cross-check
/// must read from the evaluation to the end, or it counts too few minutes and warns that a
/// right sidecar is wrong (seen: sidecar 484 min against about 200).
#[test]
fn work_clock_line_does_not_warn_when_the_transcript_is_longer_than_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    drop(EventStore::new(&db).unwrap());
    let root = dir.path().join("projects");
    let checkout = dir.path().join("checkouts").join("thor");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join(".thor-project"), "thor\n").unwrap();
    let session = "5e1f0c3a-0000-4000-8000-00000000d0c9";
    let now = serve::time::now_unix();
    let main = serve::attest::fixture::work_in(&root, session, &checkout, now - 200 * 60, 150);
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&main).unwrap();
        let pad = format!(
            "{{\"type\":\"progress\",\"timestamp\":\"{}\",\"pad\":\"{}\"}}\n",
            serve::time::iso8601_from_unix(now - 50 * 60),
            "x".repeat(1000)
        );
        for _ in 0..(serve::attest::TRANSCRIPT_TAIL_BYTES / 1000 + 10) {
            f.write_all(pad.as_bytes()).unwrap();
        }
    }
    serve::attest::fixture::work_in(&root, session, &checkout, now - 49 * 60, 40);
    assert!(std::fs::metadata(&main).unwrap().len() > serve::attest::TRANSCRIPT_TAIL_BYTES);
    // The transcript holds 150 + 1 + 40 minutes of work; only the last 41 sit in the tail.
    let work = serve::usefulness::SessionWorkState { anchor_unix: Some(now - 3 * 3600), accrued_secs: 190 * 60, last_event_unix: Some(now), ..Default::default() };
    let state = serve::usefulness::ProjectEvalState {
        sessions: std::collections::BTreeMap::from([(session.to_string(), work.clone())]),
        work,
        ..Default::default()
    };
    seed_eval_debt_state(&db, "thor", state);
    assert_eq!(work_clock_line_in(&db, Some("thor"), Some(&root)), None, "190 min against 191: silent");
}

/// Case named in the build brief (doctor tail): the most recently active
/// session's own accrued work is named, and how much more is needed
/// before the FIRST threshold (no report yet today).
#[test]
fn judgement_debt_line_names_the_most_recently_active_sessions_accrued_work() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let now = serve::time::now_unix();
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState {
            sessions: std::collections::BTreeMap::from([(
                "s1".to_string(),
                serve::usefulness::SessionWorkState { anchor_unix: Some(now - 40 * 60), accrued_secs: 40 * 60, last_event_unix: Some(now), ..Default::default() },
            )]),
            ..Default::default()
        },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(
        line.contains("its most recently active session ('s1') has accrued 40 minute(s) of work here since its last reset"),
        "{line}"
    );
    assert!(line.contains("due after 20 more minute(s) of accrued work"), "{line}");
}

/// Case named in the build brief (doctor tail): the untested-edit count
/// and whether a summary happened are named for the most recently active
/// session, and the line says plainly that a repeat only fires with a
/// risk.
#[test]
fn judgement_debt_line_names_the_untested_edit_count_and_whether_a_summary_happened() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let now = serve::time::now_unix();
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState {
            sessions: std::collections::BTreeMap::from([(
                "s1".to_string(),
                serve::usefulness::SessionWorkState {
                    anchor_unix: Some(now - 40 * 60),
                    accrued_secs: 40 * 60,
                    last_event_unix: Some(now),
                    edits_since_test: 2,
                    compacted_since_anchor: true,
                    stops: 0,
                },
            )]),
            ..Default::default()
        },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(line.contains("2 untested edit(s) since the last test or build run"), "{line}");
    assert!(line.contains("a context summary has happened"), "{line}");
    assert!(!line.contains("repeat"), "there is no repeat any more: {line}");
}

/// The contrast: zero edits and no summary reads as "no context summary
/// yet" rather than silently omitting the clause.
#[test]
fn judgement_debt_line_says_no_context_summary_yet_when_none_has_happened() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let now = serve::time::now_unix();
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState {
            sessions: std::collections::BTreeMap::from([(
                "s1".to_string(),
                serve::usefulness::SessionWorkState { anchor_unix: Some(now - 40 * 60), accrued_secs: 40 * 60, last_event_unix: Some(now), ..Default::default() },
            )]),
            ..Default::default()
        },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(line.contains("0 untested edit(s) since the last test or build run"), "{line}");
    assert!(line.contains("no context summary yet"), "{line}");
}

#[test]
fn judgement_debt_line_says_a_session_already_over_the_threshold_is_already_due() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let now = serve::time::now_unix();
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState {
            sessions: std::collections::BTreeMap::from([(
                "s1".to_string(),
                serve::usefulness::SessionWorkState { anchor_unix: Some(now - 90 * 60), accrued_secs: 90 * 60, last_event_unix: Some(now), ..Default::default() },
            )]),
            ..Default::default()
        },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(line.contains("already due"), "{line}");
}

/// A report that still covers says so, for how many days, and that
/// nothing more is asked before then (part G: one evaluation per week;
/// there is no repeat threshold any more).
#[test]
fn judgement_debt_line_says_a_covering_report_holds_for_the_week() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let today = recently_covered();
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
        declare_report_at(&mut store, &report_item("eval-thor-2026-09-17", "thor"), today);
    }
    let now = serve::time::now_unix();
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState {
            sessions: std::collections::BTreeMap::from([(
                "s1".to_string(),
                serve::usefulness::SessionWorkState { anchor_unix: Some(today), accrued_secs: 100 * 60, last_event_unix: Some(now), ..Default::default() },
            )]),
            ..Default::default()
        },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(
        line.contains("the last evaluation still covers this project for 7 day(s) - nothing more is asked before then"),
        "{line}"
    );
    assert!(!line.contains("repeat"), "there is no repeat any more: {line}");
    assert!(line.contains("already due once the week is up"), "the per-session work is measured against the one-hour floor: {line}");
}

/// A report on file that no Stop has checked yet is NAMED, honestly - it
/// counts for nothing until a main session's Stop validates its filing.
#[test]
fn judgement_debt_line_names_a_report_no_stop_has_checked_yet() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
        let transcripts = tempfile::tempdir().unwrap();
        let mut item = report_item("eval-thor-2026-09-16", "thor");
        // The fixture gives no verdicts: skip what the list would hold it to.
        let listed = model::store::frozen_now(&store, DOCTOR_EVALUATOR, "thor", "skill", 0).unwrap().judgement;
        item.tags.extend(listed.iter().map(|id| format!("not-judgeable:{id}:the fixture gives no verdicts")));
        serve::attest::fixture::attested_filing(&mut store, transcripts.path(), DOCTOR_EVALUATOR, &item, "toolu_unchecked").unwrap();
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(line.contains("no evaluation report of this project counts"), "{line}");
    assert!(
        line.contains("evaluation report 'eval-thor-2026-09-16' is not checked yet - the next Stop of a main session checks its filing"),
        "{line}"
    );
}

/// Every report on file that does NOT count is named with the
/// validator's reason - here one written past the tool server's gate,
/// the way an older binary leaves one.
#[test]
fn judgement_debt_line_names_every_report_that_does_not_count_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
        let item = report_item("eval-thor-2026-09-10", "thor");
        let body = store::canonical_body(&item).unwrap();
        store.append_event("mcp", "mcp", "mcp", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body).unwrap();
        serve::eval_filing::validate_new_reports(&mut store, Some(dir.path()), DOCTOR_EVALUATOR);
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(
        line.contains(
            "evaluation report 'eval-thor-2026-09-10' does not count as this project's evaluation: not filed through an \
                 attested THOR tool call"
        ),
        "{line}"
    );
}

/// THE NAMED LIST NEVER CONTAINS A PINNED ITEM, with or without
/// `--full` - the doctor-facing half of the exclusion
/// `usefulness::owed_items` now applies before either the count or the
/// named list ever sees a pinned item, closing the defect measured
/// The named list once carried more than thirty Always-bound
/// items, two of them pinned by the owner on purpose.
#[test]
fn judgement_debt_line_and_its_named_list_exclude_a_pinned_item() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        // `rule()`'s own default binding is `Always` - exactly the
        // pinned shape this test needs, left untouched on purpose.
        let mut pinned = rule("pinned-excluded");
        pinned.text = "fixture rule that is pinned and heavily served".to_string();
        store::declare(&mut store, "s", "l", "a", &pinned).unwrap();
        let mut trigger = rule("trigger-included");
        trigger.text = "fixture rule that is trigger-bound and heavily served".to_string();
        trigger.project = Some("thor".to_string());
        trigger.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: "fixture-excl-command".to_string() }];
        store::declare(&mut store, "s", "l", "a", &trigger).unwrap();
        for id in ["pinned-excluded", "trigger-included"] {
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
            }
        }
    }
    for full in [false, true] {
        let line = judgement_debt_line(&db, Some("thor"), full).expect("the trigger-bound item is still owed");
        assert!(line.contains("1 item"), "full={full}: {line}");
        assert!(line.contains("pinned items excluded"), "full={full}: {line}");
        assert!(line.contains("trigger-included"), "full={full}: {line}");
        assert!(!line.contains("pinned-excluded"), "full={full}: a pinned item must never be named: {line}");
    }
}

/// THE FOUR SURFACES AGREEING, end to end: `unjudged_line` and
/// `judgement_debt_line`, run against the SAME store, must name and
/// count the identical outstanding item - never the pinned one sitting
/// right next to it - closing the disagreement `judgement_debt_line`'s
/// own doc comment records for the window where
/// the two lines quietly meant different things by "owed".
#[test]
fn the_unjudged_line_and_judgement_debt_line_agree_on_the_same_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut pinned = rule("pinned-heavy");
        pinned.text = "fixture rule that is pinned and heavily served".to_string();
        store::declare(&mut store, "s", "l", "a", &pinned).unwrap();
        let mut trigger = rule("trigger-heavy");
        trigger.text = "fixture rule that is trigger-bound and heavily served".to_string();
        trigger.project = Some("thor".to_string());
        trigger.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: "fixture-agree-command".to_string() }];
        store::declare(&mut store, "s", "l", "a", &trigger).unwrap();
        for id in ["pinned-heavy", "trigger-heavy"] {
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
            }
        }
    }
    let unjudged = unjudged_line(&db);
    assert!(unjudged.contains("1 trigger-bound item"), "{unjudged}");
    assert!(unjudged.contains("pinned items excluded"), "{unjudged}");

    let debt = judgement_debt_line(&db, Some("thor"), false).expect("the trigger-bound item is still owed");
    assert!(debt.contains("1 item"), "{debt}");
    assert!(debt.contains("trigger-heavy"), "{debt}");
    assert!(!debt.contains("pinned-heavy"), "both lines must agree: neither ever names the pinned item: {debt}");
}

/// Why: a program that is not an
/// assistant can drive this same boundary and rack up firings past the
/// judgement-debt threshold on its own - `judgement_debt_counts` (and so
/// this line's own "N item(s) owed" count) must never name that item as
/// debt, since no assistant session was ever there to judge it. But the
/// traffic must not silently vanish either: the line must still say who
/// fired and how many times.
#[test]
fn judgement_debt_line_excludes_another_actors_item_but_names_the_actor_and_its_count() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        // A real, assistant-owed item, so the line already has
        // something to speak about regardless of the question under
        // test here (see `judgement_debt_line_speaks_for_another_
        // actors_traffic_even_with_no_real_debt` below for the zero-debt
        // case on its own).
        let mut owed = rule("owed-by-assistant");
        owed.text = "fixture rule that is owed by a real assistant firing".to_string();
        owed.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "fixture-assistant-command".to_string() }];
        store::declare(&mut store, "s", "l", "a", &owed).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(
                &mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR,
                "2026-09-19T00:00:00Z", &["owed-by-assistant".to_string()],
            );
        }
        // An item pushed over the threshold by another actor ALONE.
        let mut probed = rule("probed-only");
        probed.text = "fixture rule that is only ever served by another actor".to_string();
        probed.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "fixture-probe-command".to_string() }];
        store::declare(&mut store, "s", "l", "a", &probed).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", "probe", "2026-09-19T00:00:00Z", &["probed-only".to_string()]);
        }
    }
    let line = judgement_debt_line(&db, None, false).expect("something is owed, the line must speak");
    assert!(line.contains("owed-by-assistant"), "the real debt must still be named: {line}");
    assert!(
        !line.contains("probed-only"),
        "an item pushed over the threshold by another actor alone must never be named as debt: {line}"
    );
    assert!(
        line.contains(&format!("'probe' ({}x)", serve::usefulness::JUDGEMENT_DEBT_AFTER)),
        "must name the other actor and its firing count: {line}"
    );
    assert!(
        line.contains("not counted as") && line.contains("debt"),
        "must say plainly that this is not counted as debt: {line}"
    );
}

/// The zero-debt half of the same defect: a store where NOTHING is
/// really owed by an assistant must still speak when another actor has
/// been busy here - staying silent would be exactly the vanishing act
/// this whole mechanism exists to prevent (see `serve::usefulness::
/// ASSISTANT_DELIVERY_ACTOR`'s own doc comment, "must be VISIBLE").
#[test]
fn judgement_debt_line_speaks_for_another_actors_traffic_even_with_no_real_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut probed = rule("probed-only");
        probed.text = "fixture rule that is only ever served by another actor".to_string();
        probed.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "fixture-probe-command".to_string() }];
        store::declare(&mut store, "s", "l", "a", &probed).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", "probe", "2026-09-19T00:00:00Z", &["probed-only".to_string()]);
        }
    }
    let line = judgement_debt_line(&db, None, false)
        .expect("another actor's own traffic must still speak, even with zero real debt");
    assert!(!line.contains("probed-only"), "still never named as debt: {line}");
    assert!(line.contains(&format!("'probe' ({}x)", serve::usefulness::JUDGEMENT_DEBT_AFTER)), "{line}");
}
