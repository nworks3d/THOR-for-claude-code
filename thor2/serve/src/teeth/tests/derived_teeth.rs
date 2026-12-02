//! Tests of a derived tooth that forces the write.

use super::*;

// -------------------------------------------- (8) a derived tooth forces

/// R7b.6 (A5): the force-push text forces (both exits named); bound only to
/// a moment, it proposes the binding; `list-heads` forces; a proposed
/// binding at a full place never forces; a prose flag outside the 3-token
/// window derives nothing; a span present in the anchored file derives a
/// forcing contains whose refusal offers may_change.
#[test]
fn r7b_6_derived_teeth_force_and_name_both_exits() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], None, None);
    let t = fx.write(&item);
    let (code, message) = refusal(&t);
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains("forbidden '--force' on 'git push' refuses 'git push --force'"), "{message}");
    assert!(message.contains("check_kind forbidden, check_literals ['--force']"), "{message}");
    assert!(message.contains("legitimate_calls: ['git push --force <the rest of the real call>']"), "{message}");
    assert!(message.contains("Both polarities bite"), "a forbidden and a requires on one fragment: {message}");
    assert!(!t.forcing.is_empty());

    let moment = rule("fpm", "Never run `git push --force` on main.", vec![Binding::Moment(intent::Action::Push)], None, None);
    let (_, message) = refusal(&fx.write(&moment));
    assert!(message.contains("bind it to the command 'git push'"), "{message}");

    let heads = rule("lh", "Never run `git bundle list-heads` on a backup.", vec![cmd("git bundle")], None, None);
    let (_, message) = refusal(&fx.write(&heads));
    assert!(message.contains("forbidden 'list-heads' on 'git bundle'"), "{message}");

    let prose = rule("far", "Run cscript for the build, and pass the -Encoding option only when the log says so.", vec![cmd("cscript")], None, None);
    let t = fx.write(&prose);
    assert!(matches!(t.outcome, Outcome::Note { .. }), "a flag outside the window derives nothing: {:?}", t.outcome);

    // The proposed binding 'git push' is full: four live rivals hold it.
    for n in 0..4 {
        fx.legacy(&rule(&format!("rival-{n}"), &format!("Rival {n} on push."), vec![cmd("git push")], None, None));
    }
    let t = fx.write(&moment);
    assert!(matches!(t.outcome, Outcome::Note { .. }), "a full proposed binding never forces: {:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("does not force"), "{}", receipt(&t));

    let beta = fx.checkout("beta", &[("package.json", "{\"name\":\"demo\",\"version\":\"1.0.0\"}\n")], true);
    fx.register("beta", &beta);
    let span = rule("pk", "Bump the 'version' in package.json with every release.", vec![path("package.json")], None, Some("beta"));
    let (code, message) = refusal(&fx.write(&span));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains("contains 'version' in package.json") && message.contains("may_change: ['version']"), "{message}");
}

/// G7b.3 (A5): '-sb' does not force when real calls of ANOTHER session,
/// made before any refusal, carry it (and one without it); a valid dispute
/// on `list-heads` gives a note by dispute, and a dispute naming THOR's own
/// forbidden form is refused.
#[test]
fn g7b_3_real_calls_and_disputes_stop_a_derived_tooth() {
    let mut fx = Fx::new();
    fx.served(S2, "git status -sb");
    fx.served(S2, "git status --short");
    let item = rule("st", "Check with `git status -sb` first.", vec![cmd("git status")], None, None);
    let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Note { by_dispute: false, .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let r = receipt(&t);
    assert!(r.contains("does not force: it would refuse the real call 'git status -sb' (session 373e8610"), "{r}");
    let stopped = &t.record.as_ref().unwrap().fields().corpus.stopped_forcing;
    assert!(stopped.iter().any(|s| s.session == S2 && s.call == "git status -sb"), "{stopped:?}");

    let heads = rule("lh", "Never run `git bundle list-heads` on a backup.", vec![cmd("git bundle")], None, None);
    let dispute = Disputes { legitimate_calls: vec!["git bundle list-heads backup.bundle".to_string()], ..Default::default() };
    let t = fx.run(&heads, None, &SessionCtx::default(), &dispute);
    assert_eq!(t.outcome, Outcome::Note { pending: None, by_dispute: true }, "{}", receipt(&t));
    assert!(receipt(&t).starts_with("teeth: note by dispute"), "{}", receipt(&t));
    assert_eq!(t.record.as_ref().unwrap().fields().disputes.legitimate_calls, dispute.legitimate_calls);

    let own = Disputes { legitimate_calls: vec!["git bundle list-heads".to_string()], ..Default::default() };
    let (code, message) = refusal(&fx.run(&heads, None, &SessionCtx::default(), &own));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains("is the forbidden form THOR built itself, not a legitimate call"), "{message}");
}

