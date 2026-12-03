#![cfg(test)]

use super::*;

/// A box too small to reach anything: the batch record says how many were not
/// reached, none of them holds the filing, and the next start begins with them,
/// in the order they were left. A start record with no batch (a hook killed
/// between its two writes) is finished by `resume`.
#[test]
fn the_pass_stops_at_its_time_box_and_resumes() {
    let mut fx = Fx::new();
    let ids: Vec<String> = (0..12).map(|n| format!("rot-{n:02}")).collect();
    for id in &ids {
        fx.legacy(&rule(id, &format!("Keep the {id} ledger under 60 lines."), vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    }
    // A box that is over before the first rule.
    let began = begin(&fx.db, &mut fx.store, S1, "beta", "stop-ask").unwrap();
    let first = decide(&mut fx.store, began.start, Duration::ZERO);
    let machine = first.frozen.machine.clone().unwrap();
    assert!(first.frozen.decided(), "the batch record is written whatever the pass reached");
    assert_eq!((machine.not_reached, machine.items.len()), (12, 0), "{machine:?}");
    assert_eq!(machine.not_reached_ids, ids, "oldest write first");
    assert!(start_note(&first).contains("not reached this time: 12"), "{}", start_note(&first));
    // The count says what it means: why, that it is not owed here, and who goes first next time.
    assert!(
        start_note(&first).contains("the time box ended before THOR reached 12 old rule(s); they are not owed in this evaluation and they lead the next start"),
        "{}",
        start_note(&first)
    );
    assert!(model::store::evaluation_frozen_batch_owed(&fx.store, &first).unwrap().is_empty(), "what was not reached is not owed here");
    file(&mut fx, &first, "eval-beta-1").expect("none of the unreached rules holds the filing");

    // One more old rule, which fired: it would lead the pass on its own.
    fx.legacy(&rule("fired", "Keep the release notes under 40 lines.", vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    fx.served(S2, "fired", "git commit -m notes");
    let second = fx.start(S2, "beta");
    let machine = second.frozen.machine.clone().unwrap();
    assert_eq!((machine.not_reached, machine.notes), (0, 13), "a wide box decides every one: {machine:?}");
    let order: Vec<&str> = machine.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(&order[..12], ids.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), "the next start begins with what was left");
    assert_eq!(order[12], "fired");

    // The marker of a hook killed between its two writes.
    fx.legacy(&rule("late", "Keep the changelog under 80 lines.", vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    fx.quiet_others(S3, "beta");
    let cut = begin(&fx.db, &mut fx.store, S3, "beta", "stop-ask").unwrap().start;
    assert!(!cut.frozen.decided());
    assert!(file(&mut fx, &cut, "eval-beta-cut").unwrap_err().to_string().contains(model::store::STILL_DECIDING));
    // A Stop that runs out of time too says so: it never claims to have finished.
    let waiting = resumed_note(&cut);
    assert!(waiting.contains("THOR is still deciding the old rules of 'beta'") && !waiting.contains("finished deciding"), "{waiting}");
    // The short ask of a turn held again says the same, never "nothing is left, file the report":
    // that filing would be refused.
    let short = short_ask(&fx.store, &cut, 2, "today", "thor-eval");
    assert!(short.contains(model::store::STILL_DECIDING) && !short.contains("nothing on the lists is left"), "{short}");
    // A pass its caller stopped waiting for writes no batch record: nobody would be shown its note.
    // Three Stops in a row whose time is over at once: each pass thread is held until the
    // caller has given up, then released and waited for, so nothing here depends on timing.
    for stop in 1..=3 {
        let (release, hold) = std::sync::mpsc::channel();
        let (finished, done) = std::sync::mpsc::channel();
        let late = decide_by_gated(&mut fx.store, cut.clone(), Instant::now(), Some((hold, finished)));
        assert!(!late.frozen.decided(), "stop {stop}");
        release.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(60)).expect("the late pass finished");
        assert!(!open_evaluation(&fx.store, S3, "beta").unwrap().frozen.decided(), "the late pass of stop {stop} wrote its record");
    }
    let resumed = resume(&mut fx.store, S3);
    assert_eq!(resumed.len(), 1);
    assert!(resumed[0].frozen.decided() && resumed[0].id == cut.id);
    assert_eq!(outcome_of(&resumed[0], "late"), MachineOutcome::Note);
    assert!(resume(&mut fx.store, S3).is_empty(), "nothing left to finish");
    assert!(resumed_note(&resumed[0]).contains("THOR finished deciding the old rules of 'beta'"));
}

/// Nine rules that stay owed however often they are tried (a project with no
/// registered working copy: a blocker only the owner can lift), and a time box
/// that reaches three of them. Every rule must get its turn over successive
/// evaluations and none may starve - also when an evaluation in between was
/// started and never finished (its hook killed, its session quiet): that
/// start recorded nothing about what it reached, so the next one carries on
/// from the last pass that did, instead of beginning at the head again.
#[test]
fn rules_left_unreached_by_the_time_box_lead_the_next_start_until_every_rule_had_its_turn() {
    let mut fx = Fx::new();
    let ids: Vec<String> = (0..9).map(|n| format!("owed-{n}")).collect();
    for (n, id) in ids.iter().enumerate() {
        fx.legacy(&rule(id, &format!("README.md keeps `line {n}`."), vec![path("README.md")], contains("README.md", &format!("line {n}")), Some("gamma")));
    }
    let reached = |start: &EvaluationStart| -> Vec<String> {
        start.frozen.machine.as_ref().unwrap().items.iter().map(|i| i.id.clone()).collect()
    };
    let round = |fx: &mut Fx, session: &str| -> EvaluationStart {
        fx.quiet_others(session, "gamma");
        let began = begin(&fx.db, &mut fx.store, session, "gamma", "command").unwrap();
        decide_until(&mut fx.store, began.start, 20, &mut |tried| tried >= 3)
    };

    let first = round(&mut fx, S1);
    assert_eq!(reached(&first), ids[0..3].to_vec(), "oldest write first");
    assert_eq!(first.frozen.machine.as_ref().unwrap().not_reached_ids, ids[3..].to_vec());

    // A start that never got its pass: nothing recorded about what it reached.
    fx.quiet_others(S2, "gamma");
    let cut = begin(&fx.db, &mut fx.store, S2, "gamma", "stop-ask").unwrap().start;
    assert!(!cut.frozen.decided());

    let second = round(&mut fx, S3);
    assert_eq!(reached(&second), ids[3..6].to_vec(), "the unfinished start between hid what the first one left: {:?}", reached(&second));
    let third = round(&mut fx, S4);
    assert_eq!(reached(&third), ids[6..9].to_vec());

    // Everyone has had a turn; the next pass begins the circle again.
    let mut seen: Vec<String> = [&first, &second, &third].iter().flat_map(|s| reached(s)).collect();
    seen.sort();
    assert_eq!(seen, ids, "every rule was tried once in three passes");
    let fourth = round(&mut fx, S5);
    assert_eq!(reached(&fourth), ids[0..3].to_vec(), "the ones tried longest ago go first");
}

/// The pass never runs `git log -S` - the search that made a machine
/// pass outrun the hook timeout. An absent check whose literal once lived in
/// the file's history gets no history evidence from the pass, and this
/// module never names the search.
#[test]
fn the_pass_never_runs_git_log_s() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("conf.ini", "debug = true\nmode = fast\n")], true);
    fs::write(beta.join("conf.ini"), "mode = fast\n").unwrap();
    git(&beta, &["commit", "-q", "-am", "drop debug"]);
    fx.register("beta", &beta);
    let check = Some(Check::Absent { path: "conf.ini".to_string(), literal: "debug = true".to_string() });
    fx.legacy(&rule("no-debug", "conf.ini never holds `debug = true`.", vec![path("conf.ini")], check, Some("beta")));
    assert!(crate::prove::lived_in_history(&beta, "conf.ini", "debug = true").is_some(), "the fixture's history does hold it");

    let start = fx.start(S1, "beta");
    assert_eq!(outcome_of(&start, "no-debug"), MachineOutcome::Rule);
    let record = model::store::current_record(&fx.store, "no-debug").unwrap();
    assert!(
        !record.fields().evidence.iter().any(|e| matches!(e, TrialEvidence::LivedInHistory { .. })),
        "the pass searched no history: {:?}",
        record.fields().evidence
    );
    // Every source file of the module, read from disk, so a new file is scanned without being listed.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = vec![src.join("eval_session.rs")];
    for entry in fs::read_dir(src.join("eval_session")).unwrap() {
        let path = entry.unwrap().path();
        let is_test_file = path.file_name().is_some_and(|name| name == "tests.rs" || name == "pass_tests.rs");
        if path.extension().is_some_and(|ext| ext == "rs") && !is_test_file {
            sources.push(path);
        }
    }
    assert!(sources.len() >= 10, "the module's source files were found: {sources:?}");
    for path in sources {
        let source = fs::read_to_string(&path).unwrap();
        assert!(
            !source.contains("lived_in_history") && !source.contains("\"-S\""),
            "the pass must never call the history search: {}",
            path.display()
        );
    }
}

/// A contains rule whose literal an uncommitted edit
/// removed from the registered working tree, while the default branch still
/// holds it - a machine blocker, one point about that file, never the
/// agent's. Once the edit is dropped the next start closes the point, and
/// the rule is a rule again without anyone touching it.
#[test]
fn working_tree_differs_is_a_machine_blocker() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\nplain line\n")], true);
    fx.register("beta", &beta);
    fx.legacy(&rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    let first = fx.start(S1, "beta");
    assert_eq!(outcome_of(&first, "co"), MachineOutcome::Rule);

    fs::write(beta.join("NOTES.md"), "mid-edit\nplain line\n").unwrap();
    let second = fx.start(S2, "beta");
    let blocked = item_of(&second, "co");
    assert_eq!(blocked.outcome, MachineOutcome::Blocked, "{blocked:?}");
    assert_eq!(blocked.blocker.as_ref().map(|b| (b.code.as_str(), b.subject.as_str())), Some(("working-tree-differs", "NOTES.md")));
    assert_eq!(second.frozen.batch(), &[] as &[String], "not in the agent's batch");
    let points = model::store::open_points(&fx.store, Some("beta")).unwrap();
    assert_eq!(points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["open-working-tree-differs-beta-notes-md"]);
    assert!(points[0].machine && points[0].subject.as_deref() == Some("NOTES.md"));
    assert!(
        points[0].text.contains("NOTES.md in ")
            && points[0].text.contains("no longer holds 'keep me', while the default branch still does - the checkout is mid-change; nothing to do until that change is committed or dropped")
            && points[0].text.contains("'co'"),
        "{}",
        points[0].text
    );
    assert_eq!(model::store::current_verdict(&fx.store, "co"), CurrentVerdict::RuleProven, "the rule keeps its check and its verdict");
    file(&mut fx, &second, "eval-beta-2").expect("a working tree mid-change holds no filing");

    fs::write(beta.join("NOTES.md"), "keep me\nplain line\n").unwrap();
    let third = fx.start(S3, "beta");
    let machine = third.frozen.machine.clone().unwrap();
    assert_eq!(machine.points_closed.len(), 1, "{machine:?}");
    assert_eq!(machine.points_closed[0].0, "open-working-tree-differs-beta-notes-md");
    assert!(model::store::open_points(&fx.store, Some("beta")).unwrap().is_empty());
    assert_eq!(model::store::current_verdict(&fx.store, "co"), CurrentVerdict::RuleProven, "a rule again, without the agent");
    assert_eq!(third.frozen.batch(), &[] as &[String]);
}

/// A literal gone from the working tree AND from the default branch is the
/// agent's: in the batch, and it holds the filing until the file holds the
/// literal again or the rule has a verdict written after the start.
#[test]
fn a_literal_gone_from_both_needs_the_agent() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\nplain line\n")], true);
    fx.register("beta", &beta);
    fx.legacy(&rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    fx.start(S1, "beta");
    fs::write(beta.join("NOTES.md"), "rewritten\nplain line\n").unwrap();
    git(&beta, &["commit", "-q", "-am", "rewrite"]);

    let second = fx.start(S2, "beta");
    assert_eq!(outcome_of(&second, "co"), MachineOutcome::NeedsAgent);
    assert_eq!(second.frozen.batch(), &["co".to_string()]);
    assert!(model::store::open_points(&fx.store, Some("beta")).unwrap().is_empty(), "no machine point: the agent can fix this");
    let err = file(&mut fx, &second, "eval-beta-2").unwrap_err().to_string();
    assert!(err.contains("'co'") && err.contains("NOTES.md does not contain 'keep me'"), "{err}");
    fs::write(beta.join("NOTES.md"), "rewritten\nkeep me\n").unwrap();
    file(&mut fx, &second, "eval-beta-2").expect("the file holds the literal again");
}

/// Twenty old rules whose checks bite and whose text only
/// fails to name the literal - sixteen on the A4 list with the exact revise
/// call each, four wait for the next start, none in the batch of eight.
#[test]
fn a4_only_items_get_their_own_list_of_16() {
    let mut fx = Fx::new();
    let ids: Vec<String> = (0..20).map(|n| format!("a4-{n:02}")).collect();
    for (n, id) in ids.iter().enumerate() {
        fx.legacy(&rule(
            id,
            &format!("Never wipe data volume {n} with the acme tool."),
            vec![cmd(&format!("acme-tool-{n:02}"))],
            forbidden(&[&format!("--wipe-{n:02}")]),
            Some("beta"),
        ));
    }
    let start = fx.start(S1, "beta");
    let machine = start.frozen.machine.clone().unwrap();
    assert_eq!((machine.a4_only, machine.needs_agent, machine.bites, machine.notes), (20, 0, 0, 0), "{machine:?}");
    assert_eq!(start.frozen.a4_list(), &ids[..16]);
    assert_eq!(start.frozen.batch(), &[] as &[String], "none in the batch of 8");
    // The record keeps the whole note; what the session is shown is the same
    // note cut to the size Claude Code shows, with the cut named.
    let shown = start_note(&start);
    assert!(shown.len() <= START_NOTE_BUDGET, "{} bytes", shown.len());
    let note = render_start_note(&start.id, &start.frozen);
    for (n, id) in ids.iter().enumerate().take(16) {
        let call = format!("mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names '--wipe-{n:02}'>\")");
        assert_eq!(item_of(&start, id).call.as_deref(), Some(call.as_str()));
        assert!(note.contains(&call), "{id}: {note}");
    }
    assert!(note.contains("4 more rule(s) like these wait for the next evaluation"), "{note}");
    // The room the rewording has: the A4 line says
    // how many characters are left, so a reword fits the first time.
    let used = "Never wipe data volume 0 with the acme tool.".chars().count();
    let budget = format!("text budget: {} of 300 characters left (the text is {used} now)", 300 - used);
    assert!(note.contains(&budget), "{budget}: {note}");
    assert!(!note.contains("mcp__thor__revise(id: \"a4-16\""), "the seventeenth is not this evaluation's: {note}");
    let err = file(&mut fx, &start, "eval-beta-1").unwrap_err().to_string();
    assert!(err.contains("'a4-00'") && err.contains("'a4-15'") && !err.contains("'a4-16'"), "{err}");

    // The agent names the literal in one of them: a write with its own
    // trial, after the start - settled. The next start's list moves up by
    // one: the fifteen still open, then the first of the four that waited.
    let before = model::store::show(&fx.store, "a4-00").unwrap();
    let mut named = before.clone();
    named.text = "Never wipe data volume 0 with `--wipe-00`.".to_string();
    let corpus = Corpus::load(&fx.store);
    let tried = {
        let env = teeth::Env { store: &fx.store, db: Some(&fx.db) };
        let root = project::registered_checkout(&fx.store, named.project.as_deref());
        let write = teeth::Write { item: &named, before: Some(&before), because: None, parent_rev: None };
        teeth::trial(&env, &write, &root, &teeth::SessionCtx::default(), &corpus, &teeth::Disputes::default(), &[])
    };
    let stored = teeth::stored_item(&named, &tried).expect("naming the literal makes it a rule");
    model::store::revise_tried_scoped(&mut fx.store, S1, "l", "mcp", &before, &stored, &before, None, None, tried.record.as_ref(), None, None).unwrap();
    assert!(!model::store::settlement(&fx.store, "a4-00", Some(&start)).is_owed());

    let next = fx.start(S2, "beta");
    assert_eq!(next.frozen.machine.as_ref().unwrap().a4_only, 19);
    assert_eq!(next.frozen.a4_list(), &ids[1..17]);
}

/// A rule stored by dispute, the way the write tools store one: THOR's own
/// trial with the three legitimate calls named, the writer's `because`
/// (when it gave one) in the event body. Distinct words per rule, or the
/// gate reads two of them as one fact.
pub(crate) fn disputed(fx: &mut Fx, n: usize, because: Option<&str>) -> String {
    let id = format!("bundle-{n:02}");
    let mut item = rule(
        &id,
        &format!("Prove w{n}a w{n}b w{n}c w{n}d with `git clone --mirror` plus fsck, never with `git bundle list-heads`."),
        vec![cmd("git bundle")],
        None,
        Some("demo"),
    );
    item.severity = None;
    let corpus = Corpus::load(&fx.store);
    let disputes = teeth::Disputes {
        legitimate_calls: vec![
            "git bundle list-heads backup.bundle".to_string(),
            "git clone --mirror origin.git backup.git".to_string(),
            "git clone origin.git work".to_string(),
        ],
        ..Default::default()
    };
    let tried = {
        let env = teeth::Env { store: &fx.store, db: Some(&fx.db) };
        let root = project::registered_checkout(&fx.store, item.project.as_deref());
        let write = teeth::Write { item: &item, before: None, because: None, parent_rev: None };
        teeth::trial(&env, &write, &root, &teeth::SessionCtx::default(), &corpus, &disputes, &[])
    };
    let stored = teeth::stored_item(&item, &tried).expect("a dispute makes it a note");
    model::store::declare_in_scoped_because(&mut fx.store, "s", "l", "a", &stored, None, None, tried.record.as_ref(), None, because).unwrap();
    id
}

/// A rule stored by a may_change dispute on `pkg<n>.json` in demo's working
/// copy: its own place (a path anchor), so ten of them fit.
pub(crate) fn disputed_span(fx: &mut Fx, n: usize, because: Option<&str>) -> String {
    let id = format!("span-{n:02}");
    let mut item = rule(
        &id,
        &format!("Bump the 'version' in pkg{n}.json with every release of w{n}a w{n}b w{n}c."),
        vec![path(&format!("pkg{n}.json"))],
        None,
        Some("demo"),
    );
    item.severity = None;
    let corpus = Corpus::load(&fx.store);
    let disputes = teeth::Disputes { may_change: vec!["version".to_string()], ..Default::default() };
    let tried = {
        let env = teeth::Env { store: &fx.store, db: Some(&fx.db) };
        let root = project::registered_checkout(&fx.store, item.project.as_deref());
        let write = teeth::Write { item: &item, before: None, because: None, parent_rev: None };
        teeth::trial(&env, &write, &root, &teeth::SessionCtx::default(), &corpus, &disputes, &[])
    };
    let stored = teeth::stored_item(&item, &tried).expect("a dispute makes it a note");
    model::store::declare_in_scoped_because(&mut fx.store, "s", "l", "a", &stored, None, None, tried.record.as_ref(), None, because).unwrap();
    id
}

/// What the agent is handed for a dispute: the item with its argument, its
/// spans and the writer's reason (or "no reason recorded"), the exact call
/// that hangs the real check, the exact call that confirms the dispute, when
/// it is done, and one example.
#[test]
fn a_dispute_written_since_the_previous_report_is_on_the_start_note_with_its_calls() {
    let mut fx = Fx::new();
    let why = "list-heads is only the example here; the rule is about proving a bundle by cloning it";
    let reasoned = disputed(&mut fx, 1, Some(why));
    let silent = disputed(&mut fx, 2, None);
    let start = fx.start(S1, "demo");
    let ids: Vec<String> = start.frozen.dispute_list().iter().map(|d| d.id.clone()).collect();
    assert_eq!(ids, [reasoned.clone(), silent.clone()]);
    assert_eq!(start.frozen.dispute_list()[0].because.as_deref(), Some(why));
    assert_eq!(start.frozen.dispute_list()[1].because, None);

    let note = start_note(&start);
    assert!(note.contains("c. DISPUTES TO VERIFY - 2 rule(s) stored by dispute"), "{note}");
    assert!(note.contains("WHAT THIS MEANS:") && note.contains("WHEN AN ITEM IS DONE:") && note.contains("EXAMPLE:"), "{note}");
    assert!(note.contains(&format!("writer's reason: '{}", &why[..45])), "{note}");
    assert!(note.contains("no reason recorded"), "{note}");
    for id in [&reasoned, &silent] {
        assert!(
            note.contains(&format!(
                "Call 1 (hang the check): mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded to name the subject>\", \
                 check_kind: \"forbidden\", check_literals: [\"<the subject>\"], because: \"<only if it drops a quoted form"
            )),
            "{id}: {note}"
        );
        assert!(note.contains(&format!("Call 2 (confirm the dispute): mcp__thor__revise(id: \"{id}\", because: \"<why 'git bundle list-heads backup.bundle' is legitimate, 20+ chars>\")")), "{id}: {note}");
    }
    assert!(note.contains("WHEN AN ITEM IS DONE: THOR accepted the call"), "{note}");
    assert!(note.contains("one shorter than 20 characters is refused"), "call 2 says THOR enforces the length: {note}");
    assert!(note.contains("Retracting the rule with a reason also settles an item"), "a retract is named as the other exit: {note}");
    // Frozen: the record carries them, so the note and the record agree.
    assert_eq!(model::store::frozen_ids(&start).iter().filter(|id| id.starts_with("bundle-")).count(), 2);
    // Nothing to verify: the section still says so, in one line.
    let mut quiet = Fx::new();
    let none = quiet.start(S1, "demo");
    assert!(start_note(&none).contains("c. DISPUTES TO VERIFY - no rule stored by dispute since the previous evaluation waits to be verified."));
}

/// The start note carries THOR's health and the
/// refusal outcomes known at the start, each with its meaning, the exact calls,
/// when it is done and an example - so the agent can act before it files, not
/// only read about them after.
#[test]
fn the_start_note_shows_health_and_refusal_outcomes_known_so_far_with_their_calls() {
    let mut fx = Fx::new();
    let demo = fx.checkout("demo", &[("NOTES.md", "x\n")], true);
    fx.register("demo", &demo);
    // Raw fixture events, the way the attester's records read on the log: a test
    // holds no token of THOR's own.
    let fault = serde_json::json!({"hook_fault": {
        "tool_use_id": "toolu_01FaultExample", "hook_event": "PreToolUse", "exit_code": 126, "at": "2026-10-07T09:12:00.000Z" }});
    fx.store.append_event(S2, S2, model::store::ATTESTER_ACTOR, EventKind::GateStoodAside, &model::store::hook_fault_entity(S2), None, &fault.to_string()).unwrap();
    fx.legacy(&rule("rule-zeta", "Never run `git push --force` on the main branch of this project.", vec![cmd("git push")], forbidden(&["--force"]), Some("demo")));
    let body = r#"{"at":"2026-10-07T09:20:00Z","target":"git push --force-with-lease origin main","tool_use_id":"toolu_02"}"#;
    let seq = fx.store.append_event(S2, S2, "hook", EventKind::GateRefused, "rule-zeta", None, body).unwrap().seq;
    let verified = serde_json::json!({"refusal_seq": seq, "field": true, "why": "fixture"});
    fx.store.append_event(S2, S2, model::store::ATTESTER_ACTOR, EventKind::GateStoodAside, "rule-zeta", None, &verified.to_string()).unwrap();
    let zeta = model::store::show(&fx.store, "rule-zeta").unwrap();
    let mut cleared = zeta.clone();
    cleared.check = None;
    let baseline = model::gate::ClearedFields { check: true, ..Default::default() }.baseline(&zeta);
    model::store::revise_because(&mut fx.store, S2, "l", "mcp", &baseline, &cleared, &zeta, Some("it refused a lease push, which is safe")).unwrap();

    let start = fx.start(S1, "demo");
    assert!(start.frozen.machine.as_ref().unwrap().signals.is_some(), "frozen with the start");
    let note = start_note(&start);
    let section = &note[note.find("\n\n3. SIGNALS BEFORE YOU FILE").expect(&note)..];
    assert!(
        section.contains("\n   a. THOR health since the previous report: 1 hook launch failure(s) (PreToolUse, exit 126, session 373e8610, at 2026-10-07T09:12:00Z), 0 version-skew event(s)."),
        "{section}"
    );
    assert!(
        section.contains("\n   b. REFUSAL OUTCOMES since the previous report: 1 verified refusal(s), 1 followed by a weakening or retract"),
        "{section}"
    );
    assert!(section.contains("\n      - 'rule-zeta': refused 'git push --force-with-lease origin main' at log seq"), "{section}");
    assert!(section.contains(", then weakened (check cleared) at log seq"), "{section}");
    assert!(section.contains("\n         Read: mcp__thor__history(id: \"rule-zeta\")"), "{section}");
    assert!(
        section.contains(
            "\n         If the refusal was right, restore: mcp__thor__revise(id: \"rule-zeta\", check_kind: \"forbidden\", \
             check_literals: [\"--force\"], because: \"<why the weakening was a mistake - at least 20 characters>\")"
        ),
        "{section}"
    );
    for part in ["WHAT THIS MEANS:", "WHAT TO DO", "DONE WHEN:", "EXAMPLE:"] {
        assert_eq!(section.matches(part).count(), 2, "both signals say {part}: {section}");
    }
    assert!(section.is_ascii(), "plain ASCII");

    // Nothing to report: each signal says so and what to do about it.
    let mut quiet = Fx::new();
    let none = quiet.start(S1, "demo");
    let note = start_note(&none);
    assert!(note.contains("\n   a. THOR health since the previous report: 0 hook launch failure(s), 0 version-skew event(s)."), "{note}");
    assert!(note.contains("\n   b. REFUSAL OUTCOMES since the previous report: no verified refusal since the previous report to follow."), "{note}");
    assert_eq!(note.matches("Nothing to do here.").count(), 2, "{note}");
}

/// At most the batch's own cap of eight per evaluation; the rest are named
/// in the record and listed first by the next start, which an answered one
/// never re-enters.
#[test]
fn disputes_follow_the_batch_cap_and_the_rest_come_first_next_time() {
    let mut fx = Fx::new();
    let files: Vec<(String, String)> = (0..10).map(|n| (format!("pkg{n}.json"), "{\"version\":\"1.0.0\"}\n".to_string())).collect();
    let refs: Vec<(&str, &str)> = files.iter().map(|(p, c)| (p.as_str(), c.as_str())).collect();
    let demo = fx.checkout("demo", &refs, true);
    fx.register("demo", &demo);
    let ids: Vec<String> =
        (0..10).map(|n| disputed_span(&mut fx, n, Some("a reason of at least twenty characters, written for the test"))).collect();
    let start = fx.start(S1, "demo");
    let machine = start.frozen.machine.clone().unwrap();
    let listed: Vec<String> = machine.disputes.iter().map(|d| d.id.clone()).collect();
    assert_eq!(listed, &ids[..8]);
    assert_eq!(machine.disputes_later_ids, &ids[8..]);
    let note = start_note(&start);
    assert!(note.contains("2 more dispute(s) wait for the next evaluation, which lists them first."), "{note}");
    assert!(!note.contains("Call 1 (hang the check): mcp__thor__revise(id: \"span-08\""), "{note}");
    assert!(
        note.contains("check_kind: \"contains\", check_path: \"pkg0.json\", check_literal: \"<the subject>\""),
        "a span dispute hangs a contains check on the file the rule is bound to: {note}"
    );
    assert!(note.contains("because: \"<why 'version' may change, 20+ chars>\""), "{note}");

    // A later evaluation after a report was filed since: the two that did not
    // fit are written BEFORE that report and still come first.
    let report_id = report("eval-demo-1", "demo");
    let body = model::store::canonical_body(&report_id).unwrap();
    fx.store.append_event("s", "eval", "agent", EventKind::FactCreated, &report_id.id, None, &body).unwrap();
    let carried = model::store::unverified_disputes(&fx.store, "demo", model::store::newest_evaluation_report_seq(&fx.store, Some("demo")).unwrap(), &machine.disputes_later_ids).unwrap();
    let again: Vec<String> = carried.iter().map(|d| d.id.clone()).collect();
    assert_eq!(again, &ids[8..], "only the left-over ones, nothing else is newer than the report");
    let none = model::store::unverified_disputes(&fx.store, "demo", model::store::newest_evaluation_report_seq(&fx.store, Some("demo")).unwrap(), &[]).unwrap();
    assert!(none.is_empty(), "left alone they fall out of the window: {none:?}");
}
