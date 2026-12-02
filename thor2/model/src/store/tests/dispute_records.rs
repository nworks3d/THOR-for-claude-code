use super::*;

/// Field test 11: the TEETH sentence left out the rules tried again and
/// left as they were, so "tried 36" listed parts that summed to 35. Every
/// outcome the pass can record has a part in the sentence.
#[test]
fn the_teeth_sentence_parts_add_up_to_the_number_tried() {
    let mut store = EventStore::in_memory().unwrap();
    let outcomes = [
        MachineOutcome::Rule,
        MachineOutcome::Rule,
        MachineOutcome::Note,
        MachineOutcome::PendingHung,
        MachineOutcome::PendingKept,
        MachineOutcome::PendingKept,
        MachineOutcome::Blocked,
        MachineOutcome::NeedsAgent,
        MachineOutcome::A4Only,
        MachineOutcome::Unchanged,
        MachineOutcome::Unchanged,
        MachineOutcome::Unchanged,
    ];
    let items: Vec<MachineItem> =
        outcomes.iter().enumerate().map(|(n, o)| machine_item(&format!("tp-{n}"), *o, "fixture", None)).collect();
    let count = |o: MachineOutcome| items.iter().filter(|i| i.outcome == o).count();
    let pass = MachinePass {
        bites: count(MachineOutcome::Rule),
        notes: count(MachineOutcome::Note),
        pending_hung: count(MachineOutcome::PendingHung),
        blocked: count(MachineOutcome::Blocked),
        needs_agent: count(MachineOutcome::NeedsAgent),
        a4_only: count(MachineOutcome::A4Only),
        items: items.clone(),
        ..MachinePass::default()
    };
    assert_eq!(
        pass.bites + pass.notes + pass.pending_hung + pass.blocked + pass.needs_agent + pass.a4_only + pass.left_as_they_were(),
        items.len(),
        "every outcome has exactly one part"
    );
    let first = record_start_only(&mut store, "tp-session", "tp");
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture, decided", vec![], 0, vec![], pass)
        .unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    let line = section.lines().find(|l| l.starts_with("TEETH: THOR tried")).expect("the TEETH sentence");
    let tried: usize = line.split_whitespace().nth(3).and_then(|n| n.parse().ok()).expect("the tried count");
    let parts = line.split("): ").nth(1).and_then(|p| p.split(", not reached").next()).expect("the parts");
    let sum: usize =
        parts.split(", ").map(|part| part.split_whitespace().next().and_then(|n| n.parse::<usize>().ok()).expect("a count")).sum();
    assert_eq!((tried, sum), (12, 12), "{line}");
    assert!(line.contains("5 tried again and left as they were"), "{line}");
}

/// B1: the machine section is a pure function of the log truncated at F.
/// The filed report records what the false-block sweep found at the start,
/// beside the proxy that cannot see it - and nothing when it found nothing.
#[test]
fn the_machine_section_records_the_sweeps_findings_from_the_start_record() {
    let mut signals = SignalsSoFar::default();
    let mut frozen = Frozen {
        session: "s".to_string(),
        project: "demo".to_string(),
        started_seq: 5,
        started_by: "command".to_string(),
        started_unix: 1_790_000_000,
        prev_report_seq: 0,
        judgement: vec![],
        judgement_later: 0,
        reread: vec![],
        batch: Some(vec![]),
        batch_later: 0,
        a4_list: Some(vec![]),
        open_points: vec![],
        machine: Some(MachinePass { signals: Some(signals.clone()), ..MachinePass::default() }),
        void: None,
        superseded: None,
        fired: Default::default(),
        outranked: Vec::new(),
        report_id: String::new(),
        said: None,
    };
    assert_eq!(false_block_sweep_line(&frozen), "", "nothing found, nothing said");
    signals.sweep = vec![
        SweepHit { rule: "acme-wipe-ban".into(), kind: "rule".into(), refuses: 4, of: 900, ran_fine: 2, example: "x".into() },
        SweepHit { rule: "ask-user-to-check".into(), kind: "answer".into(), refuses: 3, of: 80, ran_fine: 1, example: "y".into() },
    ];
    signals.sweep_more = 1;
    frozen.machine = Some(MachinePass { signals: Some(signals), ..MachinePass::default() });
    let line = false_block_sweep_line(&frozen);
    assert_eq!(
        line,
        "\nFALSE-BLOCK SWEEP at the start: 3 item(s) would refuse or fire on real calls or replies of the last 30 days \
         that ran fine: 'acme-wipe-ban', 'ask-user-to-check' and 1 more (the start note lists each with its example)."
    );
}

