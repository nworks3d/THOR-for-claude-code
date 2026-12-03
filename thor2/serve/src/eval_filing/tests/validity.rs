#![cfg(test)]

use super::*;

/// FIELD DEFECT 3: a report filed through the THOR tool itself,
/// before the build that checks filings was installed, was described as
/// "written by another program (the command line, a repair tool or an older
/// build)". The rule stands - it does not count - but the words say what
/// happened: filed before THOR 2.5 checked filings. A report written past the
/// tools AFTER checked filings began keeps the other wording.
#[test]
fn a_report_filed_before_checks_began_says_so_plainly() {
    let mut fx = Fx::new();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let early = report("eval-fxp-2026-09-30", "fxp", "TLDR: filed through the tool, before filings were checked.");
    fx.raw(S1, EventKind::FactCreated, &early, None);
    // Checked filings begin: the first write THOR's attester verifies.
    let checked = rule("checked-rule", "Run the demo linter before `demo-release`.", vec![Binding::Target { kind: TargetKind::Command, value: "demo-release".to_string() }], None, "fxp");
    fx.raw(S2, EventKind::FactCreated, &checked, None);
    crate::attest::fixture::attest_every_write(&mut fx.store, S2);
    let why = invalid_why(validate(&fx.store, &early.id, Some(&fx.root())));
    assert!(why.contains("filed before THOR 2.5 checked filings; does not count after the upgrade"), "{why}");
    assert!(!why.contains("written by another program"), "{why}");

    let late = report("eval-fxp-2026-10-01", "fxp", "TLDR: written past the tools after checks began.");
    fx.raw(S1, EventKind::FactCreated, &late, None);
    let why = invalid_why(validate(&fx.store, &late.id, Some(&fx.root())));
    assert!(why.contains("written by another program") && !why.contains("filed before THOR 2.5"), "{why}");

    // A record written by the build before this one keeps its words on the
    // log; every reader shows today's.
    let mut old_record = EvaluationValidation {
        valid: false,
        why: format!("{NOT_ATTESTED} (it carries no stamp of THOR's tool server - it was written by another program (the command line, a repair tool or an older build))"),
        drift: false,
        report: early.id.clone(),
        report_seq: 1,
        project: Some("fxp".to_string()),
        session: S1.to_string(),
        agent: None,
        started_seq: None,
        filed_seq: None,
        filed_at: None,
        machine_sha256: None,
        verdicts: VerdictShares::default(),
        carry: Vec::new(),
    };
    assert!(why_in_words(&fx.store, &old_record).contains("filed before THOR 2.5 checked filings"));
    old_record.report_seq = i64::MAX;
    assert!(why_in_words(&fx.store, &old_record).contains("written by another program"), "after checks began: unchanged");
}

/// R16.1 / R16.3 at the unit level: a report that reached the log without a
/// THOR tool call of its session - an older binary, the model CLI, a repair
/// tool - never counts, and the record says why.
#[test]
fn report_without_attestation_is_invalid() {
    let mut fx = Fx::new();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let old = report("eval-fxp-2026-09-28", "fxp", "TLDR: filed by an older binary.");
    fx.raw(S1, EventKind::FactCreated, &old, None);
    let why = invalid_why(validate(&fx.store, &old.id, Some(&fx.root())));
    assert!(why.starts_with(NOT_ATTESTED) && why.contains("no stamp of THOR's tool server"), "{why}");

    let written = fx.stop();
    assert_eq!(written.len(), 1, "recorded once");
    assert!(!written[0].valid && !written[0].drift && written[0].why == why, "{:?}", written[0]);
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "a report on file that does not count silences nothing");
    assert_eq!(newest_invalid_report(&fx.store, Some("fxp")), Some((old.id.clone(), why)));
}

