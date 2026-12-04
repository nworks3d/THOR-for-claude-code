//! Tests of old contains stock, a kept check, the scope of the trial and the reason a check does not bite.

use super::*;

// ------------------------------------------ old contains stock

/// Beta's checkout holding `notes` as NOTES.md, committed and registered.
fn beta_with(fx: &mut Fx, notes: &str) -> PathBuf {
    let beta = fx.checkout("beta", &[("NOTES.md", notes)], true);
    fx.register("beta", &beta);
    beta
}

/// An old rule of beta whose contains check keeps 'keep me' in NOTES.md
/// while its text never names it - written raw, the way an older build wrote
/// it, so it has no verdict yet.
fn old_contains(fx: &mut Fx, id: &str) -> Item {
    let item = rule(id, "NOTES.md keeps its opening line.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    fx.legacy(&item);
    item
}

fn mark_of(r: &Retest) -> Option<model::store::OldContainsStock> {
    r.write.as_ref().and_then(|(_, record)| record.fields().a4_old_stock.clone())
}

/// Green: an OLD contains check that bites both ways in the working copy
/// registered for its project is a rule although its text does not name the
/// literal; the receipt and the record carry the fragment it guards, the first
/// apply records the A4 cutoff, and `history` shows the fragment.
#[test]
fn an_old_contains_check_that_bites_is_a_rule_showing_the_fragment_it_guards() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    old_contains(&mut fx, "old");
    let r = fx.retest("old");
    assert!(matches!(r.outcome, Maintenance::Rule { proven: true, .. }), "{:?}\n{:?}", r.outcome, r.lines);
    let lines = r.lines.join("\n");
    assert!(
        lines.contains("old contains check (Q24): counted as a tooth although the text does not name its literal - it guards 'keep me' in NOTES.md (its check was set at log seq"),
        "{lines}"
    );
    let mark = mark_of(&r).expect("the record carries the fragment");
    assert_eq!((mark.literal.as_str(), mark.path.as_str()), ("keep me", "NOTES.md"));
    assert_eq!(model::store::a4_cutoff(&fx.store), None, "a retest alone writes nothing");
    assert!(lines.contains(&format!("the A4 cutoff is not recorded yet: --apply records log seq {} as the cutoff", mark.cutoff)), "{lines}");

    apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert_eq!(model::store::a4_cutoff(&fx.store), Some(mark.cutoff), "the first old-stock verdict records the cutoff it was judged by");
    assert_eq!(model::store::current_verdict(&fx.store, "old"), model::store::CurrentVerdict::RuleProven);
    assert!(!model::store::settlement(&fx.store, "old", None).is_owed());
    let log = model::store::history(&fx.store, "old").unwrap();
    assert_eq!(log.last().unwrap().a4_old_stock.as_ref(), Some(&mark));
    assert_eq!(model::store::show(&fx.store, "old").unwrap().tags, vec![model::store::TEETH_PROVEN_TAG.to_string()]);
}

