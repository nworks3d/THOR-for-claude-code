use super::*;

/// A reason that is not one settles nothing: the confirm call (call 2)
/// needs the same twenty characters a dispute needs when it is written.
#[test]
fn a_filler_reason_does_not_answer_a_frozen_dispute() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-filler", Some("the version line moves with every release"), may_change("version"));
    let first = record_start_only(&mut store, "gf-session", "demo");
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]), ..MachinePass::default() };
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture", vec![], 0, vec![], pass).unwrap();
    let existing = show(&store, "dsp-filler").unwrap();
    for filler in ["ok", "it is fine", "checked, it stands"] {
        revise_tried_scoped(&mut store, "gf-session", "l", "a", &existing, &existing, &existing, Some(filler), None, None, None, None).unwrap();
        assert_eq!(evaluation_frozen_disputes_owed(&store, &start).len(), 1, "'{filler}' answers nothing");
    }
    revise_tried_scoped(&mut store, "gf-session", "l", "a", &existing, &existing, &existing, Some("only the version number moves, never the rule"), None, None, None, None).unwrap();
    assert!(evaluation_frozen_disputes_owed(&store, &start).is_empty(), "twenty characters of reason answer it");
}

/// The disputes the agent verified stay visible in the machine section,
/// one line each: by call 1 (a check hung), by call 2 (a reason), by a
/// retract, or still unverified - read from the log, never typed.
#[test]
fn the_machine_section_lists_how_each_frozen_dispute_was_verified() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["fd-call-one", "fd-call-two", "fd-retracted", "fd-open"] {
        declare_disputed(&mut store, id, Some("the span is only an example"), may_change("version"));
    }
    let first = record_start_only(&mut store, "fd-session", "demo");
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]), ..MachinePass::default() };
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture", vec![], 0, vec![], pass).unwrap();
    assert_eq!(start.frozen.dispute_list().len(), 4);

    let one = show(&store, "fd-call-one").unwrap();
    let mut hung = one.clone();
    hung.text = "Never run `git bundle create` on the staging repository.".to_string();
    hung.check = Some(Check::Forbidden { literals: vec!["git bundle create".to_string()] });
    revise_tried_scoped(&mut store, "fd-session", "l", "a", &one, &hung, &one, None, None, None, None, None).unwrap();
    let two = show(&store, "fd-call-two").unwrap();
    revise_tried_scoped(&mut store, "fd-session", "l", "a", &two, &two, &two, Some("only the version number moves, never the rule"), None, None, None, None).unwrap();
    retract(&mut store, "fd-session", "l", "a", "fd-retracted", "the rule it guarded was removed", None).unwrap();

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("\n\nDISPUTES TO VERIFY (frozen at the start): 4 rule(s)."), "{section}");
    assert!(section.contains("\n- 'fd-call-one': verified by call 1 (a check was hung: forbidden 'git bundle create') at log seq"), "{section}");
    assert!(section.contains("\n- 'fd-call-two': verified by call 2 (the dispute confirmed) at log seq"), "{section}");
    assert!(section.contains(" - reason: only the version number moves, never the rule"), "{section}");
    assert!(section.contains("\n- 'fd-retracted': settled by a retract at log seq"), "{section}");
    assert!(section.contains(" - reason: the rule it guarded was removed"), "{section}");
    assert!(section.contains("\n- 'fd-open': NOT verified"), "{section}");
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
}

/// A start with no frozen dispute says so in one line.
#[test]
fn a_machine_section_with_no_frozen_dispute_says_none() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "fn-session", "demo");
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("\n\nDISPUTES TO VERIFY (frozen at the start): 0 rule(s)."), "{section}");
}

/// Which disputes an evaluation hands to the agent: the ones written since
/// the previous report, plus the left-over ones first, minus the answered.
#[test]
fn unverified_disputes_follow_the_window_the_carry_and_the_answers() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "old-one", None, may_change("version"));
    let since = store.get_next_seq().unwrap() - 1;
    declare_disputed(&mut store, "new-one", Some("only the version number moves, never the rule"), may_change("version"));
    declare_disputed(&mut store, "new-two", None, may_change("version"));
    declare_disputed(&mut store, "new-answered", None, may_change("version"));
    let existing = show(&store, "new-answered").unwrap();
    revise_tried_scoped(&mut store, "s", "l", "a", &existing, &existing, &existing, Some("restated: the span is incidental"), None, None, None, None)
        .unwrap();
    let ids = |carried: &[String]| -> Vec<String> {
        unverified_disputes(&store, "demo", since, carried).into_iter().map(|d| d.id).collect()
    };
    assert_eq!(ids(&[]), ["new-one", "new-two"], "after the window, answered ones left out");
    assert_eq!(ids(&["old-one".to_string()]), ["old-one", "new-one", "new-two"], "a left-over one comes first");
    let list = unverified_disputes(&store, "demo", since, &[]);
    assert_eq!(list[0].because.as_deref(), Some("only the version number moves, never the rule"));
    assert_eq!(list[1].because, None);
    assert_eq!(list[0].arguments, [("may_change".to_string(), vec!["version".to_string()])]);
    assert!(unverified_disputes(&store, "other-project", since, &[]).is_empty(), "another project's rules are not listed");
}

