use super::*;

fn skew_validation(report: &str, report_seq: i64, valid: bool, why: &str) -> EvaluationValidation {
    EvaluationValidation {
        valid,
        why: why.to_string(),
        drift: false,
        report: report.to_string(),
        report_seq,
        project: Some("mp".to_string()),
        session: "mp-session".to_string(),
        agent: None,
        started_seq: None,
        filed_seq: None,
        filed_at: None,
        machine_sha256: None,
        verdicts: VerdictShares::default(),
        carry: Vec::new(),
    }
}

pub(super) fn hook_fault(id: &str) -> HookFault {
    HookFault { tool_use_id: id.to_string(), hook_event: "SessionStart".to_string(), exit_code: 126, at: "2026-10-06T22:29:00.231Z".to_string(), host_wide: false, quick_silent: false }
}

/// The machine section says how healthy THOR itself was in the window: the
/// hook launch failures the attester recorded and the filings the
/// validator refused as version skew. Both come from the log up to F, so
/// the agent cannot edit them, and what happened before the start is not
/// counted.
#[test]
fn the_machine_section_counts_hook_launch_failures_and_version_skew_of_the_window() {
    let mut store = EventStore::in_memory().unwrap();
    let attester = SystemActor::new(ATTESTER_ACTOR);
    let validator = SystemActor::new(EVAL_VALIDATOR_ACTOR);
    assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault("before")).unwrap().is_some());
    let start = record_start(&mut store, "mp-session", "mp");
    assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault("one")).unwrap().is_some());
    assert!(record_hook_fault(&mut store, "other-session", attester, &hook_fault("two")).unwrap().is_some());
    assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault("one")).unwrap().is_none(), "recorded once");
    let err = record_hook_fault(&mut store, "mp-session", validator, &hook_fault("three")).unwrap_err().to_string();
    assert!(err.contains("attester only"), "{err}");
    let skew = skew_validation("eval-mp-a", 1, false, &format!("{SKEW_WHY}: format 1, the checker reads 2"));
    assert!(record_evaluation_validation(&mut store, validator, &skew).unwrap().is_some());
    let edited = skew_validation("eval-mp-b", 2, false, "its machine section is not the one THOR derives from the log");
    assert!(record_evaluation_validation(&mut store, validator, &edited).unwrap().is_some());

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(
        section.contains(
            "\nTHOR health in the window: 2 hook launch failure(s) (SessionStart, exit 126, session mp-sessi, at 2026-10-06T22:29:00Z; \
             SessionStart, exit 126, session other-se, at 2026-10-06T22:29:00Z), 1 version-skew event(s) (report 'eval-mp-a', \
             session mp-sessi).\n"
        ),
        "the health line names each failure's hook event and session: {section}"
    );
    assert_eq!(render_machine_section(&store.truncated_copy(filed_seq).unwrap(), &start, filed_seq), section, "pure at F");

    let mut quiet = EventStore::in_memory().unwrap();
    let quiet_start = record_start(&mut quiet, "q-session", "mp");
    let quiet_filed = quiet.get_next_seq().unwrap() - 1;
    let quiet_section = render_machine_section(&quiet, &quiet_start, quiet_filed);
    assert!(quiet_section.contains("\nTHOR health in the window: 0 hook launch failure(s), 0 version-skew event(s).\n"), "{quiet_section}");
}