/// Red: an old contains check whose literal is no longer in its file is
/// not a tooth - A4 answers exactly as before, with one line saying why.
#[test]
fn an_old_contains_check_whose_literal_left_its_file_is_not_a_tooth() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "plain line only\n");
    old_contains(&mut fx, "old");
    let r = fx.retest("old");
    match &r.outcome {
        Maintenance::NeedsAgent(why) => assert!(why.starts_with("A4:") && why.contains("'keep me'"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(r.write.is_none(), "nothing to write");
    assert!(
        r.lines.iter().any(|l| l.contains("not counted as a tooth despite A4 - NOTES.md does not contain 'keep me'")),
        "{:?}",
        r.lines
    );
}

/// Red: A4 stays in force for every NEW write, contains included, and
/// for every write that sets or changes the check of an old rule.
#[test]
fn a_new_or_changed_contains_check_whose_literal_the_text_does_not_name_is_refused() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    let fresh = rule("fresh", "NOTES.md keeps its opening line.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let (code, message) = refusal(&fx.write(&fresh));
    assert_eq!(code, RefuseCode::A4);
    assert!(message.contains("'keep me' is not named anywhere in the rule's own text"), "{message}");

    let old = old_contains(&mut fx, "old");
    let r = fx.retest("old");
    apply(&mut fx.store, &r, retest_actor()).unwrap();
    let mut changed = old.clone();
    changed.check = contains("NOTES.md", "plain line");
    let (code, _) = refusal(&fx.run(&changed, Some(&old), &SessionCtx::default(), &Disputes::default()));
    assert_eq!(code, RefuseCode::A4, "an exempted rule's new check meets A4 like any other");
}

/// Red: a revise of the text, or of the anchors, ends the exemption for
/// good - the write lands undecided, and the next retest needs the
/// agent for A4 instead of counting the old check again.
#[test]
fn a_revise_of_the_text_or_the_anchors_ends_the_exemption() {
    for change in ["text", "anchors"] {
        let mut fx = Fx::new();
        beta_with(&mut fx, "keep me\nplain line\n");
        old_contains(&mut fx, "old");
        let r = fx.retest("old");
        apply(&mut fx.store, &r, retest_actor()).unwrap();
        let before = model::store::show(&fx.store, "old").unwrap();
        let mut revised = before.clone();
        match change {
            "text" => revised.text = "NOTES.md keeps its first line, always.".to_string(),
            _ => revised.bindings.push(Binding::Always),
        }
        let t = fx.run(&revised, Some(&before), &SessionCtx::default(), &Disputes::default());
        assert!(matches!(&t.outcome, Outcome::Undecided { why } if why.starts_with("A4: 'keep me'")), "{change}: {:?}", t.outcome);
        assert!(t.record.as_ref().unwrap().fields().a4_old_stock.is_none(), "{change}: a write never carries the mark");
        let stored = stored_item(&revised, &t).unwrap();
        // As the write tool does: THOR's own label is the trial's to drop.
        let mut gate_existing = before.clone();
        gate_existing.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
        model::store::revise_tried_scoped(&mut fx.store, "s", "l", "mcp", &gate_existing, &stored, &before, None, None, t.record.as_ref(), None, None)
            .unwrap();
        assert!(
            matches!(model::store::current_verdict(&fx.store, "old"), model::store::CurrentVerdict::Undecided { why } if why.starts_with("A4:")),
            "{change}"
        );
        let again = fx.retest("old");
        assert!(matches!(&again.outcome, Maintenance::NeedsAgent(why) if why.starts_with("A4:")), "{change}: {:?}", again.outcome);
        assert!(mark_of(&again).is_none() && !again.lines.iter().any(|l| l.contains("(Q24)")), "{change}: {:?}", again.lines);
    }
}

/// The exemption is granted by a retest only - a write that changes
/// nothing about the check, text or anchors (here the severity) lands
/// undecided, exactly as before, and never carries the mark.
#[test]
fn the_exemption_is_never_granted_at_a_write() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    let old = old_contains(&mut fx, "old");
    let mut lighter = old.clone();
    lighter.severity = Some(Severity::Costly);
    let t = fx.run(&lighter, Some(&old), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(&t.outcome, Outcome::Undecided { why } if why.starts_with("A4: 'keep me'")), "{:?}", t.outcome);
    assert!(t.record.as_ref().unwrap().fields().a4_old_stock.is_none());
}

/// No other check kind is exempt - an old forbidden or absent check
/// whose literal the text does not name needs the agent for A4, however well
/// it bites.
#[test]
fn no_other_check_kind_is_exempt() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    let forbidden_old = rule("f-old", "Never push a mirror of this repository.", vec![cmd("git push")], forbidden(&["--mirr0r-zz"]), Some("beta"));
    fx.legacy(&forbidden_old);
    let absent_old = rule(
        "a-old",
        "NOTES.md stays free of a stray marker.",
        vec![path("NOTES.md")],
        Some(Check::Absent { path: "NOTES.md".to_string(), literal: "drop me".to_string() }),
        Some("beta"),
    );
    fx.legacy(&absent_old);
    for id in ["f-old", "a-old"] {
        let r = fx.retest(id);
        assert!(matches!(&r.outcome, Maintenance::NeedsAgent(why) if why.starts_with("A4:")), "{id}: {:?}", r.outcome);
        assert!(mark_of(&r).is_none(), "{id}");
    }
}

