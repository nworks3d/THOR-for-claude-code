#![cfg(test)]

use super::*;

/// A start record as a busy store makes one: demotions on the batch, an A4
/// list, disputes, health trouble, probable false blocks and an owner queue of
/// carrying sessions. Built raw (a test holds no THOR actor token).
pub(crate) fn busy_frozen(batch: usize, a4: usize, disputes: usize, blocks: usize, carriers: usize, judgement: usize) -> Frozen {
    let long_because = "your check (forbidden 'alpha-dev reset', 'beta-prod reset', 'alpha-dev && git reset', 'beta-prod && git reset' \
                        on 'git') was not stored: it refuses 'git alpha-dev reset' and 'git beta-prod reset' but lets \
                        'git alpha-dev && git reset' and 'git beta-prod && git reset' through, and a check must refuse every form it names";
    let mut machine = MachinePass { box_secs: 20, needs_agent: batch, a4_only: a4, ..MachinePass::default() };
    let mut batch_ids = Vec::new();
    for n in 0..batch {
        let id = format!("batch-rule-{n}");
        machine.items.push(model::store::MachineItem {
            id: id.clone(),
            outcome: MachineOutcome::NeedsAgent,
            detail: format!("DEMOTION, nothing written: it bit when matcher 7c1e9d02ab35 tried it - {long_because}"),
            call: Some(format!("mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded>\", check_kind: \"forbidden\", check_literals: [\"alpha-dev reset\"], because: \"<why - at least 20 characters>\")")),
            blocker: None,
            seq: None,
        });
        batch_ids.push(id);
    }
    let mut a4_ids = Vec::new();
    for n in 0..a4 {
        let id = format!("a4-rule-{n}");
        machine.items.push(model::store::MachineItem {
            id: id.clone(),
            outcome: MachineOutcome::A4Only,
            detail: "its check bites, but its text does not name the literal 'system prune'".to_string(),
            call: Some(format!("mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names 'system prune'>\")")),
            blocker: None,
            seq: None,
        });
        a4_ids.push(id);
    }
    machine.disputes = (0..disputes)
        .map(|n| model::store::DisputeItem {
            id: format!("dispute-rule-{n}"),
            seq: 100 + n as i64,
            arguments: vec![("legitimate_calls".to_string(), vec!["git grep --no-index -n \"TODO\" some/scratch-folder".to_string()])],
            because: Some("requiring the flag refuses all 7 real git grep calls inside real repositories".to_string()),
            files: Vec::new(),
        })
        .collect();
    let carried_by: Vec<model::store::Carrier> = (0..carriers)
        .map(|n| model::store::Carrier {
            session: format!("{n:08x}-1111-4222-8333-444455556666"),
            agent: None,
            filed_at: format!("2026-10-{:02}T10:00:00Z", 1 + n % 7),
            report: format!("eval-demo-{n}"),
        })
        .collect();
    machine.points = vec![model::store::MachinePoint {
        id: model::store::GLOBAL_RULES_POINT_ID.to_string(),
        blocker: model::store::MachineBlocker { code: "no-working-copy".to_string(), subject: String::new() },
        rules: vec!["rule-without-project-a".to_string(), "rule-without-project-b".to_string()],
        carried_by,
    }];
    machine.signals = Some(model::store::SignalsSoFar {
        health: "THOR health since the previous report: 1 hook launch failure(s) (PreToolUse, exit 126, session 5e1f0c3a), 0 version-skew event(s).".to_string(),
        hook_failures: 1,
        host_wide_failures: 0,
        skew_events: 0,
        refusals: format!("REFUSAL OUTCOMES since the previous report: {blocks} verified refusal(s), {blocks} followed by a weakening or retract of the refusing rule (probable false blocks), rate 100.0 percent, one-sided 95 percent upper bound 100.0 percent. A proxy read from the log: a rule can change for other reasons, and it feeds no ranking and no gate."),
        false_blocks: (0..blocks)
            .map(|n| model::store::FalseBlock {
                rule: format!("refused-rule-{n}"),
                line: format!("'refused-rule-{n}': refused 'docker system prune --filter until=24h' at log seq {}, then weakened (check cleared) at log seq {}", 10 + n, 20 + n),
                restore: format!("mcp__thor__revise(id: \"refused-rule-{n}\", check_kind: \"forbidden\", check_literals: [\"system prune\"], because: \"<why the weakening was a mistake - at least 20 characters>\")"),
            })
            .collect(),
        false_blocks_more: 0,
        ..Default::default()
    });
    Frozen {
        session: S1.to_string(),
        project: "demo".to_string(),
        started_seq: 500,
        started_by: "command".to_string(),
        started_unix: 1_790_000_000,
        prev_report_seq: 0,
        judgement: (0..judgement).map(|n| format!("judged-rule-{n}")).collect(),
        judgement_later: 0,
        reread: vec![],
        batch: Some(batch_ids),
        batch_later: 0,
        a4_list: Some(a4_ids),
        open_points: vec![model::store::GLOBAL_RULES_POINT_ID.to_string()],
        machine: Some(machine),
        void: None,
        superseded: None,
        fired: std::collections::BTreeMap::new(),
        outranked: Vec::new(),
        report_id: String::new(),
        said: None,
    }
}