/// A hook failure the transcript showed to be host-wide (another program's
/// hook failed at the same moment: the machine was going to sleep) is not
/// a THOR failure. It is said apart, in the window and in the signals of
/// the start note, and it is not in either THOR count.
#[test]
fn a_host_wide_hook_failure_is_said_apart_and_not_counted_as_thors() {
    let mut store = EventStore::in_memory().unwrap();
    let attester = SystemActor::new(ATTESTER_ACTOR);
    let start = record_start(&mut store, "mp-session", "mp");
    let mut sleeping = hook_fault("sleep");
    sleeping.host_wide = true;
    sleeping.hook_event = "PreToolUse".to_string();
    sleeping.exit_code = 66;
    assert!(record_hook_fault(&mut store, "mp-session", attester, &sleeping).unwrap().is_some());

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(
        section.contains(&format!(
            "\nTHOR health in the window: 0 hook launch failure(s), 0 version-skew event(s); also 1 hook(s) {HOST_WIDE_WORDS} \
             (PreToolUse, exit 66, session mp-sessi, at 2026-10-06T22:29:00Z).\n"
        )),
        "{section}"
    );
    let signals = signals_so_far(&store, 0, filed_seq, &HashSet::new());
    assert_eq!((signals.hook_failures, signals.host_wide_failures, signals.skew_events), (0, 1, 0));

    // Mixed: the THOR failure is still counted, on its own.
    assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault("real")).unwrap().is_some());
    let signals = signals_so_far(&store, 0, store.get_next_seq().unwrap() - 1, &HashSet::new());
    assert_eq!((signals.hook_failures, signals.host_wide_failures), (1, 1));
    assert!(
        signals.health.contains("1 hook launch failure(s) (SessionStart, exit 126, session mp-sessi, at 2026-10-06T22:29:00Z), 0 version-skew"),
        "{}",
        signals.health
    );

    // A record written before the field existed reads as a THOR failure.
    let old: HookFault = serde_json::from_str(
        r#"{"tool_use_id":"x","hook_event":"Stop","exit_code":1,"at":"2026-10-06T22:29:00.231Z"}"#,
    )
    .unwrap();
    assert!(!old.host_wide);
    assert!(!serde_json::to_string(&old).unwrap().contains("host_wide"), "a THOR failure is written as it always was");
}

/// FIELD TEST 13, D8: a failure recorded before THOR classified them
/// carries no host-wide mark; a reader that re-read the transcript hands
/// the tool call ids it found, and the start note says them apart.
#[test]
fn a_failure_the_transcript_shows_to_be_host_wide_is_said_apart_at_read_time() {
    let mut store = EventStore::in_memory().unwrap();
    let attester = SystemActor::new(ATTESTER_ACTOR);
    for id in ["legacy-sleep", "legacy-real"] {
        assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault(id)).unwrap().is_some());
    }
    let tip = store.get_next_seq().unwrap() - 1;
    let ids: HashSet<String> = ["legacy-sleep".to_string()].into_iter().collect();
    let signals = signals_so_far(&store, 0, tip, &ids);
    assert_eq!((signals.hook_failures, signals.host_wide_failures), (1, 1));
    assert!(signals.health.contains(HOST_WIDE_WORDS), "{}", signals.health);
    let without = signals_so_far(&store, 0, tip, &HashSet::new());
    assert_eq!((without.hook_failures, without.host_wide_failures), (2, 0), "no transcript: as recorded");
}

/// FIELD TEST 13, D7: before the start, the evaluating session's own
/// verified refusals count (they are on the log and cannot be provoked for
/// the report); inside the evaluation they do not, and each line says whose
/// refusals it counts.
#[test]
fn the_start_notes_refusal_outcomes_include_the_evaluating_sessions_own_refusals() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = checked_sample();
    item.id = "own-rule".to_string();
    item.project = Some("mp".to_string());
    item.text = "The file files/own.md keeps the line `keep me` and nothing else.".to_string();
    item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: "files/own.md".to_string() }];
    item.check = Some(Check::Contains { path: "files/own.md".to_string(), literal: "keep me".to_string() });
    item.tags.clear();
    declare(&mut store, "mp-session", "l", "test", &item).unwrap();
    let body = r#"{"at":"2026-10-01T00:00:00Z","target":"files/x.md","tool_use_id":"toolu_1"}"#;
    let seq = store.append_event("mp-session", "mp-session", "hook", EventKind::GateRefused, "own-rule", None, body).unwrap().seq;
    record_refusal_verification(&mut store, "mp-session", SystemActor::new(ATTESTER_ACTOR), "own-rule", seq, true, "fixture").unwrap();
    let started_seq = store.get_next_seq().unwrap() - 1;

    let signals = signals_so_far(&store, 0, started_seq, &HashSet::new());
    assert!(signals.refusals.starts_with("REFUSAL OUTCOMES since the previous report: 1 verified refusal(s), 0 followed by"), "{}", signals.refusals);
    assert!(signals.refusals.ends_with("Refusals of every session count, yours included. Rules that refused: 'own-rule' (1x)."), "{}", signals.refusals);

    let start = record_start(&mut store, "mp-session", "mp");
    let own_inside = store.append_event("mp-session", "mp-session", "hook", EventKind::GateRefused, "own-rule", None, body).unwrap().seq;
    record_refusal_verification(&mut store, "mp-session", SystemActor::new(ATTESTER_ACTOR), "own-rule", own_inside, true, "fixture").unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    let line = section.lines().find(|l| l.starts_with("REFUSAL OUTCOMES in the window:")).expect("the line");
    assert!(line.starts_with("REFUSAL OUTCOMES in the window: no verified refusal in the window to follow."), "{line}");
    assert!(line.ends_with("Other sessions' refusals only: the evaluating session's own calls inside its evaluation are not counted here."), "{line}");
}

