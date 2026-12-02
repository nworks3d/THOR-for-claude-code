//! Tests of the trial history, retest and apply, and the replay over the real calls.

use super::*;

// --------------------------------------------------------- history, D7

/// R7b.5 (Z5, D7): an earlier biting check replaced by a raw revise with no
/// because, whose literal the current text still names, turns a would-be
/// note into "needs the agent", naming that check.
#[test]
fn r7b_5_an_earlier_biting_check_removed_without_a_because_needs_the_agent() {
    let mut fx = Fx::new();
    let armed = rule("f-rule", "Never push with --force to main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let first = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    fx.legacy(&bare);
    let r = fx.retest("f-rule");
    match &r.outcome {
        Maintenance::NeedsAgent(why) => {
            assert!(why.contains(&format!("the check it carried at log seq {} (forbidden '--force' on 'git push') still bites", first.seq)), "{why}");
            assert!(why.contains("Restore it: check_kind forbidden, check_literals ['--force']"), "{why}");
        }
        other => panic!("{other:?}\n{:?}", r.lines),
    }
}

/// D7 at the write itself: a revise that drops a biting check the text
/// still names, with no because, is refused - that check forces as history;
/// the same revise with a because lands as a note and lists the check.
#[test]
fn a_write_dropping_a_biting_check_needs_a_because_or_it_forces() {
    let mut fx = Fx::new();
    let armed = rule("f-rule", "Never push with --force to main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let head = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    let (code, message) = refusal(&fx.run(&bare, Some(&armed), &SessionCtx::default(), &Disputes::default()));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains(&format!("the check it carried at log seq {} (forbidden '--force' on 'git push') still bites", head.seq)), "{message}");
    let t = fx.run_because(&bare, Some(&armed), Some("the flag is allowed on the mirror"), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Note { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("because: 'the flag is allowed on the mirror'"), "{}", receipt(&t));
}

/// D7: the teeth of an earlier text are tried and recorded, and force
/// nothing - the current text no longer composes them.
#[test]
fn the_teeth_of_an_earlier_text_are_tried_and_force_nothing() {
    let mut fx = Fx::new();
    let first = rule("old-text", "Never run `git push --force` on main.", vec![cmd("git push")], None, None);
    let mut first_stored = first.clone();
    first_stored.tags = vec![no_literal("git push")];
    fx.legacy(&first_stored);
    let mut now = first_stored.clone();
    now.text = "Ask before pushing to main.".to_string();
    fx.legacy(&now);
    let t = fx.run(&now, Some(&now), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Note { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("built from the rule's earlier texts were tried and recorded"), "{}", receipt(&t));
    let attempts = &t.record.as_ref().unwrap().fields().attempts;
    assert!(
        attempts.iter().any(|a| a.form.starts_with("derived forbidden '--force' on 'git push'") && a.outcome == AttemptOutcome::Refused),
        "the earlier text's tooth was tried: {attempts:?}"
    );
}

/// R7b.9 (FB 12, D7): a contains check removed by a revise carrying a
/// because is listed "dropped at seq N, because:..." and never makes the
/// rule need the agent.
#[test]
fn r7b_9_a_check_removed_with_a_because_forces_nothing() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("AGENTS.md", "# AGENTS\n")], true);
    fx.register("beta", &beta);
    let armed = rule("ag", "Keep the AGENTS heading in AGENTS.md.", vec![path("AGENTS.md")], contains("AGENTS.md", "AGENTS"), Some("beta"));
    let first = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    // A revise carrying a because, raw, the shape every binary writes it in.
    let body = model::store::canonical_body(&bare).unwrap();
    let body = format!("{},\"because\":\"the heading is renamed next week\"}}", &body[..body.len() - 1]);
    fx.store.append_mutate_checked("s", "ag", "a", EventKind::FactRevised, "ag", None, &body).unwrap();
    let r = fx.retest("ag");
    assert!(matches!(r.outcome, Maintenance::Note { .. }), "{:?}\n{:?}", r.outcome, r.lines);
    let lines = r.lines.join("\n");
    assert!(lines.contains(&format!("dropped at seq {}, because: 'the heading is renamed next week'", first.seq)), "{lines}");
}

// ----------------------------------------------------------- retest, apply

/// G7b.6 (F9, K10): the literal is missing from the registered working tree
/// but present in the default branch's HEAD: blocked, nothing written.
#[test]
fn g7b_6_a_working_tree_mid_change_is_blocked() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\n")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    fx.legacy(&item);
    fs::write(beta.join("NOTES.md"), "mid-edit\n").unwrap();
    let before = fx.store.get_all_events().unwrap().len();
    let r = fx.retest("co");
    assert_eq!(
        match &r.outcome {
            Maintenance::Blocked(b) => Some(b.clone()),
            _ => None,
        },
        Some(Blocker::WorkingTreeDiffers { path: "NOTES.md".to_string() }),
        "{:?}",
        r.outcome
    );
    assert!(r.write.is_none());
    assert!(apply(&mut fx.store, &r, retest_actor()).is_err());
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "nothing written");
}