pub(crate) const BUSY_ID: &str = "evaluation-start-demo-500";

/// Bytes the live-state note keeps free below `START_NOTE_BUDGET`, for a
/// signal and a nudge that are added to it later.
pub(crate) const START_NOTE_ROOM: usize = 550;

/// A busy state (25 carrying sessions on one open point, four disputes) shows
/// every section a session acts on, whole, inside the size Claude Code shows,
/// with the open points - which need nothing - last.
#[test]
fn a_busy_start_note_shows_every_section_the_session_acts_on_within_the_hook_limit() {
    let frozen = busy_frozen(1, 0, 4, 1, 25, 0);
    let whole = render_start_note(BUSY_ID, &frozen);
    assert!(whole.len() <= START_NOTE_BUDGET, "this state is the live one: whole, uncut ({} bytes)", whole.len());
    // Room for what is added next: the busy state keeps at least this much below
    // the budget, so a later signal or nudge does not cut a list.
    assert!(whole.len() + START_NOTE_ROOM <= START_NOTE_BUDGET, "only {} bytes of room: {whole}", START_NOTE_BUDGET - whole.len());
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes: {note}", note.len());
    assert!(note.len() < crate::session_start::HOOK_OUTPUT_LIMIT_BYTES, "{} bytes", note.len());
    assert!(!note.contains("NOT shown here"), "this state fits whole, nothing is cut: {note}");
    for must in [
        "a. THE BATCH",
        "'batch-rule-0'",
        "b. THE A4 LIST",
        "c. DISPUTES TO VERIFY",
        "'dispute-rule-3'",
        "3. SIGNALS BEFORE YOU FILE",
        "a. THOR health since the previous report",
        "b. REFUSAL OUTCOMES since the previous report",
        "'refused-rule-0'",
        "4. OPEN POINTS",
    ] {
        assert!(note.contains(must), "missing {must}: {note}");
    }
    // The order: what the session acts on first, what needs no action last.
    let at = |needle: &str| note.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
    assert!(at("a. THE BATCH") < at("c. DISPUTES TO VERIFY") && at("c. DISPUTES TO VERIFY") < at("3. SIGNALS BEFORE YOU FILE"));
    assert!(at("3. SIGNALS BEFORE YOU FILE") < at("4. OPEN POINTS"));
    // The owner queue is a count and the last three sessions, not 25 sessions.
    assert!(note.contains("carried by 25 valid evaluation(s), the last 3: session"), "{note}");
    assert!(note.matches(" on 2026-10-").count() <= 4, "three carriers and the audit date, not 25 sessions: {note}");
}

