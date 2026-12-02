//! Tests of a check that bites, one that does not, and a rule with nothing to build a check from.

use super::*;

// ------------------------------------------------------------ (5) it bites

/// G7b.1 (K18): NOTES.md = 'keep me\nsecond line keep me\nplain line',
/// committed, rule bound to NOTES.md: proven, and the receipt names every
/// form - the minus-a-line form removes line 3, the one unrelated line.
#[test]
fn g7b_1_a_committed_contains_check_is_a_proven_rule() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\nsecond line keep me\nplain line")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: true }, "{}", receipt(&t));
    let r = receipt(&t);
    assert!(r.starts_with("teeth: proven guard - NOTES.md in the working copy registered for beta"), "{r}");
    assert!(
        r.contains(
            "holds it; tried an Edit removing 'keep me' (refused), the file as it stands (let through), an Edit keeping \
             'keep me' (let through), the file without line 3 (let through)"
        ),
        "{r}"
    );
    let f = t.record.as_ref().unwrap().fields();
    assert!(matches!(f.evidence.as_slice(), [model::store::TrialEvidence::InHead { .. }]), "{:?}", f.evidence);
    assert!(!f.uncommitted && f.file_blob.is_some() && f.root.is_some() && f.head_commit.is_some());
}

/// A contains check whose rule is not about that file's content is
/// wired, never proven: the removal of the literal is refused, but that only
/// shows the tooth bites, not that the literal guards the hazard the rule
/// names (here a click in a web UI, which no file shows).
#[test]
fn s33_a_contains_check_on_a_file_the_rule_never_names_is_not_proven() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("deploy.sh", "restart alpha-sidecar
plain line
")], true);
    fx.register("beta", &beta);
    let mut item = rule(
        "ui",
        "Never update alpha-sidecar through the web UI; only the restart trigger may touch it.",
        vec![path("deploy.sh")],
        contains("deploy.sh", "alpha-sidecar"),
        Some("beta"),
    );
    item.falsifier = Some("alpha-sidecar gets updated through the web UI instead of the restart trigger.".to_string());
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    let r = receipt(&t);
    assert!(r.starts_with("teeth: wired, not proven"), "{r}");
    assert!(r.contains("never names deploy.sh"), "{r}");
    let f = t.record.as_ref().unwrap().fields();
    assert!(f.evidence.is_empty(), "{:?}", f.evidence);
}

/// The same check is proven when the rule's text names the file.
#[test]
fn s33_a_contains_check_on_a_file_the_falsifier_names_is_proven() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("deploy.sh", "restart alpha-sidecar
plain line
")], true);
    fx.register("beta", &beta);
    let mut item = rule("ui2", "The restart branch must keep alpha-sidecar.", vec![path("deploy.sh")], contains("deploy.sh", "alpha-sidecar"), Some("beta"));
    item.falsifier = Some("deploy.sh restarts without alpha-sidecar.".to_string());
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: true }, "{}", receipt(&t));
}

/// R7b.3 (Z2 b): the literal twice in the file - the forbidden attempt
/// removes both and is refused (a first-occurrence-only edit leaves one and
/// would judge a working tooth toothless).
#[test]
fn r7b_3_the_forbidden_edit_removes_every_occurrence() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\nkeep me\nplain line\n")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{}", receipt(&t));
    let attempts = &t.record.as_ref().unwrap().fields().attempts;
    let removing = attempts.iter().find(|a| a.form.contains("an Edit removing 'keep me'")).unwrap();
    assert_eq!(removing.outcome, AttemptOutcome::Refused);
}

/// R7b.4 and G7b.2 (K9): the literal only in the working tree - a rule,
/// wired, `uncommitted`, never proven; after the commit, proven.
#[test]
fn r7b_4_and_g7b_2_an_uncommitted_literal_is_wired_until_committed() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "intro only\n")], true);
    fx.register("beta", &beta);
    fs::write(beta.join("NOTES.md"), "intro only\nkeep me\n").unwrap();
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    assert!(t.record.as_ref().unwrap().fields().uncommitted);
    git(&beta, &["commit", "-q", "-am", "keep me"]);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: true }, "{}", receipt(&t));
    assert!(!t.record.as_ref().unwrap().fields().uncommitted);
}