/// G7b.4 (K22): a derived contains on package.json 'version' with
/// may_change ['version'] is a note by dispute, and the record holds it.
#[test]
fn g7b_4_may_change_turns_a_derived_contains_into_a_note_by_dispute() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("package.json", "{\"name\":\"demo\",\"version\":\"1.0.0\"}\n")], true);
    fx.register("beta", &beta);
    let item = rule("pk", "Bump the 'version' in package.json with every release.", vec![path("package.json")], None, Some("beta"));
    let disputes = Disputes { may_change: vec!["version".to_string()], ..Default::default() };
    let t = fx.run(&item, None, &SessionCtx::default(), &disputes);
    assert_eq!(t.outcome, Outcome::Note { pending: None, by_dispute: true }, "{}", receipt(&t));
    assert_eq!(t.record.as_ref().unwrap().fields().disputes.may_change, vec!["version".to_string()]);
}

/// A retest carries a recorded dispute forward only when the writer's reason
/// is on record. A dispute stored with none (every one from before a reason was
/// required) is not carried: THOR tries the rule without it and says so, so a
/// retest never writes a dispute nobody explained.
#[test]
fn a_retest_carries_a_dispute_only_when_its_reason_is_on_record() {
    let mut fx = Fx::new();
    let dispute = Disputes { legitimate_calls: vec!["git bundle list-heads backup.bundle".to_string()], ..Default::default() };
    let store = |fx: &mut Fx, item: &Item, because: Option<&str>| {
        let t = fx.run(item, None, &SessionCtx::default(), &dispute);
        let stored = stored_item(item, &t).unwrap();
        model::store::declare_in_scoped_because(&mut fx.store, "s", "l", "a", &stored, None, None, t.record.as_ref(), None, because).unwrap();
    };
    let reasoned = rule("lh-reasoned", "Never run `git bundle list-heads` on a backup.", vec![cmd("git bundle")], None, None);
    store(&mut fx, &reasoned, Some("list-heads is only the example, the rule is about cloning the bundle"));
    let silent = rule("lh-silent", "Avoid zzz qqq www `git bundle list-heads` for eee rrr ttt.", vec![cmd("git bundle")], None, None);
    store(&mut fx, &silent, None);

    let carried = fx.retest("lh-reasoned");
    assert!(matches!(carried.outcome, Maintenance::Note { .. }), "{:?}\n{:?}", carried.outcome, carried.lines);
    let (_, record) = carried.write.as_ref().expect("a note to write");
    assert_eq!(record.fields().disputes.legitimate_calls, dispute.legitimate_calls, "the explained dispute is kept");

    let dropped = fx.retest("lh-silent");
    assert!(matches!(dropped.outcome, Maintenance::NeedsAgent(_)), "a dispute with no reason is not carried: {:?}", dropped.outcome);
    assert!(dropped.write.is_none(), "nothing is written for it");
    assert!(
        dropped.lines.iter().any(|l| l.contains("stored by dispute with no reason on record") && l.contains("did NOT carry the dispute")),
        "{:?}",
        dropped.lines
    );
}