/// `apply` writes an old-stock verdict only against the cutoff it was
/// judged by - one recorded in between (another run) sends it back to retest.
#[test]
fn apply_refuses_when_the_cutoff_was_recorded_in_between() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    old_contains(&mut fx, "old");
    let r = fx.retest("old");
    let judged = mark_of(&r).unwrap().cutoff;
    fx.legacy(&plain(&["unrelated"]));
    let later = model::store::prospective_a4_cutoff(&fx.store).unwrap();
    assert!(later > judged);
    model::store::record_a4_cutoff(&mut fx.store, retest_actor(), later).unwrap();
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::Moved(why)) => assert!(why.contains("run retest again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "nothing written");
}

// A text revise keeps a true check

/// The setup: a true contains check on a rule
/// bound to a command, which never reaches a write to NOTES.md, with a text
/// that does not name the literal - and the rewording the evaluation asked
/// for, naming it.
fn unreached_contains(fx: &mut Fx) -> (Item, Item) {
    let beta = fx.checkout("beta", &[("NOTES.md", "keep this line\n")], true);
    fx.register("beta", &beta);
    let before = rule("c-kept", "NOTES.md must keep its first line.", vec![cmd("make release")], contains("NOTES.md", "keep this line"), Some("beta"));
    fx.legacy(&before);
    let mut reworded = before.clone();
    reworded.text = "NOTES.md must keep `keep this line` as its first line.".to_string();
    (before, reworded)
}

/// Rewording a rule to name its check's literal must not clear its TRUE check
/// when its bindings never reach a write to the file. A text-only revise keeps
/// the check: undecided, with the rebind named as a step of its own - and the
/// store reads it back as owed, not as a note.
#[test]
fn a_text_revise_keeps_a_true_check_its_bindings_never_reach() {
    let mut fx = Fx::new();
    let (before, reworded) = unreached_contains(&mut fx);
    let t = fx.run(&reworded, Some(&before), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Undecided { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert_eq!(t.check, before.check, "a text revise never clears the check: {}", receipt(&t));
    let said = receipt(&t);
    assert!(said.contains("is kept") && said.contains("never reach a write to NOTES.md"), "{said}");
    assert!(said.contains("The rebind is a step of its own") && said.contains("\"value\": \"NOTES.md\""), "{said}");
    let stored = stored_item(&reworded, &t).unwrap();
    assert_eq!(stored.check, before.check);
    model::store::revise_tried_scoped(&mut fx.store, "s", "l", "mcp", &before, &stored, &before, None, None, t.record.as_ref(), None, None)
        .unwrap();
    match model::store::current_verdict(&fx.store, "c-kept") {
        model::store::CurrentVerdict::Undecided { why } => assert!(why.contains("is kept"), "{why}"),
        other => panic!("{other:?}"),
    }
    // The rebind it names, as its own step: now the check bites.
    let mut bound = stored.clone();
    bound.bindings.push(path("NOTES.md"));
    let t = fx.run(&bound, Some(&stored), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
}

/// The same rewording when NOTES.md already holds the most facts a place
/// shows: the check is kept, and - the owner's decision - making room
/// is the AGENT's: the reply names every fact there with its severity and
/// whether it carries a check, and the three honest exits; THOR's own retest
/// hands it back to the agent's batch with the same line, never "the owner
/// decides".
#[test]
fn a_kept_check_on_a_full_place_names_the_occupants_and_the_exits() {
    let mut fx = Fx::new();
    let (before, reworded) = unreached_contains(&mut fx);
    for n in 0..model::item::MAX_ITEMS {
        let mut sitting = rule(&format!("sits-{n}"), &format!("NOTES.md fact number {n}."), vec![path("NOTES.md")], None, Some("beta"));
        sitting.severity = None;
        fx.legacy(&sitting);
    }
    let t = fx.run(&reworded, Some(&before), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Undecided { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert_eq!(t.check, before.check);
    let said = receipt(&t);
    assert!(said.contains("'sits-0' (no severity, no check)") && said.contains("FOLD") && said.contains("RETRACT"), "{said}");
    assert!(!said.contains("owner decides"), "{said}");
    let stored = stored_item(&reworded, &t).unwrap();
    model::store::revise_tried_scoped(&mut fx.store, "s", "l", "mcp", &before, &stored, &before, None, None, t.record.as_ref(), None, None)
        .unwrap();
    let r = fx.retest("c-kept");
    match &r.outcome {
        Maintenance::NeedsAgent(why) => assert!(why.contains("'sits-3' (no severity, no check)") && why.contains("MOVE"), "{why}"),
        other => panic!("{other:?}\n{:?}", r.lines),
    }
}

// Scope of the trial

/// A rule of one project forbidding `git push` must not count pushes made in
/// OTHER repositories as refused: the live hook lets them through (a command run
/// in the folder of another known project is that project's business). The
/// trial knows the projects the real store holds, not only the one rule's.
#[test]
fn a_call_run_in_another_known_projects_folder_is_not_refused_by_this_projects_rule() {
    let mut fx = Fx::new();
    let alpha = fx.checkout("alpha", &[("README.md", "alpha\n")], true);
    let beta = fx.checkout("beta", &[("README.md", "beta\n")], true);
    fx.register("alpha", &alpha);
    fx.register("beta", &beta);
    let ban = rule("no-push-from-alpha", "alpha gets no git push until the owner says so.", vec![command("git push")], forbidden(&["git push"]), Some("alpha"));

    let others = known_projects(&fx.store);
    assert!(others.contains(&"beta".to_string()), "{others:?}");

    let in_beta = format!("cd \"{}\" && git push origin main", beta.display());
    assert!(
        refuses_call_among("no-push-from-alpha", &ban, "git push origin main", &alpha, &others),
        "a push in alpha's own folder is refused"
    );
    assert!(
        !refuses_call_among("no-push-from-alpha", &ban, &in_beta, &alpha, &others),
        "a push made in beta's folder is beta's business"
    );
    assert!(
        !refuses_call("no-push-from-alpha", &ban, &in_beta, &alpha),
        "git acts on the repository that holds its folder: beta's repository is not alpha's even when unknown"
    );
    let npm = rule("no-npm-from-alpha", "alpha gets no npm publish until the owner says so.", vec![command("npm publish")], forbidden(&["npm publish"]), Some("alpha"));
    let npm_in_beta = format!("cd \"{}\" && npm publish", beta.display());
    assert!(
        refuses_call("no-npm-from-alpha", &npm, &npm_in_beta, &alpha),
        "a world that knows no other project keeps judging a program that is not git under alpha"
    );
}

/// A recorded PowerShell call is replayed in PowerShell: read as `sh`, the
/// parenthesised argument of `Set-Content ... -Value ("a" + "b") -Encoding ascii`
/// cut the command in two and the flag after it counted as missing.
#[test]
fn a_recorded_cmdlet_call_is_replayed_in_powershell() {
    let encoding = Some(Check::Requires { when: "Set-Content".to_string(), required: vec!["-Encoding".to_string()], exempt: Vec::new() });
    let item = rule("set-content-names-an-encoding", "Set-Content names its -Encoding.", vec![command("Set-Content")], encoding, None);
    let root = std::env::temp_dir();
    let refused = |c: &str| refuses_call("set-content-names-an-encoding", &item, c, &root);
    assert!(!refused("Set-Content -Path x.txt -Value 'a' -Encoding ascii"));
    assert!(!refused("Set-Content -Path x.txt -Value (\"a\" + \"b\") -Encoding ascii"));
    assert!(!refused("Set-Content x.txt @('a','b') -Encoding ascii"));
    assert!(refused("Set-Content -Path x.txt -Value (\"a\" + \"b\")"));
    assert!(refused("Set-Content -Path x.txt -Value 'a'; Get-Content -Encoding ascii y.txt"));
}

#[test]
fn the_trials_replay_does_not_count_calls_made_in_other_known_projects() {
    let mut fx = Fx::new();
    let alpha = fx.checkout("alpha", &[("README.md", "alpha\n")], true);
    let beta = fx.checkout("beta", &[("README.md", "beta\n")], true);
    fx.register("alpha", &alpha);
    fx.register("beta", &beta);
    let ban = rule("no-push-from-alpha", "alpha gets no git push until the owner says so.", vec![command("git push")], forbidden(&["git push"]), Some("alpha"));
    let mut log = EventStore::in_memory().unwrap();
    crate::deliver::record_delivery_with_trigger(&mut log, S1, S1, "hook", "2026-09-28T00:00:00Z", &["r".to_string()], Some(&format!("cd \"{}\" && git push origin main", beta.display())));
    crate::deliver::record_delivery_with_trigger(&mut log, S1, S1, "hook", "2026-09-28T00:00:01Z", &["r".to_string()], Some("git push origin main"));
    let corpus = Corpus::load(&log);
    let known = known_projects(&fx.store);
    let r = replay(&ban, &corpus, &alpha, &known).expect("a command check is replayed");
    assert_eq!(r.reached, 2);
    assert_eq!(r.refused.len(), 1, "only the push made where alpha lives would be refused: {:?}", r.refused.iter().map(|c| &c.text).collect::<Vec<_>>());
    assert_eq!(r.refused[0].text, "git push origin main");
}

#[test]
fn the_trials_replay_skips_a_call_made_by_a_session_of_another_project() {
    let mut fx = Fx::new();
    let alpha = fx.checkout("alpha", &[("README.md", "alpha\n")], true);
    fx.register("alpha", &alpha);
    let ban = rule("no-push-from-alpha", "alpha gets no git push until the owner says so.", vec![command("git push")], forbidden(&["git push"]), Some("alpha"));
    let dir = tempfile::tempdir().unwrap();
    let log_db = dir.path().join("log.db");
    let mut log = EventStore::new(&log_db).unwrap();
    crate::deliver::record_delivery_with_trigger(&mut log, S1, S1, "hook", "2026-09-28T00:00:00Z", &["r".to_string()], Some("git push origin beta-branch"));
    crate::deliver::record_delivery_with_trigger(&mut log, S2, S2, "hook", "2026-09-28T00:00:01Z", &["r".to_string()], Some("git push origin alpha-branch"));
    let sidecar = serde_json::json!({
        "alpha": { "sessions": { S2: { "last_event_unix": 10 } } },
        "beta": { "sessions": { S1: { "last_event_unix": 10 } } },
    });
    std::fs::write(crate::usefulness::eval_debt_state_path(&log_db), sidecar.to_string()).unwrap();
    let corpus = Corpus::load(&log);
    let r = replay(&ban, &corpus, &alpha, &[]).expect("a command check is replayed");
    assert_eq!(r.reached, 1, "the push made in beta's session is not alpha's call");
    assert_eq!(r.refused.len(), 1);
    assert_eq!(r.refused[0].text, "git push origin alpha-branch");
}

/// A placeholder written in angle brackets
/// ("git -C <pad> reset --hard", "ssh -i <keyfile> user@host") names whatever
/// the reader fills in; no real call ever carries it. THOR built forbidden
/// '<pad>', '<pad> reset' and '-i <keyfile>' from such texts: teeth that can
/// never refuse anything but were reported as wired, and the evaluating agent
/// was told to hang them. No derived tooth carries a placeholder literal.
#[test]
fn a_placeholder_in_angle_brackets_derives_no_tooth() {
    for (text, anchor) in [
        ("`git reset` vuurt NIET op `git -C <pad> reset --hard`", "git -C"),
        ("Bash tool refuses 'ssh -i <keyfile> user@host ...'", "ssh"),
        ("Never run `ssh -p <port number> <HOST> uptime`.", "ssh"),
    ] {
        let item = rule("placeholder", text, vec![cmd(anchor)], None, None);
        let literals: Vec<String> = derive(&item, None)
            .iter()
            .flat_map(|d| derived_literals(&d.check).into_iter().map(str::to_string).collect::<Vec<_>>())
            .collect();
        assert!(literals.iter().all(|l| !is_placeholder_literal(l)), "{text}: {literals:?}");
        assert!(!literals.iter().any(|l| l.contains('<') && l.contains('>')), "{text}: {literals:?}");
    }
}

/// A `<` that opens no placeholder keeps working: a here-document, a
/// redirect from a file, a descriptor redirect.
#[test]
fn a_real_angle_bracket_in_a_literal_is_no_placeholder() {
    for literal in ["-s <<EOF", "< file", "<<'EOF'", "2>&1", "-x < in.txt > out.txt", "a<b", "<1>", "< x >"] {
        assert!(!is_placeholder_literal(literal), "{literal}");
    }
    for literal in ["<pad>", "-i <keyfile>", "<pad> reset", "<the rest>", "<HOST>", "<path>", "<my-file_2>"] {
        assert!(is_placeholder_literal(literal), "{literal}");
    }
    let item = rule("heredoc", "Never run `sh -s <<EOF` on the box.", vec![cmd("sh")], None, None);
    let literals: Vec<String> = derive(&item, None)
        .iter()
        .flat_map(|d| derived_literals(&d.check).into_iter().map(str::to_string).collect::<Vec<_>>())
        .collect();
    assert!(literals.iter().any(|l| l.contains("<<EOF")), "{literals:?}");
}

// ------------------------------------------- the reason reads whole

/// A ban on `git` with four literals, some of whose built forms are refused and
/// some let through, and no clean form refused. The reason must not render "it
/// refuses Which a check must let through" - an empty call - and so cost the rule
/// its tooth with no way to read why.
#[test]
fn a_mixed_ban_never_says_it_refuses_nothing() {
    let fx = Fx::new();
    let item = rule(
        "reset-ban",
        "Never hard-reset the deploy checkouts alpha-dev and beta-prod. Refused: `alpha-dev reset`, `beta-prod reset`, `alpha-dev && git reset`, `beta-prod && git reset`.",
        vec![cmd("git")],
        forbidden(&["alpha-dev reset", "beta-prod reset", "alpha-dev && git reset", "beta-prod && git reset"]),
        None,
    );
    let t = fx.write(&item);
    let said = format!("{}\n{:?}", receipt(&t), t.outcome);
    for broken in ["it refuses ,", "refuses , ", "''", ", ,", "refuses  "] {
        assert!(!said.contains(broken), "found {broken:?} in:\n{said}");
    }
}

/// The wording for each shape of non-biting check: the reason names the
/// forms it talks about, whichever of the two lists is empty.
#[test]
fn why_a_check_does_not_bite_names_the_forms_in_every_shape() {
    let tried = |forbidden: Vec<(Call, bool)>, clean: Vec<(Call, bool)>| Tried { forbidden, clean, collapsed: false, file: None, none: None };

    // Refused some of what it names, let the rest through, refused no clean form.
    let mixed = tried(vec![(bash("git a"), true), (bash("git b"), false)], vec![(bash("git c"), false)]);
    let why = mixed.why_not_biting();
    assert!(why.contains("'git b'"), "{why}");
    assert!(why.contains("every form it names"), "{why}");
    assert!(!why.contains("it refuses ,") && !why.contains("''"), "{why}");

    // Refused a clean form: the old wording.
    let clean = tried(vec![(bash("git a"), true)], vec![(bash("git c"), true), (bash("git d"), true)]);
    assert_eq!(clean.why_not_biting(), "it refuses 'git c' and 'git d', which a check must let through");

    // Both at once: each is named.
    let both = tried(vec![(bash("git a"), true), (bash("git b"), false)], vec![(bash("git c"), true)]);
    let why = both.why_not_biting();
    assert!(why.contains("'git c'") && why.contains("'git b'"), "{why}");
}