/// A start freezes the disputes; the filing is held until the agent has
/// answered each one with its own revise and a reason, and nothing else
/// answers it.
#[test]
fn a_frozen_dispute_holds_the_filing_until_the_agent_answers_it() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-held", Some("the version line moves with every release"), may_change("version"));
    let first = record_start_only(&mut store, "gd-session", "demo");
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]), ..MachinePass::default() };
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture, decided", vec![], 0, vec![], pass)
        .unwrap();
    assert_eq!(start.frozen.dispute_list().len(), 1);
    assert!(frozen_ids(&start).contains(&"dsp-held".to_string()), "a frozen dispute is a frozen item");

    let err = file_in(&mut store, &eval_report("eval-demo-1", "demo"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("1 dispute(s) on this evaluation's frozen dispute list"), "{}", refusal.problem);
    assert!(refusal.problem.contains("'dsp-held'") && refusal.problem.contains("may_change ['version']"), "{}", refusal.problem);
    assert!(refusal.problem.contains("mcp__thor__revise(id: \"<id>\", because:"), "{}", refusal.problem);

    // A revise that gives no reason answers nothing.
    let existing = show(&store, "dsp-held").unwrap();
    let mut reworded = existing.clone();
    reworded.tags = vec!["a-tag".to_string()];
    let silent = revise_tried_scoped(&mut store, "gd-session", "l", "a", &existing, &reworded, &existing, None, None, None, None, None).unwrap().seq;
    attest(&mut store, "gd-session", "dsp-held", silent);
    assert_eq!(evaluation_frozen_disputes_owed(&store, &start).len(), 1);

    // One with a reason does.
    let existing = show(&store, "dsp-held").unwrap();
    let answered =
        revise_tried_scoped(&mut store, "gd-session", "l", "a", &existing, &existing, &existing, Some("only the version number moves, never the rule"), None, None, None, None)
            .unwrap()
            .seq;
    attest(&mut store, "gd-session", "dsp-held", answered);
    assert!(evaluation_frozen_disputes_owed(&store, &start).is_empty());
    file_in(&mut store, &eval_report("eval-demo-1", "demo"), &start).expect("answered, so the report files");
}