/// The crowded places of a start record as the busiest store makes them: three
/// places, each with a dozen long-named facts.
pub(crate) fn crowded_places() -> Vec<model::store::OutrankedPlace> {
    ["scripts/deploy-to-production.sh", "docker compose up --build --force-recreate", "src/components/billing/InvoiceTable.tsx"]
        .iter()
        .enumerate()
        .map(|(p, value)| model::store::OutrankedPlace {
            kind: if value.starts_with("docker") { model::item::TargetKind::Command } else { model::item::TargetKind::Path },
            value: value.to_string(),
            occupants: (0..12).map(|n| format!("a-rather-long-fact-id-about-the-place-{p}-number-{n:02}")).collect(),
            always: false,
        })
        .collect()
}

/// The always place (the pinned facts the session start block cuts) is listed in
/// the start note with what it means and the exits, and names at most eight ids.
#[test]
fn the_overflowing_always_place_is_named_in_the_start_note() {
    let mut frozen = busy_frozen(0, 0, 0, 0, 0, 0);
    frozen.outranked = vec![model::store::OutrankedPlace {
        kind: model::item::TargetKind::Path,
        value: model::store::STANDING_PLACE_LABEL.to_string(),
        occupants: (0..24).map(|n| format!("pinned-{n:02}")).collect(),
        always: true,
    }];
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    for must in [
        "e. CROWDED PLACES - 1 place(s)",
        "'the pinned standing rules (session start block)': 24 pinned fact(s) do not fit",
        "'pinned-00'",
        "'pinned-07'",
        "and 16 more",
        "unpin it",
    ] {
        assert!(note.contains(must), "missing {must}: {note}");
    }
    assert!(!note.contains("'pinned-08'"), "only eight ids are named: {note}");
}

/// THE CROWDED PLACES JOIN THE NOTE WITHOUT BREAKING ITS SIZE: three places of
/// twelve facts, on top of the busiest state the other tests build, still fit
/// the budget (cut from the far end, never silently), the list is whole when
/// there is room, and the sections the session acts on survive.
#[test]
fn crowded_places_fit_the_start_note_within_the_size_budget() {
    // A full verdict list and three full places: all shown, with what they mean,
    // and the places are what a cut takes last of the lists the session acts on
    // besides the verdicts.
    let mut frozen = busy_frozen(0, 0, 0, 0, 0, 5);
    frozen.outranked = crowded_places();
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes", note.len());
    assert!(
        !note.contains("of this list are NOT shown here"),
        "five verdicts and three places lose nothing the session acts on ({} bytes): {note}",
        note.len()
    );
    for must in [
        "e. CROWDED PLACES - 3 place(s) (at most 3)",
        "FOLD",
        "MOVE",
        "RETRACT",
        "DONE WHEN: the place holds 4 or fewer facts",
        "'scripts/deploy-to-production.sh': 12 facts",
        "'docker compose up --build --force-recreate (command)': 12 facts",
        format!(
            "the most-served first, a quarter of what could be listed - at least {} and at most {} per evaluation",
            model::store::EVALUATION_JUDGEMENT_LIST_MIN,
            model::store::EVALUATION_JUDGEMENT_LIST_MAX
        )
        .as_str(),
        "'judged-rule-4'",
    ] {
        assert!(note.contains(must), "missing {must}: {note}");
    }

    // The busiest state of every list at once: the budget still holds, the
    // batch and the disputes survive, and any cut is named.
    let mut frozen = busy_frozen(8, 16, 8, 8, 25, 5);
    frozen.outranked = crowded_places();
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes: {note}", note.len());
    assert!(note.contains("a. THE BATCH") && note.contains("c. DISPUTES TO VERIFY"), "{note}");
    assert!(note.contains("NOT shown here"), "a cut says so: {note}");
    assert!(
        model::store::EVALUATION_OUTRANKED_LIST == 3 && frozen.outranked.len() == model::store::EVALUATION_OUTRANKED_LIST,
        "the fixture holds a full list of places"
    );
}