/// Field test 14, C2 and C3: two dead reports sit after the last one that
/// counts. The ask names the counting one and every dead one with its reason,
/// and a new evaluation's window starts at the counting report, not at the
/// newest dead one - else the refusals and skew events inside a dead report's
/// window never reach a report that counts.
#[test]
fn dead_reports_neither_hide_the_counting_one_nor_restart_the_window() {
    let mut fx = Fx::new();
    let root = fx.root();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let good = report("eval-fxp-2026-09-28", "fxp", "TLDR: this one counts.");
    let good_event = attested_filing(&mut fx.store, &root, S1, &good, "toolu_f1").unwrap();
    assert_eq!(fx.stop().len(), 1);
    let dead_a = report("eval-fxp-2026-09-29", "fxp", "TLDR: written past the tools.");
    let dead_b = report("eval-fxp-2026-09-30", "fxp", "TLDR: written past the tools too.");
    fx.raw(S1, EventKind::FactCreated, &dead_a, None);
    fx.raw(S1, EventKind::FactCreated, &dead_b, None);
    assert_eq!(fx.stop().len(), 2);

    let (counting, dead) = reports_not_counted(&fx.store, "fxp");
    assert_eq!(counting.as_deref(), Some(good.id.as_str()));
    let ids: Vec<&str> = dead.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, [dead_b.id.as_str(), dead_a.id.as_str()], "newest first, every dead one");
    assert!(dead.iter().all(|(_, why)| !why.is_empty()), "{dead:?}");

    assert!(model::store::newest_evaluation_report_seq(&fx.store, Some("fxp")).unwrap() > good_event.seq, "fixture sanity: a dead report is newer");
    let frozen = model::store::frozen_now(&fx.store, S2, "fxp", "command", 0).unwrap();
    assert_eq!(frozen.prev_report_seq, good_event.seq, "the window starts at the report that counts");
    assert_eq!(model::store::newest_counting_evaluation_seq(&fx.store, Some("fxp")), good_event.seq);
    assert_eq!(model::store::newest_counting_evaluation_seq(&fx.store, Some("other")), 0);
}

/// The first evaluation of a project listed a hook launch failure
/// that another project's counting evaluation had already
/// listed. THOR's health belongs to the machine: what an evaluation of ANY
/// project that counted already covered is not listed again, and a failure
/// after it still is.
#[test]
fn a_new_project_does_not_inherit_the_hook_failures_another_projects_evaluation_listed() {
    let mut fx = Fx::new();
    let root = fx.root();
    // A fixture event written raw: a test holds no THOR actor token.
    let record_fault = |store: &mut thor_core::event_store::EventStore, id: &str| {
        let fault = model::store::HookFault {
            tool_use_id: id.to_string(),
            hook_event: "SessionStart".to_string(),
            exit_code: 126,
            at: "2026-10-06T22:29:00Z".to_string(),
            host_wide: false,
            quick_silent: false,
        };
        let body = serde_json::json!({ "hook_fault": fault }).to_string();
        let entity = model::store::hook_fault_entity(S1);
        store
            .append_event(S1, S1, model::store::ATTESTER_ACTOR, EventKind::GateStoodAside, &entity, None, &body)
            .unwrap();
    };
    record_fault(&mut fx.store, "toolu_old");
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let good = report("eval-fxp-2026-10-12", "fxp", "TLDR: this one counts.");
    attested_filing(&mut fx.store, &root, S1, &good, "toolu_f1").unwrap();
    assert_eq!(fx.stop().len(), 1);

    // The first evaluation of ANOTHER project (no report of its own: 0).
    let tip = fx.store.get_next_seq().unwrap() - 1;
    let signals = model::store::signals_so_far(&fx.store, 0, tip, &std::collections::HashSet::new());
    assert_eq!(signals.hook_failures, 0, "already listed by fxp's evaluation: {}", signals.health);

    // A failure after that evaluation is new, and is listed.
    record_fault(&mut fx.store, "toolu_new");
    let tip = fx.store.get_next_seq().unwrap() - 1;
    let signals = model::store::signals_so_far(&fx.store, 0, tip, &std::collections::HashSet::new());
    assert_eq!(signals.hook_failures, 1, "{}", signals.health);
}