/// The same start and the same F give the same bytes - whatever was
/// appended after F, and on a copy of the log that ends at F.
#[test]
fn machine_section_is_a_pure_function_of_the_log() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["mp-useful", "mp-noise", "mp-skipped"] {
        declare_noted(&mut store, &light_command_rule(id, "mp"));
        serve_in(&mut store, "mp-session", id, JUDGEMENT_DEBT_AFTER);
    }
    legacy_thinly_answered(&mut store, "mp-batch", Some("mp"));
    serve_n(&mut store, "mp-batch", "hook", 1);
    let start = record_start(&mut store, "mp-session", "mp");
    assert_eq!(start.frozen.batch(), ["mp-batch".to_string()]);

    let useful = mark_verified(&mut store, "mp-useful", "mp-session", true);
    let noise = store.append_event("mp-session", "mp-session", "mcp", EventKind::ItemMarkedNoise, "mp-noise", None, "{}").unwrap().seq;
    record_write_verification(&mut store, "mp-session", SystemActor::new(ATTESTER_ACTOR), &WriteCheck { entity_id: "mp-noise", event_seq: noise, attested: true, agent_id: Some("a1"), why: "fixture" }).unwrap();
    let settled = settle_by_naming_the_trigger(&mut store, "mp-batch");
    attest(&mut store, "mp-session", "mp-batch", settled.seq);
    store.append_event("x", "x", "hook", EventKind::GateRefused, "mp-batch", None, "{}").unwrap();

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert_eq!(render_machine_section(&store, &start, filed_seq), section, "twice the same");
    let expected_first = format!("=== MACHINE SECTION: derived from the log, seq {} to {filed_seq}; renderer {}; it cannot be edited ===", start.frozen.started_seq, gate::MACHINE_RENDERER_REV);
    assert_eq!(section.lines().next(), Some(expected_first.as_str()));
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
    assert!(section.contains(&format!("EVALUATION: project 'mp'; session mp-session (the main session, agent a1); started by skill (THOR's record '{}'", start.id)), "{section}");
    assert!(section.contains(&format!("- 'mp-useful': useful - verdict at log seq {useful} by the main session")), "{section}");
    assert!(section.contains(&format!("- 'mp-noise': noise - verdict at log seq {noise} by agent a1")), "{section}");
    assert!(section.contains("- 'mp-skipped': skipped - no verdict from this evaluation"), "{section}");
    assert!(section.contains("totals: 1 useful, 1 noise, 1 skipped, 0 retracted or taken off the rule track, 0 pinned; 50% useful of 2 verdict(s)."), "{section}");
    assert!(section.contains("frozen batch: 1 rule(s)."), "{section}");
    assert!(
        section.contains(&format!("- 'mp-batch': a note by THOR's trial at log seq {}, written by an attested THOR call of the main session", settled.seq)),
        "{section}"
    );
    assert!(section.contains("frozen A4 list: 0 rule(s)."), "{section}");
    assert!(section.contains("OPEN POINTS: 0 of THOR's own, 0 legacy."), "{section}");
    assert!(section.contains("1 not verified yet"), "the hook's refusal in the window has no recorded check: {section}");
    assert!(section.contains("SIDE DOORS: 0 write(s) outside an attested THOR call during the evaluation itself (log seq "), "{section}");
    assert_eq!(
        machine_section_summary(&store, &start, filed_seq),
        MachineSummary {
            started_seq: start.frozen.started_seq,
            filed_seq,
            listed: 3,
            useful: 1,
            noise: 1,
            skipped: 1,
            teeth_listed: 1,
            ..MachineSummary::default()
        }
    );

    // A copy of the log that ENDS at F gives the same bytes.
    let shipped: Vec<thor_core::event_store::ShippedEvent> =
        store.get_all_events().unwrap().iter().filter(|e| e.seq <= filed_seq).map(|e| e.to_shipped()).collect();
    let mut truncated = EventStore::in_memory().unwrap();
    truncated.ingest_batch(&shipped).unwrap();
    assert_eq!(truncated.get_next_seq().unwrap() - 1, filed_seq);
    assert_eq!(render_machine_section(&truncated, &start, filed_seq), section, "the truncated log renders the same bytes");

    // Everything appended after F changes nothing about the section at F:
    // a side-door verdict, a retract of a listed item, a new verdict, the
    // attester's record of each, more refusals.
    mark_verified(&mut store, "mp-skipped", "mp-session", true);
    mark_verified(&mut store, "mp-useful", "shell", false);
    retract(&mut store, "shell", "l", "cli", "mp-noise", "fixture-command-mp-noise no longer exists", None).unwrap();
    store.append_event("x", "x", "hook", EventKind::GateRefused, "mp-batch", None, "{}").unwrap();
    let other = record_start(&mut store, "other-session", "mp");
    file_in(&mut store, &eval_report("eval-mp-other", "mp"), &other).unwrap();
    assert_eq!(render_machine_section(&store, &start, filed_seq), section, "later events do not reach a section at F");
    assert_ne!(render_machine_section(&store, &start, store.get_next_seq().unwrap() - 1), section, "a later F reads them");
}