/// FALSE BLOCKS AS A NUMBER: the machine section links each verified
/// refusal of the window to what happened to its rule afterwards. A rule
/// whose check an agent cleared or that was retracted after refusing is a
/// probable false block; one left alone is not; a refusal that is not
/// verified, or was made by the evaluating session itself, is not counted.
#[test]
fn the_machine_section_links_each_verified_refusal_to_what_happened_to_its_rule() {
    let mut store = EventStore::in_memory().unwrap();
    let ids = [
        ("ro-weak", "ledger"),
        ("ro-gone", "manifest"),
        ("ro-same", "roster"),
        ("ro-own", "timetable"),
        ("ro-unverified", "glossary"),
    ];
    for (id, subject) in ids {
        let mut item = checked_sample();
        item.id = id.to_string();
        item.project = Some("mp".to_string());
        item.text = format!("The {subject} file files/{id}.md keeps the line `keep me`.");
        item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: format!("files/{id}.md") }];
        item.check = Some(Check::Contains { path: format!("files/{id}.md"), literal: "keep me".to_string() });
        item.tags.clear();
        declare(&mut store, "mp-session", "l", "test", &item).unwrap();
    }
    let start = record_start(&mut store, "mp-session", "mp");
    let quiet_seq = store.get_next_seq().unwrap() - 1;
    let refuse = |store: &mut EventStore, session: &str, id: &str, verified: Option<bool>| {
        let body = r#"{"at":"2026-10-01T00:00:00Z","target":"files/x.md","tool_use_id":"toolu_1"}"#;
        let seq = store.append_event(session, session, "hook", EventKind::GateRefused, id, None, body).unwrap().seq;
        if let Some(field) = verified {
            record_refusal_verification(store, session, SystemActor::new(ATTESTER_ACTOR), id, seq, field, "fixture").unwrap();
        }
    };
    for id in ["ro-weak", "ro-gone", "ro-same"] {
        refuse(&mut store, "other-session", id, Some(true));
    }
    refuse(&mut store, "mp-session", "ro-own", Some(true));
    refuse(&mut store, "other-session", "ro-unverified", None);

    let item_of = |store: &EventStore, id: &str| {
        let events = store.get_events_by_entity(id).unwrap();
        item_before(&events, i64::MAX).unwrap()
    };
    let weak = item_of(&store, "ro-weak");
    let mut cleared = weak.clone();
    cleared.check = None;
    let baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&weak);
    revise_because(&mut store, "mp-session", "l", "mcp", &baseline, &cleared, &weak, Some("the file is gone")).unwrap();
    retract(&mut store, "shell", "l", "cli", "ro-gone", "files/ro-gone.md is gone", None).unwrap();

    let none = render_machine_section(&store, &start, quiet_seq);
    assert!(none.contains("\nREFUSAL OUTCOMES in the window: no verified refusal "), "{none}");
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    let line = section.lines().find(|l| l.starts_with("REFUSAL OUTCOMES in the window:")).expect("the line");
    assert!(line.starts_with("REFUSAL OUTCOMES in the window: 3 verified refusal(s)"), "{line}");
    assert!(line.contains("2 followed by a weakening or retract of the refusing rule (probable false blocks)"), "{line}");
    assert!(line.contains(&crate::refusal_outcome::rate_words(2, 3)), "{line}");
    assert!(line.contains("A proxy"), "{line}");
    assert!(line.contains("Rules that refused: 'ro-gone' (1x), 'ro-same' (1x), 'ro-weak' (1x)."), "the rules are named, not only counted: {line}");
    // Each probable false block is named: the rule, the refused call, and
    // what followed. The one left alone, the unverified and the evaluating
    // session's own are not listed.
    assert!(
        section.contains("\nprobable false blocks, each with the call that was refused and what followed (at most 8 are listed, the rules that refused the most calls first):"),
        "{section}"
    );
    assert!(
        section.contains("\n- 'ro-weak': refused 'files/x.md' at log seq") && section.contains(", then weakened (check cleared) at log seq"),
        "{section}"
    );
    assert!(
        section.contains("\n- 'ro-gone': refused 'files/x.md' at log seq") && section.contains(", then retracted at log seq"),
        "{section}"
    );
    for quiet in ["- 'ro-same'", "- 'ro-own'", "- 'ro-unverified'"] {
        assert!(!section.contains(quiet), "{quiet} is no probable false block: {section}");
    }
    // The same calls the start note prints: a read, and the restore - a
    // revise with the old check plus a reason for a weakened rule, a
    // remember under a new id tagged with the old one for a retracted one.
    assert!(section.contains("\n  Read: mcp__thor__history(id: \"ro-weak\")"), "{section}");
    assert!(
        section.contains("\n  If the refusal was right, restore: mcp__thor__revise(id: \"ro-weak\", check_kind: \"contains\", check_path: \"files/ro-weak.md\", check_literal: \"keep me\", because: \"<why the weakening was a mistake - at least 20 characters>\")"),
        "{section}"
    );
    assert!(section.contains("\n  Read: mcp__thor__history(id: \"ro-gone\")"), "{section}");
    assert!(
        section.contains("restore: mcp__thor__remember(id: \"ro-gone-restored\", kind: \"orientation\"") && section.contains("tags: [\"restored-from:ro-gone\"]"),
        "{section}"
    );
    // No refusal is anonymous: the REFUSED line names the rule of each one it counts.
    let refused = section.lines().find(|l| l.starts_with("REFUSED:")).expect("the line");
    assert!(refused.contains(" Rules the hook refused: 'ro-gone', 'ro-own', 'ro-same', 'ro-unverified', 'ro-weak'."), "{refused}");
    // N and the start record's own seq are told apart.
    let evaluation = section.lines().find(|l| l.starts_with("EVALUATION:")).expect("the line");
    assert!(
        evaluation.contains(&format!("itself written at log seq {}); N = {} is the log position the start note names", start.seq, start.frozen.started_seq)),
        "{evaluation}"
    );
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
    assert_eq!(render_machine_section(&store, &start, filed_seq), section, "pure");
}