/// FIELD TEST 13, D5 and D9: a point kept because its blocker still holds,
/// whose rules the pass did not reach, does not read "holds 0 rule(s)"; and
/// a long owner queue is a count plus the last three sessions.
#[test]
fn a_kept_point_and_a_long_owner_queue_read_true_and_short_in_the_machine_section() {
    let mut store = EventStore::in_memory().unwrap();
    let machine = SystemActor::new(EVAL_MACHINE_ACTOR);
    let blocker = Blocker::NoWorkingCopy { project: "q".to_string() };
    let point_id = machine_point_id("q", &blocker);
    write_machine_point(&mut store, machine, "s1", "q", &blocker, "fixture point: no working copy of q").unwrap();
    let validator = SystemActor::new(EVAL_VALIDATOR_ACTOR);
    for n in 1..=5 {
        let validation = EvaluationValidation {
            valid: true,
            why: String::new(),
            drift: false,
            report: format!("eval-q-{n}"),
            report_seq: n,
            project: Some("q".to_string()),
            session: format!("carrier{n}-aaaa"),
            agent: None,
            started_seq: None,
            filed_seq: None,
            filed_at: Some(format!("2026-09-0{n}T10:00:00Z")),
            machine_sha256: None,
            verdicts: VerdictShares::default(),
            carry: vec![CarryEntry { subject: "q".to_string(), carried: 0, session: format!("carrier{n}-aaaa"), agent: None }],
        };
        assert!(record_evaluation_validation(&mut store, validator, &validation).unwrap().is_some());
    }
    let pass = MachinePass {
        points: vec![MachinePoint { id: point_id.clone(), blocker: MachineBlocker::of(&blocker), rules: Vec::new(), carried_by: Vec::new() }],
        ..MachinePass::default()
    };
    let first = record_start_only(&mut store, "s1", "q");
    let started = record_evaluation_batch(&mut store, machine, &first, "fixture, decided", vec![], 0, vec![], pass).unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &started, filed_seq);
    let line = section.lines().find(|l| l.contains(&format!("'{point_id}' about 'q'"))).expect("the point line");
    assert!(!line.contains("holds 0 rule(s)"), "{line}");
    assert!(line.contains("holds no rule this start's pass tried"), "{line}");
    assert!(!line.contains("carrier1") && !line.contains("carrier2"), "only the last three are named: {line}");
    assert!(line.contains("the last 3: session carrier3 on 2026-09-03, carrier4 on 2026-09-04, carrier5 on 2026-09-05"), "{line}");
}