/// An agent cleared a TRUE check with a because and the
/// machine section said "0 weakenings", so the owner could only see it in
/// the item's history. A check cleared, moved to another file or changed in
/// the window by a write that is not THOR's own is listed and counted; THOR's
/// own verdict clearing a check (a note by its trial) is the pass's, not a
/// weakening to report.
#[test]
fn a_check_cleared_or_moved_in_the_window_is_in_the_machine_section() {
    let mut store = EventStore::in_memory().unwrap();
    let rule_with = |id: &str, anchor: &str, check: Check| {
        let mut item = checked_sample();
        item.id = id.to_string();
        item.project = Some("mp".to_string());
        item.text = format!("{anchor} keeps the line `keep me` for {id}.");
        item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: anchor.to_string() }];
        item.check = Some(check);
        // A check that guards its point carries no "nothing can catch
        // this" reason beside it.
        item.tags.clear();
        item
    };
    let plan = rule_with("plan-here", "files/PLAN.md", Check::PathExists { path: "files/PLAN.md".to_string() });
    let moved = rule_with("moved-here", "docs/A.md", Check::Contains { path: "docs/A.md".to_string(), literal: "keep me".to_string() });
    let noted = rule_with("noted-here", "docs/B.md", Check::PathExists { path: "docs/B.md".to_string() });
    for item in [&plan, &moved, &noted] {
        declare(&mut store, "mp-session", "l", "test", item).unwrap();
    }
    let start = record_start(&mut store, "mp-session", "mp");

    // An agent clears one check and moves another's file, each with a because.
    let mut cleared = plan.clone();
    cleared.check = None;
    let baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&plan);
    let cleared_at = revise_because(&mut store, "mp-session", "l", "mcp", &baseline, &cleared, &plan, Some("the file is in a full anchor")).unwrap().seq;
    let mut elsewhere = moved.clone();
    elsewhere.check = Some(Check::Contains { path: "docs/B.md".to_string(), literal: "keep me".to_string() });
    let moved_at = revise_because(&mut store, "mp-session", "l", "mcp", &moved, &elsewhere, &moved, Some("the file moved")).unwrap().seq;
    // THOR's own verdict clears a check as well (a note): not listed.
    let mut as_note = noted.clone();
    as_note.check = None;
    let body = canonical_body(&as_note).unwrap();
    store.append_event("mp-session", "l", "teeth-eval", EventKind::FactRevised, &noted.id, None, &body).unwrap();

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(
        section.contains("rules whose check was cleared, moved or changed by an agent's write rather than THOR's own trial in the window: 2."),
        "{section}"
    );
    assert!(
        section.contains(&format!("- 'plan-here': check cleared (path_exists files/PLAN.md) at log seq {cleared_at} by")),
        "{section}"
    );
    assert!(section.contains("reason: the file is in a full anchor"), "{section}");
    assert!(
        section.contains(&format!("- 'moved-here': check moved from contains docs/A.md to contains docs/B.md at log seq {moved_at} by")),
        "{section}"
    );
    assert!(!section.contains("'noted-here'"), "THOR's own verdict is not an agent's weakening: {section}");
    assert_eq!(machine_section_summary(&store, &start, filed_seq).checks_weakened, 2);
}