/// What the start note shows before the agent files: THOR's health and the
/// refusal outcomes between the previous report and the start, each
/// probable false block with the exact call that would put the rule back.
#[test]
fn signals_so_far_name_the_health_and_the_false_blocks_before_the_start() {
    let mut store = EventStore::in_memory().unwrap();
    let attester = SystemActor::new(ATTESTER_ACTOR);
    // Before the previous report: not in the window.
    assert!(record_hook_fault(&mut store, "mp-session", attester, &hook_fault("old")).unwrap().is_some());
    let prev_report_seq = store.get_next_seq().unwrap() - 1;
    for (id, literal) in [("sg-weak", "keep me"), ("sg-gone", "keep it")] {
        let mut item = checked_sample();
        item.id = id.to_string();
        item.project = Some("mp".to_string());
        item.text = format!("The file files/{id}.md keeps the line `{literal}` and nothing else.");
        item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: format!("files/{id}.md") }];
        item.check = Some(Check::Contains { path: format!("files/{id}.md"), literal: literal.to_string() });
        item.tags.clear();
        declare(&mut store, "mp-session", "l", "test", &item).unwrap();
    }
    assert!(record_hook_fault(&mut store, "other-session", attester, &hook_fault("new")).unwrap().is_some());
    for id in ["sg-weak", "sg-gone"] {
        let body = r#"{"at":"2026-10-01T00:00:00Z","target":"files/x.md","tool_use_id":"toolu_1"}"#;
        let seq = store.append_event("other-session", "other-session", "hook", EventKind::GateRefused, id, None, body).unwrap().seq;
        record_refusal_verification(&mut store, "other-session", attester, id, seq, true, "fixture").unwrap();
    }
    let weak = show(&store, "sg-weak").unwrap();
    let mut cleared = weak.clone();
    cleared.check = None;
    let baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&weak);
    revise_because(&mut store, "mp-session", "l", "mcp", &baseline, &cleared, &weak, Some("the file is gone")).unwrap();
    retract(&mut store, "shell", "l", "cli", "sg-gone", "files/sg-gone.md is gone", None).unwrap();
    let started_seq = store.get_next_seq().unwrap() - 1;
    // After the start: never in the window.
    assert!(record_hook_fault(&mut store, "other-session", attester, &hook_fault("later")).unwrap().is_some());

    let signals = signals_so_far(&store, prev_report_seq, started_seq, &HashSet::new());
    assert_eq!(
        signals.health,
        "THOR health since the previous report: 1 hook launch failure(s) (SessionStart, exit 126, session other-se, at 2026-10-06T22:29:00Z), 0 version-skew event(s)."
    );
    assert_eq!((signals.hook_failures, signals.skew_events), (1, 0));
    assert!(signals.refusals.starts_with("REFUSAL OUTCOMES since the previous report: 2 verified refusal(s), 2 followed by"), "{}", signals.refusals);
    let rules: Vec<&str> = signals.false_blocks.iter().map(|b| b.rule.as_str()).collect();
    assert_eq!(rules, ["sg-gone", "sg-weak"]);
    assert_eq!(signals.false_blocks_more, 0);
    // The evaluation of the rules' own project lists them; the evaluation of another
    // project does not (they came back in every project's evaluation in turn).
    let own = signals_so_far_of(&store, Some("mp"), prev_report_seq, started_seq, &HashSet::new());
    assert_eq!(own.false_blocks.iter().map(|b| b.rule.as_str()).collect::<Vec<_>>(), ["sg-gone", "sg-weak"]);
    let other = signals_so_far_of(&store, Some("another-project"), prev_report_seq, started_seq, &HashSet::new());
    assert!(other.false_blocks.is_empty(), "another project's rules are not this evaluation's: {:?}", other.false_blocks);
    assert!(other.refusals.contains("no verified refusal"), "{}", other.refusals);
    let weak = signals.false_blocks.iter().find(|b| b.rule == "sg-weak").unwrap();
    assert!(weak.line.starts_with("'sg-weak': refused 'files/x.md' at log seq"), "{}", weak.line);
    assert_eq!(
        weak.restore,
        "mcp__thor__revise(id: \"sg-weak\", check_kind: \"contains\", check_path: \"files/sg-weak.md\", check_literal: \"keep me\", \
         because: \"<why the weakening was a mistake - at least 20 characters>\")"
    );
    let gone = signals.false_blocks.iter().find(|b| b.rule == "sg-gone").unwrap();
    assert!(gone.line.contains(", then retracted at log seq"), "{}", gone.line);
    assert!(
        gone.restore.starts_with("mcp__thor__remember(id: \"sg-gone-restored\", kind: \"orientation\", text: \"The file files/sg-gone.md keeps the line `keep it`"),
        "{}",
        gone.restore
    );
    assert!(gone.restore.contains("tags: [\"restored-from:sg-gone\"]"), "{}", gone.restore);
    assert!(gone.restore.contains("targets: [{kind: \"path\", value: \"files/sg-gone.md\"}]"), "{}", gone.restore);
    assert!(gone.restore.contains("check_kind: \"contains\", check_path: \"files/sg-gone.md\", check_literal: \"keep it\""), "{}", gone.restore);
    assert!(signals.health.is_ascii() && gone.restore.is_ascii() && weak.restore.is_ascii());
}