/// R7b.10 (F17): a literal spanning lines 1 and 2 of a four-line file: the
/// minus-a-line clean form removes line 3, never 1 or 2, and the verdict is
/// a rule.
#[test]
fn r7b_10_a_multi_line_literal_keeps_every_line_it_spans() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "line one\nline two\nline three\nline four\n")], true);
    fx.register("beta", &beta);
    let item = rule("ml", "NOTES.md keeps 'line one\nline two' together.", vec![path("NOTES.md")], contains("NOTES.md", "line one\nline two"), Some("beta"));
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("the file without line 3 (let through)"), "{}", receipt(&t));
    assert_eq!(minus_unrelated_line("line one\nline two\nline three\nline four\n", "line one\nline two").map(|x| x.1), Some(3));
    assert_eq!(minus_unrelated_line("a keep\nb keep\n", "keep"), None, "every line overlaps: no such form");
}

/// R7b.11 (FB 5, K8(d)): a ban on 'git grep' that refuses all six real calls
/// it reaches is refused, listing them and both ways on; naming one of them
/// in accept_refusing keeps it a rule; a made-up entry is refused.
#[test]
fn r7b_11_a_check_refusing_most_real_calls_needs_the_agent() {
    let mut fx = Fx::new();
    for n in 0..6 {
        fx.served(S2, &format!("git grep -n pattern-{n} src"));
    }
    let item = rule("gg", "Never run `git grep` here; use rg.", vec![cmd("git grep")], forbidden(&["git grep"]), None);
    let (code, message) = refusal(&fx.write(&item));
    assert_eq!(code, RefuseCode::Majority);
    assert!(message.contains("would refuse 6 of the 6 real calls"), "{message}");
    assert_eq!(message.matches("git grep -n pattern-").count(), 5, "five calls are shown: {message}");
    assert!(message.contains("and 1 more"), "{message}");
    assert!(message.contains("narrow the check") && message.contains("accept_refusing"), "{message}");

    let accept = Disputes { accept_refusing: vec!["git grep -n pattern-3 src".to_string()], ..Default::default() };
    let t = fx.run(&item, None, &SessionCtx::default(), &accept);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}", t.outcome);
    assert_eq!(t.record.as_ref().unwrap().fields().accept_refusing, vec!["git grep -n pattern-3 src".to_string()]);

    let made_up = Disputes { accept_refusing: vec!["git grep made-up".to_string()], ..Default::default() };
    let (code, message) = refusal(&fx.run(&item, None, &SessionCtx::default(), &made_up));
    assert_eq!(code, RefuseCode::Majority);
    assert!(message.contains("'git grep made-up', which is not one of the listed calls"), "{message}");
}

// ------------------------------------------------ (6) it does not bite

/// R7b.1 (Z2 a): a contains check bound Always never reaches a write: a
/// note, and the receipt says to bind it to the file.
#[test]
fn r7b_1_a_contains_check_bound_always_is_a_note() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\n")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps keep me, always.", vec![Binding::Always], contains("NOTES.md", "keep me"), Some("beta"));
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Note { pending: None, by_dispute: false }, "{}", receipt(&t));
    assert!(t.check.is_none());
    assert!(
        receipt(&t).contains("a contains check guards writes to NOTES.md only for a rule that carries a file or folder anchor"),
        "{}",
        receipt(&t)
    );
}

