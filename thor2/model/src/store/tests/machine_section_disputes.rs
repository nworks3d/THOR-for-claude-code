use super::*;
use super::machine_section_hooks_and_batch::hook_fault;

/// A reason that is not one settles nothing: the confirm call (call 2)
/// needs the same twenty characters a dispute needs when it is written.
#[test]
fn a_filler_reason_does_not_answer_a_frozen_dispute() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-filler", Some("the version line moves with every release"), may_change("version"));
    let first = record_start_only(&mut store, "gf-session", "demo");
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]).unwrap(), ..MachinePass::default() };
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture", vec![], 0, vec![], pass).unwrap();
    let existing = show(&store, "dsp-filler").unwrap();
    for filler in ["ok", "it is fine", "checked, it stands"] {
        revise_tried_scoped(&mut store, "gf-session", "l", "a", &existing, &existing, &existing, Some(filler), None, None, None, None).unwrap();
        assert_eq!(evaluation_frozen_disputes_owed(&store, &start).unwrap().len(), 1, "'{filler}' answers nothing");
    }
    revise_tried_scoped(&mut store, "gf-session", "l", "a", &existing, &existing, &existing, Some("only the version number moves, never the rule"), None, None, None, None).unwrap();
    assert!(evaluation_frozen_disputes_owed(&store, &start).unwrap().is_empty(), "twenty characters of reason answer it");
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
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]).unwrap(), ..MachinePass::default() };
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
        unverified_disputes(&store, "demo", since, carried).unwrap().into_iter().map(|d| d.id).collect()
    };
    assert_eq!(ids(&[]), ["new-one", "new-two"], "after the window, answered ones left out");
    assert_eq!(ids(&["old-one".to_string()]), ["old-one", "new-one", "new-two"], "a left-over one comes first");
    let list = unverified_disputes(&store, "demo", since, &[]).unwrap();
    assert_eq!(list[0].because.as_deref(), Some("only the version number moves, never the rule"));
    assert_eq!(list[1].because, None);
    assert_eq!(list[0].arguments, [("may_change".to_string(), vec!["version".to_string()])]);
    assert!(unverified_disputes(&store, "other-project", since, &[]).unwrap().is_empty(), "another project's rules are not listed");
}

/// A start freezes the disputes; the filing is held until the agent has
/// answered each one with its own revise and a reason, and nothing else
/// answers it.
#[test]
fn a_frozen_dispute_holds_the_filing_until_the_agent_answers_it() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-held", Some("the version line moves with every release"), may_change("version"));
    let first = record_start_only(&mut store, "gd-session", "demo");
    let pass = MachinePass { disputes: unverified_disputes(&store, "demo", 0, &[]).unwrap(), ..MachinePass::default() };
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
    assert_eq!(evaluation_frozen_disputes_owed(&store, &start).unwrap().len(), 1);

    // One with a reason does.
    let existing = show(&store, "dsp-held").unwrap();
    let answered =
        revise_tried_scoped(&mut store, "gd-session", "l", "a", &existing, &existing, &existing, Some("only the version number moves, never the rule"), None, None, None, None)
            .unwrap()
            .seq;
    attest(&mut store, "gd-session", "dsp-held", answered);
    assert!(evaluation_frozen_disputes_owed(&store, &start).unwrap().is_empty());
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

/// Session B's first round was closed as void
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

/// A fold retracted a rule whose check still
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

/// REFUSED and SIDE DOORS read "0" for every report because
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

/// "write(s) refused by THOR's own trial" counts the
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