/// A rule about a typographic character survives a plain-ASCII reply: the
/// character is named by its escape in the restore call.
#[test]
fn a_restore_call_names_a_non_ascii_character_by_its_escape() {
    let mut then = checked_sample();
    then.text = "Never write a dash like \u{2014} in prose.".to_string();
    then.check = Some(Check::Forbidden { literals: vec!["\u{2014}".to_string()] });
    let call = restore_call("typo", &then, None);
    assert!(call.is_ascii(), "{call}");
    assert!(call.contains("check_kind: \"forbidden\", check_literals: [\"\\u2014\"]"), "{call}");
    let mut now = then.clone();
    now.check = None;
    assert_eq!(
        restore_call("typo", &then, Some(&now)),
        "mcp__thor__revise(id: \"typo\", check_kind: \"forbidden\", check_literals: [\"\\u2014\"], because: \"<why the weakening was a mistake - at least 20 characters>\")"
    );
    assert_eq!(restore_call("typo", &then, Some(&then)), "nothing to restore: the rule already reads as it did when it refused");
}

/// The list of probable false blocks is capped, with the rest counted, so
/// a noisy window cannot swell the section; a refused call carrying a
/// secret shows it redacted, and a long call is cut.
#[test]
fn the_probable_false_blocks_are_capped_and_the_refused_call_is_redacted_and_cut() {
    let mut store = EventStore::in_memory().unwrap();
    let mut ids = Vec::new();
    for n in 0..10 {
        let mut item = checked_sample();
        item.id = format!("cap-{n:02}");
        item.project = Some("mp".to_string());
        item.text = format!("The file files/cap-{n:02}.md keeps the line `keep me` number {n} and nothing else.");
        item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: format!("files/cap-{n:02}.md") }];
        item.check = Some(Check::Contains { path: format!("files/cap-{n:02}.md"), literal: "keep me".to_string() });
        item.tags.clear();
        declare(&mut store, "mp-session", "l", "test", &item).unwrap();
        ids.push(item.id);
    }
    let start = record_start(&mut store, "mp-session", "mp");
    let long = "x".repeat(1000);
    for (n, id) in ids.iter().enumerate() {
        let target = match n {
            0 => "curl -H 'Authorization: Bearer ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD' https://example.test".to_string(),
            1 => long.clone(),
            2 => format!("ssh host \"{}\"", "y".repeat(400)),
            _ => "files/x.md".to_string(),
        };
        let body = serde_json::json!({"at": "2026-10-01T00:00:00Z", "target": target, "tool_use_id": "toolu_1"}).to_string();
        let seq = store.append_event("other-session", "other-session", "hook", EventKind::GateRefused, id, None, &body).unwrap().seq;
        record_refusal_verification(&mut store, "other-session", SystemActor::new(ATTESTER_ACTOR), id, seq, true, "fixture").unwrap();
        retract(&mut store, "shell", "l", "cli", id, &format!("files/{id}.md is gone"), None).unwrap();
    }
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("10 verified refusal(s), 10 followed by a weakening or retract"), "{section}");
    let from = section.find("\nprobable false blocks, each with").expect(&section);
    let block = &section[from..from + section[from..].find("\n\n").expect(&section)];
    assert_eq!(block.matches("\n- 'cap-").count(), 8, "eight are listed: {block}");
    assert!(block.contains("\n- and 2 more, not listed here; every one is listed by: doctor"), "{block}");
    assert!(block.contains("--full"), "{block}");
    let first = block.lines().find(|l| l.starts_with("- 'cap-00'")).expect(block);
    assert!(first.contains("[redacted]") && !first.contains("ghp_abcdef"), "a secret is redacted: {first}");
    let third = block.lines().find(|l| l.starts_with("- 'cap-02'")).expect(block);
    assert!(third.contains(&"y".repeat(400)), "a 400 character ssh call is kept whole, it was cut at 120: {third}");
    let second = block.lines().find(|l| l.starts_with("- 'cap-01'")).expect(block);
    assert!(second.contains(&format!("{}...'", "x".repeat(REFUSED_CALL_SHOWN))) && !second.contains(&"x".repeat(REFUSED_CALL_SHOWN + 1)), "a long call is cut: {second}");
}