/// The disputes of the window, one line each, derived from the log: the
/// argument, the calls or spans it names and the writer's own reason -
/// "no reason recorded" when there is none.
#[test]
fn the_machine_section_lists_every_dispute_with_its_argument_its_literal_and_its_reason() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "md-session", "demo");
    declare_disputed(&mut store, "dsp-span", Some("the version line moves with every release, so it may change"), may_change("version"));
    declare_disputed(&mut store, "dsp-call", None, |f| {
        f.disputes.legitimate_calls = vec!["git bundle list-heads backup.bundle".to_string()]
    });
    declare_disputed(&mut store, "dsp-kept", Some("refusing every push is the whole intent of this ban"), |f| {
        f.accept_refusing = vec!["git push origin main".to_string()]
    });
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("\nnotes by dispute written in the window: 2.\n- 'dsp-span' at log seq"), "{section}");
    assert!(
        section.contains(": may_change ['version'] - because: the version line moves with every release, so it may change"),
        "{section}"
    );
    assert!(
        section.contains(": legitimate_calls ['git bundle list-heads backup.bundle'] - because: no reason recorded"),
        "a dispute with no reason says so: {section}"
    );
    assert!(section.contains("\nrules kept with accept_refusing written in the window: 1.\n- 'dsp-kept' at log seq"), "{section}");
    assert!(
        section.contains(": accept_refusing ['git push origin main'] - because: refusing every push is the whole intent of this ban"),
        "{section}"
    );
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
}

/// The agent's later revise with a reason is the dispute verified, and the
/// section says so on the same line.
#[test]
fn the_machine_section_says_when_a_dispute_was_verified_afterwards() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "mv-session", "demo");
    declare_disputed(&mut store, "dsp-later", Some("the first reason, written with the dispute"), may_change("version"));
    let existing = show(&store, "dsp-later").unwrap();
    let seq = revise_tried_scoped(&mut store, "mv-session", "l", "a", &existing, &existing, &existing, Some("restated: only the version number moves"), None, None, None, None)
        .unwrap()
        .seq;
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains(&format!("- since then verified at log seq {seq} by ")), "{section}");
    assert!(section.contains(": restated: only the version number moves"), "{section}");
}

/// THOR's own retest carries a dispute forward under its own name; the
/// reason is still the writer's, looked up through it.
#[test]
fn a_dispute_reason_is_read_through_thors_own_retest_writes() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-carried", Some("the version line moves with every release"), may_change("version"));
    let existing = show(&store, "dsp-carried").unwrap();
    let mut fields = trial_fields(&existing, RecordedVerdict::Note);
    fields.disputes.may_change = vec!["version".to_string()];
    let record = TrialRecord::seal(fields);
    revise_tried_scoped(&mut store, "retest", "l", SystemActor::new("retest"), &existing, &existing, &existing, Some("no tooth bites"), None, Some(&record), None, None)
        .unwrap();
    assert_eq!(current_dispute_reason(&store, "dsp-carried").as_deref(), Some("the version line moves with every release"));
    declare_disputed(&mut store, "dsp-silent", None, may_change("version"));
    assert_eq!(current_dispute_reason(&store, "dsp-silent"), None, "no reason was ever recorded");
    assert_eq!(current_dispute_reason(&store, "no-such-item"), None);
}