/// a contains check on a phrase that sits ONLY in a
/// comment was hung and guarded nothing. A writer's own such check is now a
/// note at write time, with the reason and the way to keep a check in the reply.
/// Green twins: the same literal also in code, and a Markdown heading (never a
/// comment), are still proven rules.
#[test]
fn a_contains_check_on_a_literal_only_in_comments_is_a_note_at_write_time() {
    let mut fx = Fx::new();
    let files = [
        ("tools/build.mjs", "// spec phrase here explains the layout\nconst layout = 1;\n"),
        ("tools/both.mjs", "// spec phrase here explains the layout\nconst note = 'spec phrase here';\n"),
        ("docs/guide.md", "# spec phrase here\nbody\n"),
    ];
    let beta = fx.checkout("beta", &files, true);
    fx.register("beta", &beta);

    let red = rule(
        "red",
        "tools/build.mjs documents the 'spec phrase here' wording.",
        vec![path("tools/build.mjs")],
        contains("tools/build.mjs", "spec phrase here"),
        Some("beta"),
    );
    let t = fx.write(&red);
    assert!(matches!(t.outcome, Outcome::Note { by_dispute: false, .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let r = receipt(&t);
    assert!(r.starts_with("teeth: note - your check (contains 'spec phrase here' in tools/build.mjs) was not stored: "), "{r}");
    assert!(r.contains("sits only in comments of tools/build.mjs"), "{r}");
    assert!(r.contains("a Markdown file is never read as comments"), "how to keep a check: {r}");
    assert_eq!(t.check, None, "stored without the check");

    for (id, file) in [("green-code", "tools/both.mjs"), ("green-md", "docs/guide.md")] {
        let text = format!("{file} documents the 'spec phrase here' wording.");
        let item = rule(id, &text, vec![path(file)], contains(file, "spec phrase here"), Some("beta"));
        let t = fx.write(&item);
        assert!(matches!(t.outcome, Outcome::Rule { .. }), "{id}: {:?}\n{}", t.outcome, receipt(&t));
    }
}

/// Field test 14, C4: the literal sat in a header comment AND in the help text
/// of the script (`device-approve.js`), so the comment filter let it through and
/// the check was labelled "proven guard". Help text is commentary too.
#[test]
fn a_contains_check_on_a_literal_only_in_comments_and_help_text_is_a_note() {
    let mut fx = Fx::new();
    let script = "// shows \"spec phrase here\" for an unknown device\nconst HELP = `\nA device sees \"spec phrase here\" and a code.\n`;\nconsole.log(HELP);\n";
    let beta = fx.checkout("beta", &[("tools/approve.mjs", script)], true);
    fx.register("beta", &beta);
    let item = rule(
        "help-only",
        "tools/approve.mjs documents the 'spec phrase here' wording.",
        vec![path("tools/approve.mjs")],
        contains("tools/approve.mjs", "spec phrase here"),
        Some("beta"),
    );
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Note { by_dispute: false, .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("sits only in comments of tools/approve.mjs"), "{}", receipt(&t));
    assert_eq!(t.check, None, "stored without the check");
}

/// The same literal as a tooth THOR derives from the text: it is not
/// forced on the writer ("hang it"), who hung it. Now no such tooth is built
/// and the rule is a note saying why; a literal that is also in code still
/// forces (the existing `package.json` case), and a retest agrees with the write gate.
#[test]
fn a_derived_contains_tooth_on_a_comment_only_literal_is_not_built_at_write_time() {
    let mut fx = Fx::new();
    let beta = fx.checkout(
        "beta",
        &[("tools/build.mjs", "// spec phrase here explains the layout\nconst layout = 1;\n"), ("tools/code.mjs", "const t = 'spec phrase here';\n")],
        true,
    );
    fx.register("beta", &beta);

    let red = rule("red", "Keep the 'spec phrase here' wording in tools/build.mjs.", vec![path("tools/build.mjs")], None, Some("beta"));
    let t = fx.write(&red);
    assert!(matches!(t.outcome, Outcome::Note { by_dispute: false, .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let r = receipt(&t);
    assert!(r.contains("contains 'spec phrase here' in tools/build.mjs was not built as a tooth: "), "{r}");
    assert!(r.contains("sits only in comments of tools/build.mjs"), "{r}");

    let green = rule("green", "Keep the 'spec phrase here' wording in tools/code.mjs.", vec![path("tools/code.mjs")], None, Some("beta"));
    let (code, message) = refusal(&fx.write(&green));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains("contains 'spec phrase here' in tools/code.mjs"), "{message}");

    // A retest of a rule with no check follows the write gate
    // D3): it does not list a tooth the write gate would refuse, and says why.
    fx.legacy(&red);
    let retested = fx.retest("red");
    assert!(!matches!(retested.outcome, Maintenance::NeedsAgent(_)), "no tooth the write gate refuses is offered: {:?}", retested.outcome);
    assert!(
        retested.lines.iter().any(|l| l.contains("was not built as a tooth") && l.contains("sits only in comments of tools/build.mjs")),
        "{:?}",
        retested.lines
    );
    // A literal that is also in code is still offered.
    fx.legacy(&green);
    assert!(matches!(fx.retest("green").outcome, Maintenance::NeedsAgent(_)));
}

/// Write time only, and only for a check that is new or changed: a revise that
/// rewords the text of a rule whose stored contains check is already hung
/// keeps that check (no silent demotion).
#[test]
fn a_revise_keeping_an_already_hung_comment_only_check_keeps_it() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("tools/build.mjs", "// spec phrase here explains the layout\nconst layout = 1;\n")], true);
    fx.register("beta", &beta);
    let before = rule(
        "old",
        "tools/build.mjs documents the 'spec phrase here' wording.",
        vec![path("tools/build.mjs")],
        contains("tools/build.mjs", "spec phrase here"),
        Some("beta"),
    );
    fx.legacy(&before);
    let mut after = before.clone();
    after.text = "tools/build.mjs documents the 'spec phrase here' wording, as agreed.".to_string();
    let t = fx.run(&after, Some(&before), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(t.check.is_some());
}

/// FIELD TEST 2, defect 2: the rule RECOMMENDS a flag ("use git
/// grep --no-index there"), THOR built a forbidden tooth on that very flag,
/// and the only exit it offered was a legitimate call carrying the flag -
/// which did not exist, so the agent invented one. A literal the text
/// recommends is never forbidden; the other tooth (requires) is still tried,
/// and real calls without the flag stop it, so the rule is a note.
#[test]
fn a_flag_the_text_recommends_is_never_forbidden() {
    let mut fx = Fx::new();
    fx.served(S2, "git grep -n \"TODO\" -- src");
    fx.served(S2, "git grep -n \"FIXME\" HEAD -- lib");
    for text in [
        "git grep in a folder without its own .git searches the parent repository silently. Use git grep --no-index there instead.",
        "git grep in een map zonder eigen .git zoekt stil in de bovenliggende repo. Gebruik daar git grep --no-index.",
        "In a folder without its own .git, always run `git grep --no-index` there.",
    ] {
        let item = rule("gg", text, vec![cmd("git grep")], None, None);
        let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
        assert!(matches!(t.outcome, Outcome::Note { .. }), "{text}\n{:?}\n{}", t.outcome, receipt(&t));
        assert!(!receipt(&t).contains("forbidden '--no-index'"), "a recommended flag is never forbidden: {}", receipt(&t));
    }
    // The prohibition the same words can carry still derives its tooth.
    let never = rule("gn", "Never run `git grep --no-index` inside a real repository.", vec![cmd("git grep")], None, None);
    let (code, message) = refusal(&fx.run(&never, None, &session_in("alpha", None, S1), &Disputes::default()));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains("forbidden '--no-index' on 'git grep'"), "{message}");
}

/// N7: a flag named in an ASIDE (a parenthesis, or after "like", "e.g.",
/// "for example", "zoals") is mentioned, not forbidden: it derives no tooth. A
/// flag in a real prohibition or a warning keeps its tooth.
#[test]
fn n7_a_flag_in_an_aside_derives_no_tooth_but_a_real_prohibition_still_does() {
    let forbidden = |text: &str| -> Vec<String> {
        let item = rule("a", text, vec![cmd("vitest")], None, None);
        derive(&item, None)
            .iter()
            .filter_map(|d| match &d.check {
                Check::Forbidden { literals } => Some(literals.join(" ")),
                _ => None,
            })
            .collect()
    };
    for text in [
        "Run `vitest run` in CI (like --watch, which the dev server uses).",
        "Run vitest in CI for the report (--wait is only for the dev server).",
        "Run vitest in CI, e.g. --watch is for local work.",
        "Run vitest in CI, for example --watch for local work.",
        "Draai vitest in CI, zoals --watch lokaal.",
    ] {
        assert!(forbidden(text).is_empty(), "{text}: {:?}", forbidden(text));
    }
    for text in [
        "Never run vitest --watch.",
        "The vitest (--watch hangs the session).",
        "Do not run vitest (like --watch) in CI.",
        "Never use vitest --watch in CI.",
    ] {
        assert!(!forbidden(text).is_empty(), "{text}: a real prohibition keeps its tooth");
    }
}

/// Field test 5 (D9): "npm run verify draait set-version.js --check" describes
/// what the command runs; it is no prohibition of the flag.
#[test]
fn d9_a_verb_that_describes_running_a_flag_derives_no_forbidden_tooth() {
    for text in [
        "npm run verify draait set-version.js --check en stopt bij een afwijking.",
        "npm run verify runs set-version.js --check and stops at a difference.",
        "De bouwstap gebruikt git grep --no-index hier.",
    ] {
        let anchor = if text.contains("verify") { "npm run verify" } else { "git grep" };
        let item = rule("v", text, vec![cmd(anchor)], None, None);
        let forbidden: Vec<String> = derive(&item, None)
            .iter()
            .filter_map(|d| match &d.check {
                Check::Forbidden { literals } => Some(literals.join(" ")),
                _ => None,
            })
            .collect();
        assert!(forbidden.is_empty(), "{text}: {forbidden:?}");
    }
    // A prohibition in the same words still derives its tooth.
    let never = rule("v", "Never let npm run verify run set-version.js --check by hand.", vec![cmd("npm run verify")], None, None);
    assert!(derive(&never, None).iter().any(|d| matches!(&d.check, Check::Forbidden { .. })));
}

/// FIELD TEST 10 (a-38c5614df8feac5d): the rule PRESCRIBES a route
/// ("pipe it via `... | ssh host 'sh -s'`") and THOR built a forbidden tooth on
/// `-s` for `sh` from it, because the recommending word sits before the whole
/// backtick span, outside the 3-token window in front of `sh`. The agent hung
/// it as told, and the tooth then refused the very route the rule prescribes.
/// A command quoted inside a span that a recommending word introduces is never
/// forbidden; the same span after a negating word still is.
#[test]
fn a_command_inside_a_prescribed_route_is_never_forbidden() {
    for text in [
        "Standard route for NAS scripts: strip the BOM and the CR, then pipe it via `... | ssh nas 'sh -s'`.",
        "Standaard-route voor NAS-scripts: pipe het met de twee verplichte -replaces (BOM strippen, CR strippen) via `... | ssh admin@host 'sh -s'`.",
        "Run the script through `cat run.sh | ssh nas 'sh -s'` from the scratchpad.",
    ] {
        let item = rule("route", text, vec![cmd("sh")], None, None);
        let forbidden: Vec<String> = derive(&item, None)
            .iter()
            .filter_map(|d| match &d.check {
                Check::Forbidden { literals } => Some(literals.join(" ")),
                _ => None,
            })
            .collect();
        assert!(forbidden.is_empty(), "{text}: {forbidden:?}");
    }
    // A prohibition of the same route still derives its tooth, and a span that
    // closed before the command opens nothing.
    for text in [
        "Never pipe scripts via `cat run.sh | ssh nas 'sh -s'`.",
        "Use `cat` for notes, but never run `sh -s` on the NAS.",
    ] {
        let item = rule("route", text, vec![cmd("sh")], None, None);
        assert!(derive(&item, None).iter().any(|d| matches!(&d.check, Check::Forbidden { .. })), "{text}");
    }
}

/// Defect 61: a call quoted verbatim in a sentence that presents it as the way
/// to do the job (no recommending word within reach, no negation) is never
/// refused by a tooth built from it. The same call in a prohibition still is.
#[test]
fn a_call_quoted_as_the_way_to_do_it_derives_no_forbidden_tooth() {
    let forbidden_of = |text: &str, anchor: &str| -> Vec<String> {
        let item = rule("route", text, vec![cmd(anchor)], None, None);
        derive(&item, None)
            .iter()
            .filter_map(|d| match &d.check {
                Check::Forbidden { literals } => Some(literals.join(" ")),
                _ => None,
            })
            .collect()
    };
    for (text, anchor) in [
        ("Run a script on the NAS via `ssh host sh -s < file`.", "sh"),
        ("A script on the NAS goes over `ssh host sh -s < file` from the scratchpad.", "sh"),
        ("The working way to run a script on the NAS is `ssh host sh -s < file`.", "sh"),
        ("The working way to run a script on the NAS is `ssh host sh -s < file`.", "ssh"),
        ("Scripts for the NAS are started like this: `ssh host sh -s < file`", "ssh"),
    ] {
        let found = forbidden_of(text, anchor);
        assert!(found.is_empty(), "{text}: {found:?}");
    }
    for (text, anchor) in [
        ("Never run `sh -s < file` on the NAS.", "sh"),
        ("`ssh host sh -s < file` breaks on the NAS.", "sh"),
        ("The NAS refuses `ssh host sh -s < file`.", "sh"),
    ] {
        assert!(!forbidden_of(text, anchor).is_empty(), "{text}");
    }
}

/// FIELD (a retracted rule): "Gebruik op de NAS `sudo docker compose
/// -p x up -d` - kaal `docker compose up -d`... botst" prescribes the first
/// span and warns off the second. The recommending word opens the sentence,
/// four tokens before the first span, outside the 3-token window, so THOR
/// derived "forbidden '-p'" on `sudo docker compose` - the opposite of the
/// rule. A recommending word that opens the clause of a span counts for the
/// first span of that clause; the span after the dash keeps its own reading.
#[test]
fn a_recommending_word_opening_the_clause_covers_its_first_span() {
    let forbidden_of = |text: &str, anchors: &[&str]| -> Vec<String> {
        let item = rule("clause", text, anchors.iter().map(|a| cmd(a)).collect(), None, None);
        derive(&item, None)
            .iter()
            .filter_map(|d| match &d.check {
                Check::Forbidden { literals } => Some(literals.join(" ")),
                _ => None,
            })
            .collect()
    };
    for text in [
        "Gebruik op de NAS `sudo docker compose -p demo-app up -d` - kaal `docker compose up -d` vanuit de projectmap botst met Container Manager",
        "Use on the NAS `sudo docker compose -p demo-app up -d`; a bare `docker compose up -d` clashes with the container manager.",
    ] {
        for anchors in [&["docker compose up"][..], &["sudo docker compose"][..], &["docker compose up", "sudo docker compose"][..]] {
            let forbidden = forbidden_of(text, anchors);
            assert!(!forbidden.iter().any(|f| f.starts_with("-p")), "{text} {anchors:?}: {forbidden:?}");
        }
    }
    // The recommending word does not reach across a dash, a semicolon, a clause
    // word or a negating word: these still forbid what the span holds.
    for text in [
        "Prefer the plain form - `sudo docker compose -p demo-app up -d` breaks the project.",
        "Prefer the plain form; `sudo docker compose -p demo-app up -d` breaks the project.",
        "Use the plain form on the NAS, but `sudo docker compose -p demo-app up -d` breaks the project.",
        "Never use on the NAS `sudo docker compose -p demo-app up -d` - it breaks the project.",
        "Gebruik op de NAS niet `sudo docker compose -p demo-app up -d` - dat breekt het project.",
        "Use the plain form on the NAS with `docker compose up -d` or `sudo docker compose -p demo-app up -d`.",
    ] {
        let forbidden = forbidden_of(text, &["sudo docker compose"]);
        assert!(forbidden.iter().any(|f| f.starts_with("-p")), "{text}: {forbidden:?}");
    }
}

/// Field test 5 (D9): a fragment that is a piece of the anchor path ("README"
/// in README.md, "RELEASE" in RELEASE-CHECKLIST.md) is in that file by the way
/// it is named, so it is no tooth; a real fragment of the same text still is.
#[test]
fn d9_a_fragment_of_the_anchor_path_derives_no_contains_tooth() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("README.md", "README
the password is in Keyvault
")], true);
    fx.register("beta", &beta);
    let item = rule(
        "pw",
        "The `README` keeps pointing to `Keyvault` for the password.",
        vec![path("README.md")],
        None,
        Some("beta"),
    );
    let derived = derive(&item, Some(&beta));
    let literals: Vec<&str> = derived
        .iter()
        .filter_map(|d| match &d.check {
            Check::Contains { literal, .. } => Some(literal.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(literals, vec!["Keyvault"], "{derived:?}");
}

/// Field test 5 (D9): a bare short flag is dropped when another literal was
/// built; alone it stays.
#[test]
fn d9_a_bare_short_flag_is_dropped_when_a_longer_literal_exists() {
    let both = rule(
        "sf",
        "Never run `git push -f` or `git push --force-with-lease` on main.",
        vec![cmd("git push")],
        None,
        None,
    );
    let literals: Vec<String> = derive(&both, None)
        .iter()
        .filter_map(|d| match &d.check {
            Check::Forbidden { literals } => Some(literals.join(" ")),
            _ => None,
        })
        .collect();
    assert!(!literals.contains(&"-f".to_string()) && literals.contains(&"--force-with-lease".to_string()), "{literals:?}");
    let alone = rule("sf2", "Never run `git push -f` on main.", vec![cmd("git push")], None, None);
    assert!(derive(&alone, None).iter().any(|d| matches!(&d.check, Check::Forbidden { literals } if literals == &vec!["-f".to_string()])));
}

/// R7b.8 (D6): the writing session ran 'git push --force --dry-run' itself:
/// the derived tooth still forces, and the receipt says that call does not
/// count.
#[test]
fn r7b_8_a_call_by_the_writing_session_never_stops_forcing() {
    let mut fx = Fx::new();
    fx.served(S1, "git push --force origin main");
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], None, None);
    let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
    let (code, _) = refusal(&t);
    assert_eq!(code, RefuseCode::Forcing);
    assert!(receipt(&t).contains("'git push --force origin main' (session 0de7dc52"), "{}", receipt(&t));
    assert!(receipt(&t).contains("was made by the writing session and does not count"), "{}", receipt(&t));
}

/// A reply names at most three of the real calls that do not count, then says how many more.
#[test]
fn a_receipt_names_three_calls_that_do_not_count_and_then_how_many_more() {
    let mut fx = Fx::new();
    for branch in ["a", "b", "c", "d", "e", "f"] {
        fx.served(S1, &format!("git push --force origin {branch}"));
    }
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], None, None);
    let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
    let text = receipt(&t);
    assert_eq!(text.matches("does not count").count(), 3,"{text}");
    assert!(text.contains("and 3 more real call(s) that do not count either"), "{text}");
}