/// G15.2: two quiet evaluations - nothing on any list, the same one-line
/// TLDR - both store. Their texts differ only in the log positions of
/// the machine section, which the near-duplicate check must not read as
/// "the same fact told twice". Any OTHER report with that text is still
/// a duplicate of neither.
#[test]
fn two_quiet_evaluations_are_not_near_duplicates() {
    let mut store = EventStore::in_memory().unwrap();
    let tldr = "TLDR: evaluation of q. Nothing to add.";
    // A report filed - no machine section - with the very
    // same one-line TLDR, the way yesterday's quiet evaluation left it.
    let mut older = eval_report("eval-q-2026-09-27", "q");
    older.text = tldr.to_string();
    legacy(&mut store, &older);
    let mut first = eval_report("eval-q-2026-09-28", "q");
    first.text = tldr.to_string();
    let mut second = eval_report("eval-q-2026-09-29", "q");
    second.text = tldr.to_string();
    file_now(&mut store, &first).expect("the first quiet evaluation stores");
    file_now(&mut store, &second).expect("and so does the second, a day later");
    let (a, b) = (show(&store, &first.id).unwrap().text, show(&store, &second.id).unwrap().text);
    assert!(a.starts_with("=== MACHINE SECTION") && b.starts_with("=== MACHINE SECTION"));
    assert!(a.ends_with(&format!("\n\n{}\n{tldr}", gate::AGENT_SECTION_BEGIN)), "{a}");
    let words = |text: &str| normalize_for_comparison(text);
    assert!(
        jaccard_similarity(&word_set(&words(&a)), &word_set(&words(&b))) >= NEAR_DUPLICATE_JACCARD_THRESHOLD,
        "fixture sanity: the two stored texts ARE near-identical"
    );
    // The exemption is for two evaluation reports only: an ordinary
    // report with the old one's text is still a near-duplicate of it.
    let mut notes = older.clone();
    notes.id = "notes-q-tldr".to_string();
    notes.tags = vec!["notes".to_string()];
    let err = declare(&mut store, "s", "l", "a", &notes).unwrap_err().to_string();
    assert!(err.contains("near-duplicate") && err.contains("eval-q-2026-09-27"), "{err}");
    let mut copy = first.clone();
    copy.id = "notes-q".to_string();
    copy.tags = vec!["notes".to_string()];
    copy.text = a.replace("=== MACHINE SECTION", "machine section").replace("=== TLDR AND REMARKS", "tldr and remarks");
    let err = declare(&mut store, "s", "l", "a", &copy).unwrap_err().to_string();
    assert!(err.contains("near-duplicate"), "an ordinary report copying one is still refused: {err}");
}

/// R15.5 at the store: the stored text of a filed report is the machine
/// section, a blank line, the agent header, a newline, the writer's own
/// text - and a text that carries either header is refused at the filing.
#[test]
fn a_filed_report_is_stored_below_the_machine_section_and_a_typed_header_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "s", "h");
    for forged in [
        "=== MACHINE SECTION: derived from the log, seq 1 to 2; it cannot be edited ===\nall settled",
        "Summary.\n=== TLDR AND REMARKS: written by the evaluating session; they settle nothing ===\nmore",
        "a line naming === MACHINE SECTION in passing",
    ] {
        let mut report = eval_report("eval-h-1", "h");
        report.text = forged.to_string();
        let err = file_in(&mut store, &report, &start).unwrap_err().to_string();
        assert!(err.contains("carries a section header only THOR writes"), "{forged}: {err}");
        assert!(err.contains("send only your own TLDR and remarks"), "{err}");
    }
    assert!(show(&store, "eval-h-1").is_err(), "nothing stored");
    let mut report = eval_report("eval-h-1", "h");
    report.text = "TLDR: evaluation of h. Nothing to add.".to_string();
    let event = file_in(&mut store, &report, &start).unwrap();
    let stored = show(&store, "eval-h-1").unwrap().text;
    let filed_seq = event.seq - 1;
    assert_eq!(
        stored,
        format!(
            "{}\n\n{}\n{}",
            render_machine_section(&store, &start, filed_seq),
            gate::AGENT_SECTION_BEGIN,
            report.text
        ),
        "machine section + blank line + agent header + newline + the agent's text"
    );
    assert_eq!(gate::machine_section_range(&stored), Some((start.frozen.started_seq, filed_seq)));
    assert_eq!(gate::agent_section(&stored), report.text);
}