// ------------------------------------------------------------- (4) the machine block

/// B1 at the reader: a machine block that is not the one THOR derives from
/// the log for its N and F - written past the gate - never counts.
#[test]
fn machine_block_differing_from_the_log_is_invalid() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let forged = block.replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: 0 item(s), all judged with care", 1);
    assert_ne!(forged, block, "fixture sanity: the block was changed");
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{forged}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(why.contains("machine section is not the one THOR derives from the log"), "{why}");

    // The same filing with the block THOR derives passes this check.
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    fx.filed_past(&sent, &format!("{block}{}", sent.text));
    assert!(matches!(validate(&fx.store, &sent.id, Some(&fx.root())), Validation::Valid(_)));
}

/// A report filed by a tool server older than the hook's checker
/// did not count, and the reason blamed the agent ("edited, or written past
/// the filing gate"). A block whose header names another renderer revision -
/// or none, as before the header carried one - is version skew: the reason
/// says so, tells what to do, and the validator's record is what the next
/// machine section counts.
#[test]
fn a_block_from_another_renderer_revision_is_named_version_skew_not_an_edit() {
    for header in [
        "; renderer 1".to_string(),                           // an older revision
        String::new(),                                        // written before the header carried one
        format!("; renderer {}", model::gate::MACHINE_RENDERER_REV + 1), // a newer tool server than the checker
    ] {
        let mut fx = Fx::new();
        let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
        main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
        let (block, _) = machine_block_now(&fx, &start);
        let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
        let skewed = block.replacen(&current, &header, 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
        assert_ne!(skewed, block, "fixture sanity");
        let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
        fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
        let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
        assert!(why.starts_with(model::store::SKEW_WHY), "{header:?}: {why}");
        assert!(why.contains("restart Claude") && why.contains("nothing was edited"), "{why}");
        assert!(!why.contains("edited, or written past"), "{why}");
    }
}

/// The same revision with other bytes IS an edit (or a write past the gate),
/// and the reason points at the first line that differs.
#[test]
fn a_block_of_the_same_revision_with_other_bytes_names_the_first_differing_line() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let forged = block.replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: 0 item(s), all judged with care", 1);
    let line = block.lines().zip(forged.lines()).position(|(a, b)| a != b).expect("a differing line") + 1;
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{forged}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(why.contains("edited, or written past the filing gate"), "{why}");
    assert!(why.contains(&format!("first differs at line {line} ")), "{why}");
    assert!(!why.starts_with(model::store::SKEW_WHY), "{why}");
}