/// The probable false blocks a list shows are the worst ones: the rule that
/// refused the most real calls first, a rule's blocks together, ties in the
/// order the log gave. Past the cap the line names the command that lists
/// every one.
#[test]
fn the_false_blocks_listed_are_ranked_by_how_many_calls_each_rule_refused() {
    let block = |rule: &str, n: usize| FalseBlock { rule: rule.to_string(), line: format!("'{rule}' #{n}"), restore: String::new() };
    // Log order: one-off, twice, one-off, three times, twice, three times.
    let mut blocks = vec![
        block("once-a", 1),
        block("twice", 1),
        block("once-b", 1),
        block("thrice", 1),
        block("twice", 2),
        block("thrice", 2),
        block("thrice", 3),
    ];
    rank_by_refusals(&mut blocks);
    let order: Vec<String> = blocks.iter().map(|b| b.line.clone()).collect();
    assert_eq!(order, ["'thrice' #1", "'thrice' #2", "'thrice' #3", "'twice' #1", "'twice' #2", "'once-a' #1", "'once-b' #1"]);

    let many: Vec<FalseBlock> = (0..138).map(|n| block(&format!("r{n}"), 1)).collect();
    let text = false_block_lines(&many);
    assert!(text.contains("the rules that refused the most calls first"), "{text}");
    assert!(text.contains("and 130 more, not listed here; every one is listed by: "), "{text}");
    assert!(text.contains(&doctor_full_command_for(None)) && text.contains("--full"), "{text}");
}

/// THE OWNER'S GO, at the write gate: the marker of a rule marked
/// owner-approval need not be named in its text (it is answered by the
/// owner, never the call, and naming it published it to every agent); the
/// tag belongs on a requires check only; taking it off is a weakening that
/// needs a because; and the migration marks a go-marker rule once.
#[test]
fn the_owners_go_at_the_write_gate_and_its_migration() {
    let mut store = EventStore::in_memory().unwrap();
    let mut rule = heavy_command_rule("og-rule", "og");
    rule.tags = vec![OWNER_APPROVAL_TAG.to_string()];
    rule.text = "Never touch the fixture command without the owner's explicit go.".to_string();
    rule.check = Some(Check::Requires { when: "fixture-command-og-rule".to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() });
    assert!(gate::unnamed_literals(&rule).is_empty(), "the owner's marker is exempt from A4");
    declare(&mut store, "s", "l", "a", &rule).expect("an owner rule whose text does not name its marker");

    let mut plain = heavy_command_rule("og-plain", "og");
    plain.tags = vec![OWNER_APPROVAL_TAG.to_string()];
    let err = declare(&mut store, "s", "l", "a", &plain).unwrap_err();
    assert!(err.to_string().contains("carries no requires check"), "{err}");

    let mut dropped = rule.clone();
    dropped.tags.clear();
    dropped.text = "Never touch the fixture command without the owner's explicit go-owner.".to_string();
    assert!(
        gate::weakenings(&rule, &dropped).iter().any(|w| w.label == "owner approval dropped"),
        "taking the owner's go off is a weakening"
    );

    // The migration: a go-marker rule without the tag is marked, once.
    let mut old = heavy_command_rule("og-old", "og");
    old.tags.clear();
    old.text = "Never touch the fixture command without go-owner in the call.".to_string();
    old.check = Some(Check::Requires { when: "fixture-command-og-old".to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() });
    legacy(&mut store, &old);
    let other = Check::Requires { when: "fixture-command-og-other".to_string(), required: vec!["--dry-run".to_string()], exempt: Vec::new() };
    let mut not_a_marker = heavy_command_rule("og-other", "og");
    not_a_marker.tags.clear();
    not_a_marker.text = "The fixture command always runs with --dry-run first.".to_string();
    not_a_marker.check = Some(other);
    legacy(&mut store, &not_a_marker);
    assert_eq!(migrate_owner_approval(&mut store, "s"), vec!["og-old".to_string()]);
    assert!(is_owner_approval(&show(&store, "og-old").unwrap()));
    assert!(!is_owner_approval(&show(&store, "og-other").unwrap()), "a literal that is no approval marker stays as it is");
    assert!(migrate_owner_approval(&mut store, "s").is_empty(), "idempotent");
    assert!(is_approval_marker("go-alpha") && is_approval_marker("go-owner2") && !is_approval_marker("go-") && !is_approval_marker("Go-Alpha"));
}

