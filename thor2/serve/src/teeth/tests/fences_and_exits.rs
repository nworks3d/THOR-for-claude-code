//! Tests of the fences around the trial and the exits the wiring exposed.

use super::*;

// ------------------------------------------------- the fences around it

/// The trial and the legacy proof never call a guard arm directly: every
/// attempt goes through `guard_verdict`, the hook's own pipeline.
#[test]
fn prove_and_teeth_never_call_a_guard_arm_directly() {
    let offenders = |text: &str| -> bool {
        let code = text.split("#[cfg(test)]").next().unwrap_or(text);
        code.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| l.contains("absent_guard::find_"))
    };
    let sources = [
        ("prove.rs", include_str!("../../prove.rs")),
        ("prove/reality.rs", include_str!("../../prove/reality.rs")),
        ("prove/proof.rs", include_str!("../../prove/proof.rs")),
        ("prove/teeth_box.rs", include_str!("../../prove/teeth_box.rs")),
        ("teeth.rs", include_str!("../../teeth.rs")),
        ("teeth/at_write.rs", include_str!("../at_write.rs")),
        ("teeth/derivation.rs", include_str!("../derivation.rs")),
        ("teeth/fixture.rs", include_str!("../fixture.rs")),
        ("teeth/forms.rs", include_str!("../forms.rs")),
        ("teeth/matcher.rs", include_str!("../matcher.rs")),
        ("teeth/outcome.rs", include_str!("../outcome.rs")),
        ("teeth/pipeline.rs", include_str!("../pipeline.rs")),
        ("teeth/replay.rs", include_str!("../replay.rs")),
        ("teeth/retest.rs", include_str!("../retest.rs")),
        ("teeth/work.rs", include_str!("../work.rs")),
        ("teeth/work_decide.rs", include_str!("../work_decide.rs")),
        ("teeth/work_forcing.rs", include_str!("../work_forcing.rs")),
        ("teeth/work_steps.rs", include_str!("../work_steps.rs")),
    ];
    for (name, text) in sources {
        assert!(!offenders(text), "{name} calls an absent_guard::find_* arm directly");
    }
    // Red: the same scan finds one.
    assert!(offenders("fn f() { absent_guard::find_command_violation(&a, b, None); }"));
    assert!(!offenders("fn f() {}\n#[cfg(test)]\nmod t { fn g() { absent_guard::find_violation(); } }"));
    assert!(!offenders("/// see `absent_guard::find_violation`\nfn f() {}"), "a doc comment naming one is no call");
}