/// The line that says how many probable false blocks are not listed also names
/// the command that lists every one, and says the listed ones are the rules
/// that refused the most calls.
#[test]
fn the_false_blocks_not_listed_come_with_the_command_that_lists_them() {
    let mut frozen = busy_frozen(0, 0, 0, 8, 0, 0);
    frozen.machine.as_mut().unwrap().signals.as_mut().unwrap().false_blocks_more = 130;
    let note = render_start_note(BUSY_ID, &frozen);
    assert!(note.contains("130 more are not listed here"), "{note}");
    assert!(note.contains("the rules that refused the most calls"), "{note}");
    assert!(note.contains(&format!("`{}`", model::store::doctor_full_command_for(None))), "{note}");
    assert!(model::store::doctor_full_command_for(None).contains("--full"));
}

/// A note that cannot fit cuts from the least actionable end, and says what it
/// held back and where the whole note is: never a silent cut, and the sections
/// a session acts on (the batch, the disputes, the signals' health) survive.
#[test]
fn an_overfull_start_note_cuts_from_the_least_actionable_end_and_says_so() {
    let frozen = busy_frozen(8, 16, 8, 8, 25, 0);
    let whole = render_start_note(BUSY_ID, &frozen);
    assert!(whole.len() > START_NOTE_BUDGET, "fixture is overfull: {} bytes", whole.len());
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes", note.len());
    for must in ["a. THE BATCH", "c. DISPUTES TO VERIFY", "3. SIGNALS BEFORE YOU FILE", "a. THOR health since", "b. REFUSAL OUTCOMES", "4. OPEN POINTS", "'batch-rule-0'"] {
        assert!(note.contains(must), "missing {must}: {note}");
    }
    // Every cut names its list's held-back count and the record to read.
    let cuts = note.matches("more item(s) of this list are NOT shown here").count();
    assert!(cuts >= 1, "the note was cut and says so: {note}");
    assert!(note.contains(&format!("mcp__thor__get(id: \"{BUSY_ID}\")")), "{note}");
    // The least actionable go first: the A4 list is cut before the batch is.
    let shown = |prefix: &str| note.matches(&format!("\n      - '{prefix}")).count();
    assert!(shown("a4-rule-") < 16, "the A4 list gave way: {note}");
    // The whole note, with every item, is what the record keeps.
    for n in 0..16 {
        assert!(whole.contains(&format!("\n      - 'a4-rule-{n}'")), "{n}");
    }
}

/// The lists the note gave up on are named, for the bug candidates: a note that
/// shows everything it asks for names none, and the open points and the false
/// blocks (which need nothing) are never counted.
#[test]
fn the_lists_a_start_note_cut_are_named_and_only_those_that_need_action() {
    let light = busy_frozen(1, 0, 4, 1, 25, 0);
    assert!(lists_cut(BUSY_ID, &light, START_NOTE_BUDGET).is_empty());
    let overfull = busy_frozen(8, 16, 8, 8, 25, 0);
    let cut = lists_cut(BUSY_ID, &overfull, START_NOTE_BUDGET);
    assert!(cut.contains(&"A4 list"), "{cut:?}");
    assert!(cut.iter().all(|list| ["A4 list", "disputes", "batch"].contains(list)), "only lists that need action are named: {cut:?}");
    if cut.contains(&"batch") {
        assert!(cut.contains(&"disputes") && cut.contains(&"A4 list"), "the batch is given up after the others: {cut:?}");
    }
    assert!(lists_cut(BUSY_ID, &overfull, usize::MAX).is_empty(), "with room for the whole note nothing is cut");
}

/// A hook failure that was the machine going to sleep or shutting down is
/// explained in the start note with its meaning, the one thing to do (nothing),
/// when it is done and an example; it is not a THOR failure, so the real
/// launch-failure explanation does not appear for it alone.
#[test]
fn the_start_note_explains_hook_failures_that_were_the_machine_and_not_thor() {
    let signals = |hook_failures: usize, host_wide_failures: usize| model::store::SignalsSoFar {
        health: "THOR health since the previous report: x.".to_string(),
        hook_failures,
        host_wide_failures,
        refusals: "REFUSAL OUTCOMES: none.".to_string(),
        ..Default::default()
    };
    let render = |s: &model::store::SignalsSoFar| {
        let mut out = String::new();
        signals_section(&mut out, "eval-demo", s, &Caps::all());
        out
    };

    let only = render(&signals(0, 3));
    for part in ["WHAT THIS MEANS: 3 hook(s) failed while the machine was going to sleep or shutting down - not THOR", "WHAT TO DO: nothing", "DONE WHEN:", "EXAMPLE:"] {
        assert!(only.contains(part), "missing {part}: {only}");
    }
    assert!(!only.contains("a hook launch failure is a THOR hook"), "no THOR alarm for it: {only}");
    assert!(only.is_ascii(), "plain ASCII");

    let mixed = render(&signals(1, 2));
    assert!(mixed.contains("a hook launch failure is a THOR hook"), "{mixed}");
    assert!(mixed.contains("The 2 marked \"failed while the machine was going to sleep or shutting down - not THOR\" are not launch failures"), "{mixed}");

    let neither = render(&signals(0, 0));
    assert!(neither.contains("Nothing to do here."), "{neither}");
}