/// Field test 2: session B's first round was closed as void
/// and a fresh one started; the report's machine section covered only the
/// fresh round, so the 61 verdicts and the edits of the first round had no
/// line and the agent summarised them from memory (67, 66, 62). An earlier
/// round of the same project that was closed as void or superseded gets a
/// line: its session, how it closed, and that session's verdicts and edits
/// between its start and this one.
#[test]
fn an_earlier_round_closed_before_this_one_has_a_line_in_the_machine_section() {
    let mut store = EventStore::in_memory().unwrap();
    let mut rule = checked_sample();
    rule.id = "er-rule".to_string();
    rule.project = Some("mp".to_string());
    declare(&mut store, "s-old", "l", "test", &rule).unwrap();
    let old = record_start(&mut store, "s-old", "mp");
    mark_verified(&mut store, "er-rule", "s-old", true);
    mark_verified(&mut store, "er-rule", "s-old", true);
    mark_verified(&mut store, "er-rule", "someone-else", true);
    let at_seq = store.get_next_seq().unwrap() - 1;
    let superseded = FrozenSuperseded { by_session: "s-new".to_string(), at_seq, idle_minutes: Some(45) };
    record_evaluation_superseded(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &old, &superseded).unwrap();
    let start = record_start(&mut store, "s-new", "mp");
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("EARLIER ROUNDS of this project closed before this one: 1."), "{section}");
    assert!(
        section.contains(&format!("- '{}' by session s-old (superseded by session s-new): 2 verdict(s) (2 useful, 0 noise) and 0 edit(s)", old.id)),
        "{section}"
    );

    // No earlier round: no line at all, so a section is byte for byte what
    // it was before this existed.
    let mut fresh = EventStore::in_memory().unwrap();
    declare(&mut fresh, "s-new", "l", "test", &rule).unwrap();
    let only = record_start(&mut fresh, "s-new", "mp");
    let filed = fresh.get_next_seq().unwrap() - 1;
    assert!(!render_machine_section(&fresh, &only, filed).contains("EARLIER ROUNDS"));
}

/// Field test 2: a fold retracted a rule whose check still
/// held (`contains durable dark` in files/INGRESS.md) and the machine
/// section listed it only as "retracted", so the lost guard was invisible.
/// A retract of a rule that carried a check is listed under the checks
/// too, naming the check that is gone with it.
#[test]
fn a_retract_that_takes_a_check_with_it_is_listed_under_the_checks() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = checked_sample();
    item.id = "gone-here".to_string();
    item.project = Some("mp".to_string());
    item.text = "docs/C.md keeps the line `keep me`.".to_string();
    item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: "docs/C.md".to_string() }];
    item.check = Some(Check::Contains { path: "docs/C.md".to_string(), literal: "keep me".to_string() });
    item.tags.clear();
    declare(&mut store, "mp-session", "l", "test", &item).unwrap();
    let start = record_start(&mut store, "mp-session", "mp");
    let at = retract(&mut store, "mp-session", "l", "mcp", "gone-here", "folded into the rule on docs/C.md that keeps 'keep me'", None).unwrap().seq;
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(
        section.contains(&format!("- 'gone-here': check lost with the retract (contains docs/C.md) at log seq {at} by")),
        "{section}"
    );
    assert_eq!(machine_section_summary(&store, &start, filed_seq).checks_weakened, 1);
}