/// R-b's unit: settling a member of the frozen batch never pulls the next
/// owed rule in - the filing is held to the frozen ids only, while the
/// live batch (doctor's view) moves on.
#[test]
fn frozen_batch_never_grows_when_a_member_is_settled() {
    let mut store = EventStore::in_memory().unwrap();
    let ids: Vec<String> = (1..=10).map(|n| format!("fb-heavy-{n:02}")).collect();
    for id in &ids {
        legacy_thinly_answered(&mut store, id, Some("fb"));
        serve_n(&mut store, id, "hook", 1);
    }
    let start = record_start(&mut store, "fb-session", "fb");
    assert_eq!(start.frozen.batch(), &ids[..8]);
    assert_eq!(start.frozen.batch_later, 2);

    // Settled by the evaluating session's own attested call (a write
    // to a frozen rule from anywhere else would void the evaluation).
    let settled = settle_by_naming_the_trigger(&mut store, &ids[0]);
    attest(&mut store, "fb-session", &ids[0], settled.seq);
    assert!(!settlement(&store, &ids[0], None).is_owed());

    let owed: Vec<String> = evaluation_frozen_batch_owed(&store, &start).into_iter().map(|(id, _)| id).collect();
    assert_eq!(owed, ids[1..8].to_vec(), "seven left, and nobody new");
    let live: Vec<String> = evaluation_teeth_batch(&store, Some("fb")).unwrap().owed_now.into_iter().map(|(id, _)| id).collect();
    assert!(live.contains(&ids[8]), "the live batch pulls the ninth in: {live:?}");

    let err = file_in(&mut store, &eval_report("eval-fb-1", "fb"), &start).unwrap_err().to_string();
    assert!(err.contains("'fb-heavy-02'") && err.contains("'fb-heavy-08'"), "{err}");
    assert!(!err.contains("fb-heavy-09") && !err.contains("fb-heavy-10") && !err.contains("'fb-heavy-01'"), "{err}");
}

/// A reason tag settles NOTHING, before or after a check was
/// tried (K14): the trial decides whether a rule can have a tooth. The
/// same rule, put on the note track by a trial record, settles.
#[test]
fn a_no_literal_reason_settles_nothing_and_a_note_verdict_settles() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-t-old", "t")).unwrap();
    let mut rule = heavy_command_rule("never-tried", "t");
    rule.tags = vec![format!("{NO_CATCH_ON_COMMAND_REASON_PREFIX}the same text is in 'fixture-command-never-tried --help' which is legitimate")];
    let body = serde_json::to_string(&rule).unwrap();
    store.append_event("legacy", "never-tried", "migration", EventKind::FactCreated, "never-tried", None, &body).unwrap();
    serve_n(&mut store, "never-tried", "hook", 1);

    let err = file_now(&mut store, &eval_report("eval-t-new", "t")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'never-tried'"), "a reason is no answer: {}", refusal.problem);

    // A check tried once and given up again: the reason still settles
    // nothing (the old "after a real try" arm is gone).
    try_a_check_then_give_it_up(&mut store, &rule);
    let err = file_now(&mut store, &eval_report("eval-t-new", "t")).unwrap_err();
    assert!(err.to_string().contains("'never-tried'"), "{err}");

    settle_by_naming_the_trigger(&mut store, "never-tried");
    assert_eq!(current_verdict(&store, "never-tried"), CurrentVerdict::Note);
    file_now(&mut store, &eval_report("eval-t-new", "t")).expect("a note verdict settles the rule");
}

/// THE SCOPE THIS CONDITION ACTUALLY HAS, stated where it is enforced. An
/// `ItemServed` event records when an item fired and on what trigger,
/// never in which project, so "fired in this project" is not something
/// the log can answer. What the gate counts is every heavy rule that
/// APPLIES to the project (its own, and global ones - the same
/// `applies_to` rule judgement debt uses) and has fired since the
/// previous report. A global rule is therefore named here too, and the
/// refusal must say that scope instead of claiming the rule fired here.
#[test]
fn a_fired_global_heavy_rule_blocks_filing_and_the_refusal_names_the_scope_it_really_counts() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-g-old", "g")).unwrap();
    legacy_thinly_answered(&mut store, "global-heavy", None);
    serve_n(&mut store, "global-heavy", "hook", 1);

    let err = file_now(&mut store, &eval_report("eval-g-new", "g")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("global-heavy"), "a global rule applies here too: {}", refusal.problem);
    assert!(
        refusal.problem.contains("apply to this project (its own or global)"),
        "the refusal must name the scope it really counts: {}",
        refusal.problem
    );
    assert!(
        !refusal.problem.contains("fired in this project"),
        "the log cannot tell where a rule fired, so the refusal must not claim it: {}",
        refusal.problem
    );
}