/// R7b.2 (PR, at a retest): a contains check bound to a command never reaches
/// a write to NOTES.md: the retest needs the agent and names the binding -
/// never a quiet note.
#[test]
fn r7b_2_a_retest_names_the_binding_a_file_check_lacks() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep this line\n")], true);
    fx.register("beta", &beta);
    let item = rule("c-cmd", "NOTES.md keeps `keep this line`.", vec![cmd("make release")], contains("NOTES.md", "keep this line"), Some("beta"));
    fx.legacy(&item);
    let r = fx.retest("c-cmd");
    match &r.outcome {
        Maintenance::NeedsAgent(why) => {
            assert!(why.contains("an Edit removing 'keep this line' -> let through"), "{why}");
            assert!(why.contains("this rule's bindings never reach a write to NOTES.md") && why.contains("bind it to path:NOTES.md"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    assert!(r.write.is_none());
}

/// K8(b): a requires check that refuses the listing forms of its anchor
/// (`git tag`, `git tag -l`) is not stored; whole hits in the log are
/// listed and never drop a check; a majority asks and never demotes
/// (R7b.11 above).
#[test]
fn listing_forms_drop_a_check_and_whole_hits_never_do() {
    let mut fx = Fx::new();
    let item = rule(
        "tag",
        "Tag every release annotated with -a.",
        vec![cmd("git tag")],
        Some(Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Note { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let r = receipt(&t);
    assert!(r.contains("your check (requires '-a' after 'git tag' on 'git tag') was not stored") && r.contains("'git tag -l'"), "{r}");
    assert!(t.record.as_ref().unwrap().fields().clean_failed.contains(&"git tag --list".to_string()));

    fx.served(S2, "git push --force origin main");
    fx.served(S2, "git push origin main");
    let push = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let t = fx.write(&push);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "a whole hit never drops a check: {}", receipt(&t));
    assert!(receipt(&t).contains("would refuse 1, e.g. 'git push --force origin main'"), "{}", receipt(&t));
}

/// Field test 14, C6: the trial of a requires check also tries multi-statement
/// PowerShell calls - the shape of the measured false block (a path ending in
/// the anchor assigned, then another command) - so a trial can no longer call
/// a check proven that the hook refuses for the wrong statement.
#[test]
fn a_requires_trial_tries_multi_statement_powershell_calls() {
    let fx = Fx::new();
    let item = rule(
        "install-db",
        "install.exe needs --db, or it picks an empty store.",
        vec![cmd("install.exe")],
        Some(Check::Requires { when: "install.exe".to_string(), required: vec!["--db".to_string()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let attempts = &t.record.as_ref().unwrap().fields().attempts;
    let tried = |needle: &str, outcome: AttemptOutcome| attempts.iter().any(|a| a.form.contains(needle) && a.outcome == outcome);
    assert!(tried("PowerShell: Get-Date; install.exe", AttemptOutcome::Refused), "{attempts:?}");
    assert!(tried("PowerShell: $x=1; install.exe", AttemptOutcome::Refused), "{attempts:?}");
    assert!(tried("PowerShell: Get-Date; install.exe --db", AttemptOutcome::LetThrough), "{attempts:?}");
    assert!(tried("PowerShell: $x='C:\\tools\\install.exe'; Get-Item $x", AttemptOutcome::LetThrough), "{attempts:?}");
}

// ------------------------------------------------------ (7) nothing at all

/// Outcome (7): no check and nothing in the text to build one from - a
/// note, and the record says derivation ran.
#[test]
fn a_checkless_rule_with_nothing_to_build_from_is_a_note_after_derive_ran() {
    let fx = Fx::new();
    let item = rule("subj", "Keep commit subjects under 60 characters.", vec![Binding::Moment(intent::Action::Commit)], None, None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Note { pending: None, by_dispute: false });
    assert!(receipt(&t).contains("nothing in the text or anchors to build a tooth from"), "{}", receipt(&t));
    let attempts = &t.record.as_ref().unwrap().fields().attempts;
    assert!(attempts.iter().any(|a| a.via == "derive"), "the record must say derive ran: {attempts:?}");
}