/// Every refusal and needs-the-agent answer of this module carries the words
/// its row of `REFUSAL_TABLE` names (G1): each one is produced here and
/// checked, and a code with no row fails.
#[test]
fn every_refusal_and_needs_agent_text_is_in_the_refusal_table() {
    let row = |code: &str| REFUSAL_TABLE.iter().find(|(c, _)| *c == code).map(|(_, w)| *w).unwrap_or_else(|| panic!("no row for {code}"));
    let mut fx = Fx::new();
    let mut seen: Vec<String> = Vec::new();
    let mut check = |code: &str, text: &str| {
        assert!(text.contains(row(code)), "{code}: '{}' missing from: {text}", row(code));
        seen.push(code.to_string());
    };

    let gamma = fx.checkout("gamma", &[("README.md", "x\n")], true);
    let g = rule("g", "Keep the `x` in README.md.", vec![path("README.md")], contains("README.md", "x"), Some("gamma"));
    let (c, m) = refusal(&fx.run(&g, None, &session_in("gamma", Some(&gamma), S1), &Disputes::default()));
    check(c.as_str(), &m);
    let (c, m) = refusal(&fx.write(&rule("a4", "Never repartition the disk.", vec![cmd("diskpart")], forbidden(&["zq-x"]), None)));
    check(c.as_str(), &m);
    let beta = fx.checkout("beta", &[("NOTES.md", "intro\n")], true);
    fx.register("beta", &beta);
    let (c, m) = refusal(&fx.write(&rule("fn", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"))));
    check(c.as_str(), &m);
    let (c, m) = refusal(&fx.write(&rule("fo", "Never run `git push --force` on main.", vec![cmd("git push")], None, None)));
    check(c.as_str(), &m);
    for n in 0..6 {
        fx.served(S2, &format!("git grep -n p{n} src"));
    }
    let (c, m) = refusal(&fx.write(&rule("mj", "Never run `git grep` here.", vec![cmd("git grep")], forbidden(&["git grep"]), None)));
    check(c.as_str(), &m);

    // Needs the agent, at a retest.
    let needs = |fx: &mut Fx, item: &Item| -> String {
        fx.legacy(item);
        match fx.retest(&item.id).outcome {
            Maintenance::NeedsAgent(why) => why,
            other => panic!("{other:?}"),
        }
    };
    let m = needs(&mut fx, &rule("na4", "Never repartition the disk.", vec![cmd("diskpart")], forbidden(&["zq-y"]), None));
    check("needs_agent:a4", &m);
    let m = needs(&mut fx, &rule("nfo", "Never run `git push --force` on main.", vec![cmd("git push")], None, None));
    check("needs_agent:forcing", &m);
    let m = needs(&mut fx, &rule("nmj", "Never run `git grep` there.", vec![cmd("git grep")], forbidden(&["git grep"]), None));
    check("needs_agent:majority", &m);
    fs::write(beta.join("NOTES.md"), "intro\nkeep this line\n").unwrap();
    git(&beta, &["commit", "-q", "-am", "line"]);
    let m = needs(&mut fx, &rule("nnr", "NOTES.md keeps `keep this line`.", vec![cmd("make release")], contains("NOTES.md", "keep this line"), Some("beta")));
    check("needs_agent:no_reach", &m);
    let m = needs(&mut fx, &rule("nfn", "NOTES.md keeps `gone line`.", vec![path("NOTES.md")], contains("NOTES.md", "gone line"), Some("beta")));
    check("needs_agent:false_now", &m);
    // A rule with no project and a file check is THOR's blocker at a retest
    // Never the agent's: it has no row here.
    let global = rule("ngl", "Keep `x` in README.md.", vec![path("README.md")], contains("README.md", "x"), None);
    fx.legacy(&global);
    assert!(matches!(fx.retest("ngl").outcome, Maintenance::Blocked(ref b) if b.is_global_rules()));
    let mut light = rule("ncr", "Never run `npm publish --force` here.", vec![cmd("npm publish")], forbidden(&["--force"]), None);
    light.severity = None;
    fx.legacy(&light);
    for n in 0..4 {
        fx.legacy(&rule(&format!("h{n}"), &format!("Heavy {n}."), vec![cmd("npm publish")], None, None));
    }
    let r = fx.retest("ncr");
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::NeedsAgent(why)) => check("needs_agent:crowded", &why),
        other => panic!("{other:?}"),
    }
    // A full place a rule's check needs as its anchor is the agent's to clear
    // The line names every occupant, the exits and the binding.
    for n in 0..4 {
        let mut sitting = rule(&format!("np{n}"), &format!("NOTES.md fact {n}."), vec![path("NOTES.md")], None, Some("beta"));
        sitting.severity = None;
        fx.legacy(&sitting);
    }
    let m = needs(&mut fx, &rule("nfp", "NOTES.md keeps `keep this line` for deploys.", vec![cmd("make deploy")], contains("NOTES.md", "keep this line"), Some("beta")));
    check("needs_agent:full_place", &m);

    for (code, _) in REFUSAL_TABLE {
        assert!(seen.iter().any(|s| s == code), "the table row {code} was never produced here");
    }
    for code in [RefuseCode::Untryable, RefuseCode::A4, RefuseCode::FalseNow, RefuseCode::Forcing, RefuseCode::Majority] {
        assert!(REFUSAL_TABLE.iter().any(|(c, _)| *c == code.as_str()), "{code:?} has no row");
    }
}

/// A rule with no project whose `path_exists` check names an ABSOLUTE path
/// needs no working copy: a retest tries it directly instead of holding it
/// in the global open point; a relative path on such a rule stays blocked.
#[test]
fn an_absolute_path_check_on_a_rule_with_no_project_is_tried_directly() {
    let mut fx = Fx::new();
    let dir = tempfile::tempdir().unwrap();
    let there = dir.path().join("settings.json");
    fs::write(&there, "{}").unwrap();
    let shown = there.display().to_string();
    let absolute = rule(
        "abs-global",
        &format!("The file {shown} exists on every machine."),
        vec![path(&shown)],
        Some(Check::PathExists { path: shown.clone() }),
        None,
    );
    fx.legacy(&absolute);
    assert!(
        !matches!(fx.retest("abs-global").outcome, Maintenance::Blocked(ref b) if b.is_global_rules()),
        "an absolute path needs no working copy"
    );
    let relative = rule("rel-global", "Keep README.md around.", vec![path("README.md")], Some(Check::PathExists { path: "README.md".to_string() }), None);
    fx.legacy(&relative);
    assert!(matches!(fx.retest("rel-global").outcome, Maintenance::Blocked(ref b) if b.is_global_rules()));
}

// --------------------------------------------- exits the wiring exposed

/// A reason tag on the rule must never keep a tooth built from its own text
/// from forcing: the rule with the tooth AND the reason would be refused by
/// the gate (a check and "nothing can catch this" together), so an earlier
/// build judged the tooth blocked and stored the rule as a note - tagging a
/// reason was a way past the trial. The tooth is judged without the reason
/// now, and forces.
#[test]
fn a_reason_tag_never_keeps_a_derived_tooth_from_forcing() {
    let fx = Fx::new();
    let mut item = rule("reasoned", "Never force-push: `git push --force` rewrites shared history.", vec![cmd("git push")], None, None);
    item.tags = vec![no_literal("git push")];
    let t = fx.write(&item);
    let (code, message) = refusal(&t);
    assert_eq!(code, RefuseCode::Forcing, "{message}");
    assert!(message.contains("forbidden '--force' on 'git push'"), "{message}");
    assert!(message.contains("A no-literal reason no longer stands in for a tooth that works."), "{message}");
    // Green: the same rule without the reason forces too, and does not
    // claim a reason it never carried.
    item.tags = vec![];
    let (_, message) = refusal(&fx.write(&item));
    assert!(!message.contains("no-literal"), "{message}");
}

/// The note label of the head a retest tries must never keep a derived tooth
/// from forcing either: an old note whose text now composes a biting tooth
/// needs the agent, it never stays a note.
#[test]
fn a_note_label_never_keeps_a_derived_tooth_from_forcing_at_a_retest() {
    let mut fx = Fx::new();
    let mut noted = rule("old-note", "Never force-push: `git push --force` rewrites shared history.", vec![cmd("git push")], None, None);
    noted.tags = vec![model::store::TEETH_NOTE_TAG.to_string()];
    fx.legacy(&noted);
    let r = fx.retest("old-note");
    assert!(matches!(&r.outcome, Maintenance::NeedsAgent(fix) if fix.contains("forbidden '--force' on 'git push'")), "{:?}", r.outcome);
    assert!(r.write.is_none(), "nothing written for it");
}

/// A tooth built from a span that starts with a command the rule is NOT
/// bound to (derive (b)) is tried, described and hung on THAT command -
/// never on the first command anchor the rule happens to list.
#[test]
fn a_derived_tooth_for_another_command_is_tried_on_that_command() {
    let fx = Fx::new();
    let item = rule(
        "bundle",
        "Prove a bundle with `git clone --mirror` plus fsck.",
        vec![cmd("git bundle")],
        None,
        None,
    );
    let (_, message) = refusal(&fx.write(&item));
    assert!(message.contains("forbidden '--mirror' on 'git clone' refuses 'git clone --mirror'"), "{message}");
    assert!(message.contains("and bind it to the command 'git clone'"), "{message}");
    assert!(!message.contains("'git bundle --mirror'"), "never tried on the other anchor: {message}");
}

/// A forcing refusal names the writer's own check first when it was dropped
/// on the way (it refused a clean form), so the writer is never left
/// guessing why the check they sent is not the one discussed.
#[test]
fn a_forcing_refusal_names_the_writers_dropped_check_first() {
    let fx = Fx::new();
    let item = rule(
        "tags",
        "Tag every release annotated: `git tag -a v1 -m msg`.",
        vec![cmd("git tag")],
        Some(Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string()], exempt: Vec::new() }),
        None,
    );
    let (code, message) = refusal(&fx.write(&item));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(
        message.starts_with("Your check (requires '-a' after 'git tag' on 'git tag') was not stored: it refuses 'git tag'"),
        "{message}"
    );
}