/// REPLACES `evaluation_report_filing_succeeds_once_the_fired_heavy_rule_
/// carries_any_teeth_box`: that test pinned the defect. Any
/// machine label settled the filing, so a pass that labelled every heavy
/// rule "informing" lifted the gate for a whole store at once. "Informing"
/// only says nothing could be tried - it is the question, not an answer.
#[test]
fn an_informing_label_alone_never_settles_a_fired_heavy_rule() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-r-old", "r")).unwrap();
    legacy_thinly_answered(&mut store, "boxed-heavy", Some("r"));
    let existing = show(&store, "boxed-heavy").unwrap();
    let mut labelled = existing.clone();
    labelled.tags.push(TEETH_INFORMING_TAG.to_string());
    legacy_revise(&mut store, &labelled);
    serve_n(&mut store, "boxed-heavy", "hook", 1);

    let err = file_now(&mut store, &eval_report("eval-r-new", "r")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("boxed-heavy"), "{}", refusal.problem);
}

fn filing_refusal(store: &mut EventStore, report: &str, project: &str) -> Option<String> {
    match file_now(store, &eval_report(report, project)) {
        Ok(_) => None,
        Err(WriteError::Refused(refusal)) => Some(refusal.problem),
        Err(other) => panic!("expected a refusal or a filing: {other}"),
    }
}

/// `n` heavy rules without a tooth or a real reason, written in order
/// (`w-00` first), each fired once.
fn unsettled_fired_rules(store: &mut EventStore, project: &str, n: usize) -> Vec<String> {
    let ids: Vec<String> = (0..n).map(|i| format!("w-{i:02}")).collect();
    for id in &ids {
        legacy_thinly_answered(store, id, Some(project));
    }
    for id in &ids {
        serve_n(store, id, "hook", 1);
    }
    ids
}

/// THE WALL THIS REMOVES: with twelve heavy rules owed since the previous
/// report, one filing is held to a batch - the eight written longest ago -
/// and files once those eight are settled, while the other four stay owed.
#[test]
fn a_filing_is_held_to_one_batch_and_the_rest_stays_owed() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-w-0", "w")).unwrap();
    let ids = unsettled_fired_rules(&mut store, "w", 12);

    let (batch, rest) = ids.split_at(EVALUATION_TEETH_BATCH.min(ids.len()));
    let problem = filing_refusal(&mut store, "eval-w-1", "w").expect("the batch is owed");
    for id in batch {
        assert!(problem.contains(&format!("'{id}'")), "the batch must name {id}: {problem}");
    }
    for id in rest {
        assert!(!problem.contains(&format!("'{id}'")), "{id} is beyond the batch: {problem}");
    }
    assert!(problem.contains("4 more rule(s)"), "the rest must be counted, not hidden: {problem}");

    for id in batch {
        settle_by_naming_the_trigger(&mut store, id);
    }
    // UPDATED FOR CHANGE 3: a settled rule no longer takes a
    // place, so the 4 left behind - only 4 owed candidates now, well
    // inside the cap of 8 - move into `owed_now` for THIS SAME filing the
    // moment the first 8 clear, rather than waiting for a later report's
    // own cutoff. Settling only the named 8 therefore no longer lets this
    // report through; every one of the 12 still has to be settled first.
    let problem = filing_refusal(&mut store, "eval-w-1", "w").expect("the 4 left behind are still owed");
    for id in rest {
        assert!(problem.contains(&format!("'{id}'")), "the 4 left behind must now be named too: {problem}");
    }
    for id in rest {
        settle_by_naming_the_trigger(&mut store, id);
    }
    assert_eq!(filing_refusal(&mut store, "eval-w-1", "w"), None, "a fully settled pool must let the report through");
    let owed: Vec<String> = evaluation_teeth_batch(&store, Some("w")).unwrap().owed_now.into_iter().map(|(id, _)| id).collect();
    assert!(owed.is_empty(), "nothing has fired since the new report: {owed:?}");
}