// ------------------------------------------------- the false-block sweep in the note

/// `busy_frozen` with what the false-block sweep found: `rules` rules, each
/// with an example, and `more` it did not list.
pub(crate) fn busy_frozen_with_sweep(rules: usize, more: usize) -> Frozen {
    let mut frozen = busy_frozen(1, 0, 4, 1, 25, 0);
    let signals = frozen.machine.as_mut().unwrap().signals.as_mut().unwrap();
    signals.sweep = (0..rules)
        .map(|n| model::store::SweepHit {
            rule: format!("sweep-rule-{n}"),
            kind: if n % 2 == 0 { "rule" } else { "answer" }.to_string(),
            refuses: 40 + n,
            of: 156_188,
            ran_fine: 3 + n,
            example: "'docker system prune --all' (2026-10-03), ran fine".to_string(),
        })
        .collect();
    signals.sweep_more = more;
    if let Some(clause) = crate::sweep::proxy_clause(&signals.sweep, more) {
        signals.refusals.push(' ');
        signals.refusals.push_str(&clause);
    }
    frozen
}

/// A sweep with nothing to say adds nothing: the busy note is what it was
/// before the sweep existed.
#[test]
fn a_sweep_that_found_nothing_leaves_the_start_note_as_it_was() {
    let frozen = busy_frozen(1, 0, 4, 1, 25, 0);
    let note = render_start_note(BUSY_ID, &frozen);
    assert!(!note.contains("FALSE-BLOCK SWEEP"), "{note}");
    assert!(!note.contains("walked around"), "{note}");
    assert!(note.len() <= START_NOTE_BUDGET);
}

/// The sweep's rules are item d of section 2: what they mean, the exact call,
/// when an item is done, an example - and the proxy line says where they are.
#[test]
fn the_start_note_lists_the_rules_the_sweep_found_with_the_call_the_done_criterion_and_an_example() {
    let frozen = busy_frozen_with_sweep(2, 0);
    let note = render_start_note(BUSY_ID, &frozen);
    for must in [
        "d. FALSE-BLOCK SWEEP - 2 item(s) would refuse or fire on real calls or replies of the last 30 days that ran fine (all of the record covered): 'sweep-rule-0', 'sweep-rule-1'.",
        "WHAT THIS MEANS:",
        "WHAT TO DO, per rule:",
        "mcp__thor__revise(id: \"<id>\", text: \"<reworded>\", check_kind: \"forbidden\", check_literals: [\"<narrower literal>\"], because: \"<why, 20+ characters>\")",
        "DONE WHEN:",
        "EXAMPLE:",
        "- 'sweep-rule-0': would refuse 40 of 156188 real, 3 ran fine; e.g. 'docker system prune --all' (2026-10-03), ran fine",
        "- 'sweep-rule-1': would fire on 41 of 156188 real, 4 ran fine;",
        "The proxy cannot see a false block that was walked around without weakening the rule: the false-block sweep (item d of section 2) names 2 rule(s) or answer-rulebook entr(y/ies)",
    ] {
        assert!(note.contains(must), "missing {must}: {note}");
    }
    let at = |needle: &str| note.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
    assert!(at("c. DISPUTES TO VERIFY") < at("d. FALSE-BLOCK SWEEP") && at("d. FALSE-BLOCK SWEEP") < at("3. SIGNALS BEFORE YOU FILE"));
    assert!(note.is_ascii(), "plain ASCII");
}