/// The "hang it" advice names a requires check the way the remember/revise
/// door takes it: check_literals with the trigger first, never a check_path
/// (the door refuses a check_path on requires, so that advice was a dead end).
#[test]
fn hang_it_names_a_requires_check_the_way_the_door_takes_it() {
    let check = Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string(), "-s".to_string()], exempt: Vec::new() };
    assert_eq!(hang_it(&check), "check_kind requires, check_literals ['git tag', '-a', '-s']");
}

/// A tooth that real calls stop from forcing says so in ONE receipt line,
/// with the count of the rest, while the record keeps every call: on a copy
/// of a real store one rule got a line per ordinary push in the log.
#[test]
fn a_tooth_stopped_by_many_real_calls_says_so_in_one_line() {
    let mut fx = Fx::new();
    for n in 0..5 {
        fx.served(S2, &format!("git status -sb --branch-{n}"));
    }
    // One call without '-sb' stops the requires polarity, as in G7b.3.
    fx.served(S2, "git status --short");
    let item = rule("st-many", "Check with `git status -sb` first.", vec![cmd("git status")], None, None);
    let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
    let r = receipt(&t);
    let lines: Vec<&str> = r.lines().filter(|l| l.starts_with("forbidden '-sb' on 'git status' does not force")).collect();
    assert_eq!(lines.len(), 1, "{r}");
    assert!(lines[0].ends_with(", and 4 more real call(s) like it"), "{r}");
    assert!(matches!(t.outcome, Outcome::Note { by_dispute: false, .. }), "{:?}
{r}", t.outcome);
    let stopped = &t.record.as_ref().unwrap().fields().corpus.stopped_forcing;
    assert_eq!(stopped.iter().filter(|s| s.call.starts_with("git status -sb")).count(), 5, "the record keeps every call: {stopped:?}");
}