/// G7b.7 (X9): a light checked rule at a binding full of heavier rivals:
/// `apply` answers "needs the agent (crowded at...)" and writes nothing.
#[test]
fn g7b_7_apply_at_a_crowded_binding_needs_the_agent() {
    let mut fx = Fx::new();
    let mut light = rule("light", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    light.severity = None;
    fx.legacy(&light);
    for n in 0..4 {
        fx.legacy(&rule(&format!("heavy-{n}"), &format!("Heavy rival {n}."), vec![cmd("git push")], None, None));
    }
    let r = fx.retest("light");
    assert!(matches!(r.outcome, Maintenance::Rule { .. }), "{:?}\n{:?}", r.outcome, r.lines);
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::NeedsAgent(why)) => assert!(why.starts_with("crowded at git push: fold this rule into a neighbour"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before);
}

/// PR's compare-and-swap: `apply` is refused when the rule moved between
/// the retest and the write; with the head unchanged it lands with its
/// record.
#[test]
fn apply_is_refused_on_a_moved_head() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    let r = fx.retest("fp");
    assert!(matches!(r.outcome, Maintenance::Rule { .. }), "{:?}", r.outcome);
    let mut moved = item.clone();
    moved.text = "Never run `git push --force` on main or release.".to_string();
    fx.legacy(&moved);
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::Moved(why)) => assert!(why.contains("changed while it was being tried (fingerprint moved) - run retest again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before);

    let r = fx.retest("fp");
    let written = apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert_eq!(written.actor, "retest");
    assert_eq!(model::store::current_verdict(&fx.store, "fp"), model::store::CurrentVerdict::RuleWired);
}

/// `apply` of a note clears the check on purpose, with the trial's because,
/// and the item reads as a note from its record.
#[test]
fn apply_writes_a_note_and_clears_the_check() {
    let mut fx = Fx::new();
    let item = rule(
        "tag",
        "Tag every release annotated with -a.",
        vec![cmd("git tag")],
        Some(Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string()], exempt: Vec::new() }),
        None,
    );
    fx.legacy(&item);
    let r = fx.retest("tag");
    assert!(matches!(&r.outcome, Maintenance::Note { because } if because.contains("was not stored")), "{:?}", r.outcome);
    let written = apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert!(written.body.contains("\"because\":"), "the note carries the trial's because");
    let now = model::store::show(&fx.store, "tag").unwrap();
    assert!(now.check.is_none());
    assert!(now.tags.contains(&model::store::TEETH_NOTE_TAG.to_string()), "{:?}", now.tags);
    assert_eq!(model::store::current_verdict(&fx.store, "tag"), model::store::CurrentVerdict::Note);
}