/// A filing whose session was never shown the start note - no Stop ask,
/// typed command or skill call of it carries the lists - does not count.
#[test]
fn start_note_missing_from_the_transcript_is_invalid() {
    let mut fx = Fx::new();
    let root = fx.root();
    filing_without_the_start_note(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let why = invalid_why(validate(&fx.store, "eval-fxp-a", Some(&root)));
    assert!(why.contains("the start note of 'evaluation-start-fxp-") && why.contains("is not in session"), "{why}");

    // Shown as the Stop ask's block reason, it counts.
    let start = model::store::evaluation_starts_of_session(&fx.store, S1).pop().unwrap();
    let mut fx2 = Fx::new();
    let root2 = fx2.root();
    let start2 = crate::attest::fixture::quiet_start(&mut fx2.store, S1, "fxp");
    main_transcript(&root2, S1).stop_block(&format!("[THOR] asked.\n\n{}", crate::eval_session::start_note(&start2))).write();
    filing_without_the_start_note(&mut fx2.store, &root2, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    assert!(matches!(validate(&fx2.store, "eval-fxp-a", Some(&root2)), Validation::Valid(_)), "{start:?}");
}

// ------------------------------------------------------------- recorded once

/// G16.1 at the unit level: a valid filing is recorded ONCE, read back by
/// every later reader, and keeps counting after a typo fix below its machine
/// block - but not after its block is changed.
#[test]
fn valid_report_is_recorded_once_and_read_back() {
    let mut fx = Fx::new();
    let root = fx.root();
    let filed = report("eval-fxp-2026-09-28", "fxp", "TLDR: evaluaton of fxp.");
    let event = attested_filing(&mut fx.store, &root, S1, &filed, "toolu_f1").unwrap();
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    let record = &written[0];
    assert!(record.valid && record.why.is_empty() && !record.drift, "{record:?}");
    assert_eq!((record.report.as_str(), record.report_seq, record.session.as_str()), ("eval-fxp-2026-09-28", event.seq, S1));
    assert_eq!(record.agent, None);
    let stored = model::store::show(&fx.store, &filed.id).unwrap();
    let block = model::gate::machine_block(&stored.text).unwrap();
    assert_eq!(record.machine_sha256.as_deref(), Some(model::store::machine_block_digest(block).as_str()));
    let (n, f) = model::gate::machine_section_range(&stored.text).unwrap();
    assert_eq!((record.started_seq, record.filed_seq), (Some(n), Some(f)));
    assert!(record.filed_at.as_deref().and_then(unix_of_timestamp).is_some(), "{record:?}");
    let validator_events: Vec<Event> = fx
        .store
        .get_events_by_entity(&filed.id)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == model::store::EVAL_VALIDATOR_ACTOR)
        .collect();
    assert_eq!(validator_events.len(), 1);
    assert_eq!(validator_events[0].session_id, S1);

    assert!(fx.stop().is_empty(), "a later Stop reads the record and writes nothing");
    assert_eq!(current_validation(&fx.store, &filed.id).as_ref(), Some(record));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")).as_ref(), Some(record));
    assert_eq!(newest_invalid_report(&fx.store, Some("fxp")), None);

    // A typo fix below the machine block: still this project's evaluation.
    let mut fixed = stored.clone();
    fixed.text = stored.text.replace("evaluaton", "evaluation");
    let head = fx.store.get_events_by_entity(&filed.id).unwrap().into_iter().rfind(|e| e.kind == EventKind::FactCreated).unwrap();
    let typo = fx.raw(S1, EventKind::FactRevised, &fixed, Some(&head.this_hash));
    assert!(fx.stop().is_empty(), "a revise that files nothing new is not a new filing");
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")).as_ref(), Some(record), "the block's digest is unchanged");

    // A changed block: it no longer counts.
    let mut edited = fixed.clone();
    edited.text = fixed.text.replacen("JUDGEMENT:", "JUDGEMENT (all read):", 1);
    fx.raw(S1, EventKind::FactRevised, &edited, Some(&typo.this_hash));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "the machine block no longer hashes to the record");
}

// ------------------------------------------------------------- D14

/// R16.7: the session's transcript deleted after an attested filing - the
/// report is recorded as invalid, never as drift.
#[test]
fn a_missing_transcript_is_invalid_never_drift() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(!written[0].valid && !written[0].drift, "{:?}", written[0]);
    assert!(written[0].why.contains("the session's transcript is gone"), "{}", written[0].why);
    assert!(!drift_recorded(&fx.store));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None);
}

/// R16.9: a transcript of more than 64 KB whose lines use a shape THOR does
/// not know - no report counts, the record says drift, and the Stop's own
/// question for the session says so too.
#[test]
fn an_unreadable_transcript_shape_is_drift_and_nothing_counts() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let unknown = r#"{"kind":"turn","parts":[{"call":{"ref":"x1","tool":"remember","args":{"id":"eval-fxp-a"}}}],"pad":"PAD"}"#
        .replace("PAD", &"z".repeat(900));
    let lines: Vec<String> = std::iter::repeat_n(unknown, 110).collect();
    std::fs::write(&file, lines.join("\n") + "\n").unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > DRIFT_MIN_BYTES);
    assert!(session_drifted(&fx.db, Some(&root), S1));
    assert!(matches!(validate(&fx.store, "eval-fxp-a", Some(&root)), Validation::Drift(_)));

    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(written[0].drift && !written[0].valid, "{:?}", written[0]);
    assert!(drift_recorded(&fx.store));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "nothing counts during drift");

    // A small transcript of the same shape is no drift: just no call.
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    std::fs::write(&file, "{\"kind\":\"turn\"}\n").unwrap();
    assert!(!session_drifted(&fx.db, Some(&root), S1));
    assert!(matches!(validate(&fx.store, "eval-fxp-a", Some(&root)), Validation::Invalid(_)));
}