/// Field test 11: REFUSED and SIDE DOORS read "0" for every report because
/// they cover only the evaluation itself (SPEC-ENFORCEMENT 7.8 N15 names
/// that window: from its start to its filing - a refusal outside it could
/// be planted). The window is deliberately NOT widened; the two lines now
/// say which window they count, so a reader does not take "0" for the
/// work period.
#[test]
fn refused_and_side_doors_name_the_window_they_count() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("win-rule", "mp"));
    let early = store.append_event("work-session", "work-session", "hook", EventKind::GateRefused, "win-rule", None, "{}").unwrap().seq;
    record_refusal_verification(&mut store, "work-session", SystemActor::new(ATTESTER_ACTOR), "win-rule", early, true, "fixture").unwrap();
    let start = record_start(&mut store, "mp-session", "mp");
    assert!(early < start.frozen.started_seq, "fixture: the refusal came before the evaluation");
    let late = store.append_event("work-session", "work-session", "hook", EventKind::GateRefused, "win-rule", None, "{}").unwrap().seq;
    record_refusal_verification(&mut store, "work-session", SystemActor::new(ATTESTER_ACTOR), "win-rule", late, true, "fixture").unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    let window = format!("log seq {} to {filed_seq}", start.frozen.started_seq);
    assert!(
        section.contains(&format!("REFUSED: during the evaluation itself ({window}")) && section.contains("the hook refused 1 real tool call(s)"),
        "only the refusal inside the evaluation counts, and the line says so: {section}"
    );
    assert!(
        section.contains(&format!("SIDE DOORS: 0 write(s) outside an attested THOR call during the evaluation itself ({window})")),
        "{section}"
    );
}

/// In the machine section, a refusal the EVALUATING
/// session met inside its own evaluation is never a verified real call -
/// even with a field verdict recorded before the fix - and the section
/// says how many were its own. Another session's refusal in the same
/// window still counts. `evaluation_open_in_session_at` reads the same
/// window: open after the start, not before it, closed by the filing.
#[test]
fn the_evaluating_sessions_own_refusals_are_never_proof_in_its_machine_section() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("own-rule", "mp"));
    let before = store.get_next_seq().unwrap();
    let start = record_start(&mut store, "mp-session", "mp");
    assert!(evaluation_open_in_session_at(&store, "mp-session", before, None).is_none(), "not before its start");
    let own = store.append_event("mp-session", "mp-session", "hook", EventKind::GateRefused, "own-rule", None, "{}").unwrap().seq;
    let other = store.append_event("other-session", "other-session", "hook", EventKind::GateRefused, "own-rule", None, "{}").unwrap().seq;
    for (session, seq) in [("mp-session", own), ("other-session", other)] {
        record_refusal_verification(&mut store, session, SystemActor::new(ATTESTER_ACTOR), "own-rule", seq, true, "fixture").unwrap();
    }
    assert_eq!(evaluation_open_in_session_at(&store, "mp-session", own, None).map(|s| s.id), Some(start.id.clone()));
    assert!(evaluation_open_in_session_at(&store, "other-session", other, None).is_none(), "another session has no evaluation open");
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("the hook refused 1 real tool call(s)") && section.contains("1 probe or hand-fed refusal(s)"), "{section}");
    assert!(section.contains("1 of the refusals never proof were calls the evaluating session made itself"), "{section}");
    file_in(&mut store, &eval_report("eval-mp-own", "mp"), &start).unwrap();
    let after = store.get_next_seq().unwrap();
    assert!(evaluation_open_in_session_at(&store, "mp-session", after, None).is_none(), "closed by its filing");
}

/// Field test 5 (D7): "write(s) refused by THOR's own trial" counts the
/// evaluating session's own refusals only; another session's are named
/// apart, never added.
#[test]
fn the_machine_section_counts_only_the_evaluating_sessions_trial_refusals() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "mp-session", "mp");
    for (session, id) in [("mp-session", "own-one"), ("mp-session", "own-two"), ("other-session", "theirs")] {
        record_refused_write(&mut store, session, SystemActor::new(TEETH_WRITE_ACTOR), id, "forcing", &[], "the text").unwrap();
    }
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("2 write(s) refused by THOR's own trial."), "{section}");
    assert!(section.contains("1 more write(s) refused by the trial in other sessions during the window are not counted here"), "{section}");
}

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

fn hook_fault(id: &str) -> HookFault {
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
    let live: Vec<String> = evaluation_teeth_batch(&store, Some("fb")).owed_now.into_iter().map(|(id, _)| id).collect();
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
    let owed: Vec<String> = evaluation_teeth_batch(&store, Some("w")).owed_now.into_iter().map(|(id, _)| id).collect();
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

    let batch = evaluation_teeth_batch(&store, Some("s"));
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
    let batch = evaluation_teeth_batch(&store, Some("rot"));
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
    let batch = evaluation_teeth_batch(&store, Some("k"));
    let owed: Vec<String> = batch.owed_now.into_iter().map(|(id, _)| id).collect();
    assert_eq!(owed, ids);
    assert!(batch.settled.is_empty(), "{:?}", batch.settled);
}