/// A retest never demotes on an A4 failure: it needs the agent, and prints
/// the call that fixes it.
#[test]
fn a_retest_never_demotes_on_a4() {
    let mut fx = Fx::new();
    let item = rule("disk", "Never repartition the data disk.", vec![cmd("diskpart")], forbidden(&["zqxj-never-typed"]), None);
    fx.legacy(&item);
    match fx.retest("disk").outcome {
        Maintenance::NeedsAgent(why) => assert!(why.starts_with("A4: ") && why.contains("revise the text to name it"), "{why}"),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------- the real calls, M8

/// DR M8: the replay counts only the calls the anchor reaches, and the
/// whole-hit replay changes the receipt only - the stored item is the same
/// with and without real calls in the log.
#[test]
fn the_replay_counts_reached_calls_and_changes_only_the_text() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let quiet = fx.write(&item);
    fx.served(S2, "git push --force origin main");
    fx.served(S2, "echo git push --force");
    fx.served(S2, "ls -la");
    let loud = fx.write(&item);
    assert!(receipt(&loud).contains("reaches 1 whole real call(s) in the log; would refuse 1"), "{}", receipt(&loud));
    assert!(!receipt(&loud).contains("unknown"), "no call was cut: {}", receipt(&loud));
    assert!(receipt(&quiet).contains("reaches 0 whole real call(s)"), "{}", receipt(&quiet));
    assert_eq!(quiet.outcome, loud.outcome);
    assert_eq!(stored_item(&item, &quiet), stored_item(&item, &loud));
}

/// A call of a few hundred characters is not cut at 120
/// and so never tried; it is now recorded whole and counted.
#[test]
fn a_long_call_is_tried_whole() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.served(S2, &format!("git push origin {} --force", "x".repeat(200)));
    let loud = fx.write(&item);
    assert!(receipt(&loud).contains("reaches 1 whole real call(s) in the log; would refuse 1"), "{}", receipt(&loud));
}

/// Field test 5 (D2): "reaches 2 real calls (16 more cut)... would refuse 0"
/// read as a safe tooth while the cut calls could well be refused. Calls the
/// log recorded cut are named as NOT TRIED, never folded into a zero.
#[test]
fn calls_the_log_cut_are_reported_as_not_tried_never_as_safe() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.served(S2, "git push origin main");
    // Two calls an older build recorded cut at exactly 120 characters.
    for (i, session) in [S1, S2].iter().enumerate() {
        let old: String = format!("git push origin feature-{i} {}", "z".repeat(200)).chars().take(120).collect();
        let body = serde_json::json!({"served_at": "2026-09-28T00:00:00Z", "trigger": old}).to_string();
        fx.store.append_event(session, session, "hook", EventKind::ItemServed, "any", None, &body).unwrap();
    }
    let trial = fx.write(&item);
    let text = receipt(&trial);
    assert!(text.contains("reaches 1 whole real call(s) in the log; would refuse 0"), "{text}");
    assert!(text.contains("unknown: 2 of 3 reached call(s) not tried"), "{text}");
}

#[test]
fn a_cut_call_that_carries_the_literal_counts_toward_the_majority() {
    let mut r = Replay {
        reached: 1,
        cut: 5,
        refused_cut: (0..5).map(|i| format!("git push --force {i}")).collect(),
        ..Default::default()
    };
    assert!(r.majority(), "5 of the 6 calls that could be judged carry the literal");
    r.refused_cut.truncate(2);
    assert!(!r.majority(), "2 of 3 judged calls is under the 5-call floor");
}

/// DR M8: an inner trigger that occurs in reached calls but that the matcher
/// never finds there is named - end it with * for a family of names.
#[test]
fn a_blind_inner_trigger_is_named() {
    let mut fx = Fx::new();
    fx.served(S2, "mkdir /c/tmp/thor-probe-eval");
    let item = rule(
        "mk",
        "A mkdir under /thor must carry -p.",
        vec![cmd("mkdir")],
        Some(Check::Requires { when: "/thor".to_string(), required: vec!["-p".to_string()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(
        receipt(&t).contains("the trigger is blind to how it is really typed: it occurs in 1 reached call(s) and the matcher finds it in 0"),
        "{}",
        receipt(&t)
    );
}