/// C3b probe B0: a chat-only first turn (no tool call at all) whose transcript
/// is over 64 KB only because of the injected context is readable, not drift -
/// even when that context mentions the word tool_use in plain text.
#[test]
fn a_large_transcript_with_no_tool_call_is_no_drift() {
    let fx = Fx::new();
    let root = fx.root();
    std::fs::create_dir_all(root.join(crate::attest::fixture::PROJECT_FOLDER)).unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let context = r#"{"type":"attachment","attachment":{"type":"hook_additional_context","content":["PAD a tool_use block is what Claude Code writes for a call"]}}"#
        .replace("PAD", &"z".repeat(900));
    let chat = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hello."}]}}"#.to_string();
    let mut lines: Vec<String> = std::iter::repeat_n(context, 110).collect();
    lines.push(chat);
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > DRIFT_MIN_BYTES);
    assert!(!session_drifted(&fx.db, Some(&root), S1), "no tool call to read is not a shape THOR cannot read");
}

/// A transcript that does hold tool calls but only in a shape THOR does not
/// know (a tool_use block without its id) is drift; one known call among
/// them is not.
#[test]
fn tool_calls_that_cannot_be_read_are_drift_and_one_readable_call_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    std::fs::create_dir_all(root.join(crate::attest::fixture::PROJECT_FOLDER)).unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let broken = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","call":"c1","pad":"PAD"}]}}"#
        .replace("PAD", &"z".repeat(900));
    let mut lines: Vec<String> = std::iter::repeat_n(broken, 110).collect();
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(session_drifted(&fx.db, Some(&root), S1));
    let known = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"Read","input":{}}]}}"#;
    lines.push(known.to_string());
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(!session_drifted(&fx.db, Some(&root), S1));
}

// ------------------------------------------------------------- D10

/// R16.8: an item on the frozen judgement list changed in the window by a
/// program (no THOR tool call), and a report stored past the tool server's
/// gate - the reader alone finds it: invalid, naming the item, the seq and
/// the door.
#[test]
fn a_side_door_write_to_a_frozen_item_makes_the_report_invalid() {
    let mut fx = Fx::new();
    let listed = Item {
        id: "fx-listed".to_string(),
        kind: Kind::Rule,
        text: "Run the spelling pass over docs before a release.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "fx-spell".to_string() }],
        severity: None,
        project: Some("fxp".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("Skipping the spelling pass never cost anything.".to_string()),
        check: None,
    };
    model::store::declare(&mut fx.store, "t", "t", "t", &listed).unwrap();
    for i in 0..model::store::JUDGEMENT_DEBT_AFTER {
        crate::deliver::record_delivery_with_trigger(&mut fx.store, &crate::deliver::nth_session(S1, i), S1, "hook", "2026-09-28T00:00:00Z", std::slice::from_ref(&listed.id), Some("fx-spell"));
    }
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    assert_eq!(start.frozen.judgement, vec!["fx-listed".to_string()], "fixture sanity: the item is on the frozen list");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let archived = model::store::archive(&mut fx.store, "cli", "cli", "cli", "fx-listed", "the spelling pass is gone", None).unwrap();
    let (block, _) = machine_block_now(&fx, &start);
    let sent = report("eval-fxp-a", "fxp", "TLDR.");
    fx.filed_past(&sent, &format!("{block}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(
        why.contains(&format!("'fx-listed' was changed at log seq {} outside an attested THOR call of this evaluation", archived.seq))
            && why.contains("written by 'cli' with no stamp"),
        "{why}"
    );
}

// ------------------------------------------------------------- carry (B5)