/// A note that cannot hold the sweep as well gives up what needs no action
/// first, then the A4 list; the sweep's rules are cut only after those, from
/// the far end, and the cut says how many it held back and where the whole
/// note is. Nothing actionable goes silently.
#[test]
fn the_sweeps_rules_survive_a_cut_that_takes_the_less_actionable_first_and_a_cut_says_so() {
    // Busy as the live store is, plus six rules from the sweep.
    let frozen = busy_frozen_with_sweep(6, 2);
    let whole = render_start_note(BUSY_ID, &frozen);
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes (the whole note is {}): {note}", note.len(), whole.len());
    assert!(note.contains("d. FALSE-BLOCK SWEEP"), "{note}");
    assert!(note.contains("- 'sweep-rule-0':"), "the first rule of the sweep is shown: {note}");
    assert!(note.contains("a. THE BATCH") && note.contains("c. DISPUTES TO VERIFY") && note.contains("'batch-rule-0'"), "{note}");
    // The ones the sweep did not list are counted, and where they are read.
    assert!(note.contains("2 more are named by `serve sweep`, not here."), "{note}");
    // Whatever was cut says so and says where the whole note is.
    assert!(whole.len() > START_NOTE_BUDGET, "fixture is overfull: {} bytes", whole.len());
    let listed = (0..6).filter(|n| note.contains(&format!("- 'sweep-rule-{n}':"))).count();
    assert!(listed < 6, "the fixture cuts at least one of the six sweep rules, {listed} shown: {note}");
    assert!(note.contains("NOT shown here") && note.contains(&format!("mcp__thor__get(id: \"{BUSY_ID}\")")), "{note}");
}

/// Of the two, the sweep's rules outrank the probable false blocks the proxy
/// read from the log and the A4 list: those give way first.
#[test]
fn the_sweeps_rules_outrank_the_proxys_probable_false_blocks_and_the_a4_list() {
    let mut frozen = busy_frozen(1, 16, 1, 8, 25, 0);
    let signals = frozen.machine.as_mut().unwrap().signals.as_mut().unwrap();
    signals.sweep = (0..4)
        .map(|n| model::store::SweepHit {
            rule: format!("sweep-rule-{n}"),
            kind: "rule".to_string(),
            refuses: 12,
            of: 156_188,
            ran_fine: 2,
            example: "'docker system prune' (2026-10-03), ran fine".to_string(),
        })
        .collect();
    let whole = render_start_note(BUSY_ID, &frozen);
    assert!(whole.len() > START_NOTE_BUDGET, "fixture is overfull: {} bytes", whole.len());
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes", note.len());
    let a4_shown = note.matches("
      - 'a4-rule-").count();
    assert!(a4_shown < 16, "the A4 list gave way ({a4_shown} of 16 shown): {note}");
    for n in 0..4 {
        assert!(note.contains(&format!("- 'sweep-rule-{n}':")), "sweep-rule-{n} was cut before the A4 list and the probable false blocks: {note}");
    }
}

/// The frozen sweep survives the record: a start written before the sweep
/// existed reads back with none, and one with hits reads back whole.
#[test]
fn the_sweeps_findings_are_part_of_the_frozen_signals_and_an_older_record_reads_back_without_them() {
    let frozen = busy_frozen_with_sweep(2, 1);
    let text = serde_json::to_string(&frozen).unwrap();
    let back: Frozen = serde_json::from_str(&text).unwrap();
    let signals = back.machine.as_ref().unwrap().signals.as_ref().unwrap();
    assert_eq!((signals.sweep.len(), signals.sweep_more), (2, 1));
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let signals = value["machine"]["signals"].as_object_mut().unwrap();
    for gone in ["sweep", "sweep_more", "sweep_partial"] {
        signals.remove(gone);
    }
    let older: Frozen = serde_json::from_value(value).unwrap();
    assert!(older.machine.unwrap().signals.unwrap().sweep.is_empty());
}