/// The agent's "confirm the dispute" call is a bare revise with a reason: no
/// trial record of its own. The reason it gives is the newest one for the
/// dispute, and doctor reads it from here - a dispute the writer left no
/// reason for shows the confirming one, and a later confirmation beats an
/// earlier reason. A reason given before the dispute began is not its reason.
#[test]
fn a_dispute_reason_follows_a_later_bare_revise_with_a_reason() {
    let mut store = EventStore::in_memory().unwrap();
    // The reason of an earlier life of the same item, before any dispute.
    declare(&mut store, "s", "l", "a", &plain_note("dsp-bare")).unwrap();
    let before = show(&store, "dsp-bare").unwrap();
    revise_tried_scoped(&mut store, "s", "l", "a", &before, &before, &before, Some("an older reason from before the dispute"), None, None, None, None).unwrap();
    declare_disputed(&mut store, "dsp-bare2", None, may_change("version"));
    assert_eq!(current_dispute_reason(&store, "dsp-bare2"), None, "none was given yet");
    let existing = show(&store, "dsp-bare2").unwrap();
    revise_tried_scoped(&mut store, "s", "l", "a", &existing, &existing, &existing, Some("checked the file: only the version number moves"), None, None, None, None).unwrap();
    assert_eq!(current_dispute_reason(&store, "dsp-bare2").as_deref(), Some("checked the file: only the version number moves"));
    revise_tried_scoped(&mut store, "s", "l", "a", &existing, &existing, &existing, Some("restated later: the heading never changes, the number does"), None, None, None, None).unwrap();
    assert_eq!(
        current_dispute_reason(&store, "dsp-bare2").as_deref(),
        Some("restated later: the heading never changes, the number does"),
        "the newest reason wins"
    );
    // THOR's own retest after the confirmation keeps it visible.
    let mut fields = trial_fields(&existing, RecordedVerdict::Note);
    fields.disputes.may_change = vec!["version".to_string()];
    let record = TrialRecord::seal(fields);
    revise_tried_scoped(&mut store, "retest", "l", SystemActor::new("retest"), &existing, &existing, &existing, Some("no tooth bites"), None, Some(&record), None, None).unwrap();
    assert_eq!(
        current_dispute_reason(&store, "dsp-bare2").as_deref(),
        Some("restated later: the heading never changes, the number does")
    );
    // An item that carries no dispute has no dispute reason, whatever it was revised for.
    assert_eq!(current_dispute_reason(&store, "dsp-bare"), None);
}

/// A refusal in an item's history carries the call it refused, as the
/// log kept it (redacted when it was written), cut to a short excerpt -
/// so a reader can tell a wrong refusal from a right one.
#[test]
fn history_carries_the_call_a_refusal_refused() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "hr-session", "l", "test", &plain_note("hr-rule")).unwrap();
    let body = r#"{"at":"2026-10-01T00:00:00Z","target":"git push --force-with-lease origin main","tool_use_id":"toolu_1"}"#;
    store.append_event("other", "other", "hook", EventKind::GateRefused, "hr-rule", None, body).unwrap();
    store.append_event("other", "other", "hook", EventKind::GateRefused, "hr-rule", None, "not json").unwrap();
    let steps = history(&store, "hr-rule").unwrap();
    assert_eq!(steps[0].refused_call, None, "a write refused nothing");
    assert_eq!(steps[1].refused_call.as_deref(), Some("git push --force-with-lease origin main"));
    assert_eq!(steps[2].refused_call, None, "a body that is not readable names no call");
}