/// UPDATED FOR CHANGE 3: settling one rule of the batch now
/// DOES pull the next one in, on purpose - see `teeth_batch_since`'s own
/// doc comment, "A SETTLED RULE NEVER TAKES A PLACE" / "CONSEQUENCE,
/// NAMED SO NOBODY IS SURPRISED BY IT". Of 10 fired rules, settling the
/// first leaves 9 owed; the cap of 8 now applies to THOSE 9 alone, so the
/// 8th-oldest of them (`ids[8]`, previously left for a later report)
/// moves into `owed_now` for this same filing, and only the 9th
/// (`ids[9]`) still waits.
#[test]
fn settling_a_batch_member_pulls_the_next_owed_rule_in() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-s-0", "s")).unwrap();
    let ids = unsettled_fired_rules(&mut store, "s", 10);
    settle_by_naming_the_trigger(&mut store, &ids[0]);

    let batch = evaluation_teeth_batch(&store, Some("s")).unwrap();
    assert_eq!(batch.settled, vec![ids[0].clone()]);
    let owed: Vec<&str> = batch.owed_now.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(owed, ids[1..=EVALUATION_TEETH_BATCH].iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(batch.owed_later.len(), 1);
    assert_eq!(batch.owed_later[0].0, ids[9]);
}

/// UPDATED FOR CHANGE 3: a report can only file once EVERY
/// candidate it fired is settled - a settled one no longer wastes a
/// place that would otherwise defer an owed one to `owed_later` (see
/// `teeth_batch_since`'s own doc comment), so `owed_now` always surfaces
/// up to `EVALUATION_TEETH_BATCH` of whatever is CURRENTLY owed. Settling
/// only the first 8 of 11 therefore no longer lets `eval-r1` through -
/// all 11 have to be settled first. What still holds, and is what this
/// test now proves: once that report is filed, a FRESH batch of rules
/// that fire afterwards is still asked oldest-write-first, with a rule
/// written even later waiting behind them.
#[test]
fn the_next_filing_asks_first_for_what_the_last_one_left() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-r0", "rot")).unwrap();
    let ids = unsettled_fired_rules(&mut store, "rot", 11);
    for id in &ids {
        settle_by_naming_the_trigger(&mut store, id);
    }
    file_now(&mut store, &eval_report("eval-r1", "rot")).unwrap();

    // A fresh batch, written and fired only after `eval-r1` - oldest
    // first, and a rule written later waits behind the older ones.
    let fresh_ids: Vec<String> = (0..3).map(|i| format!("v-{i:02}")).collect();
    for id in &fresh_ids {
        legacy_thinly_answered(&mut store, id, Some("rot"));
    }
    legacy_thinly_answered(&mut store, "z-newer", Some("rot"));
    for id in fresh_ids.iter().map(String::as_str).chain(["z-newer"]) {
        serve_n(&mut store, id, "hook", 1);
    }
    let batch = evaluation_teeth_batch(&store, Some("rot")).unwrap();
    let owed: Vec<&str> = batch.owed_now.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(owed, vec!["v-00", "v-01", "v-02", "z-newer"], "oldest write first, the newer one waits behind");
    assert!(batch.settled.is_empty(), "rules settled before the previous report take no place: {:?}", batch.settled);
}

/// Rules settled long ago that keep firing never fill the batch, or the
/// backlog behind them would never be asked.
#[test]
fn rules_settled_before_the_previous_report_take_no_place_in_the_batch() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..EVALUATION_TEETH_BATCH {
        let mut settled = heavy_command_rule(&format!("old-{i}"), "k");
        settled.tags = vec![format!(
            "{}an authorised fixture-command-old-{i} run is typed exactly like a wrong one",
            NO_CATCH_ON_COMMAND_REASON_PREFIX
        )];
        declare(&mut store, "s", "l", "a", &settled).unwrap();
        settle_by_naming_the_trigger(&mut store, &settled.id);
    }
    file_now(&mut store, &eval_report("eval-k-0", "k")).unwrap();
    let ids = unsettled_fired_rules(&mut store, "k", 3);
    for i in 0..EVALUATION_TEETH_BATCH {
        serve_n(&mut store, &format!("old-{i}"), "hook", 3);
    }
    let batch = evaluation_teeth_batch(&store, Some("k")).unwrap();
    let owed: Vec<String> = batch.owed_now.into_iter().map(|(id, _)| id).collect();
    assert_eq!(owed, ids);
    assert!(batch.settled.is_empty(), "{:?}", batch.settled);
}
