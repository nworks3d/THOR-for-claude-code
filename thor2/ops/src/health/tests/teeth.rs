use super::*;

/// THE INVERSION THIS REPORTS. Severity is the first ranking key, so a
/// heavy item takes a place from every lighter one at the same trigger -
/// and measured on the owner's real store, not one heavy rule could refuse
/// anything, while every rule that could was marked house style or nothing.
/// The store's sense of danger and its actual teeth pointed in opposite
/// directions and no line said so.
#[test]
fn the_teeth_line_counts_heavy_rules_that_can_actually_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut heavy_prose = rule("heavy-but-toothless");
        heavy_prose.severity = Some(model::item::Severity::Irreversible);
        store::declare(&mut s, "s", "l", "a", &heavy_prose).unwrap();

        let mut heavy_armed = rule("heavy-and-armed");
        heavy_armed.text = "a webhook retry backs off before it gives up entirely".to_string();
        heavy_armed.severity = Some(model::item::Severity::Costly);
        heavy_armed.check = Some(model::item::Check::Forbidden { literals: vec!["\u{2014}".to_string()] });
        legacy_declare(&mut s, &heavy_armed);

        // Light and armed: counted by proof_line, never by this line.
        let mut light_armed = rule("light-and-armed");
        light_armed.text = "the estimator rounds a quote up to whole cents and never prints U+2026".to_string();
        light_armed.check = Some(model::item::Check::Forbidden { literals: vec!["\u{2026}".to_string()] });
        store::declare(&mut s, "s", "l", "a", &light_armed).unwrap();
    }
    let line = teeth_line(&db, false);
    assert!(line.contains("1 of 2"), "{line}");
    assert!(line.contains("the other 1 can only inform"), "{line}");
}

/// A refusal the evaluating session provoked during its
/// own evaluation is recorded and shown apart - "refused during the
/// session's own evaluation - not proof" - and holds no field refusal.
#[test]
fn teeth_line_shows_refusals_during_the_sessions_own_evaluation_apart() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let session = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut bitten = rule("self-probed-fixture");
        bitten.text = "never run git push with --force".to_string();
        bitten.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "git push".to_string(),
        }];
        bitten.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
        legacy_declare(&mut s, &bitten);
        serve::attest::fixture::quiet_start(&mut s, session, "fxp");
        serve::attest::fixture::field_refusal(
            &mut s,
            transcripts.path(),
            session,
            "self-probed-fixture",
            "toolu_self",
            "Bash",
            serde_json::json!({"command": "git push --force nowhere-fixture"}),
            "git push --force nowhere-fixture",
        );
    }
    let line = teeth_line(&db, true);
    assert!(line.contains("0 rule(s) of any weight hold a field refusal"), "{line}");
    assert!(line.contains("teeth refusals: 0 of 1 refusal(s) on the log count as field evidence"), "{line}");
    assert!(line.contains("1 refusal(s) refused during the session's own evaluation - not proof"), "{line}");
    assert!(line.contains("the evaluating session made those calls itself"), "{line}");
}

/// (A7, K6, EV B7): the field column counts only what passes
/// `serve::attest::is_field_refusal` - a refusal of the hook in a Claude
/// Code session whose transcript holds the call and its block - and
/// every other refusal is counted apart, sorted by why. A label, a
/// reason and a note never count as a refusal.
#[test]
fn teeth_line_counts_probe_and_hand_fed_refusals_apart() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut bitten = rule("bitten-fixture");
        bitten.text = "never run git push with --force".to_string();
        bitten.severity = Some(model::item::Severity::Irreversible);
        bitten.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "git push".to_string(),
        }];
        bitten.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
        legacy_declare(&mut s, &bitten);
        serve::attest::fixture::field_refusal(
            &mut s,
            transcripts.path(),
            "0de7dc52-1b97-4b66-948f-61e4438043b2",
            "bitten-fixture",
            "toolu_bitten",
            "Bash",
            serde_json::json!({"command": "git push --force origin main"}),
            "git push --force origin main",
        );
        let mut labelled = bitten.clone();
        labelled.id = "labelled-only-fixture".to_string();
        labelled.tags = vec![store::TEETH_PROVEN_TAG.to_string()];
        legacy_declare(&mut s, &labelled);
        // A hand-fed refusal from a session that is not a Claude Code
        // session, and one of the retired probe: never counted.
        serve::deliver::record_delivery(&mut s, "probe-1", "probe-1", "hook", "2026-09-29T00:00:00Z", &["labelled-only-fixture".to_string()]);
        serve::deliver::record_gate_outcome(&mut s, &serve::deliver::GateOutcome { session_id: "probe-1", lineage_id: "probe-1", actor: "hook", at: "2026-09-29T00:00:01Z", refused: true, entity_id: "labelled-only-fixture", target: "git push --force origin main", tool_use_id: None });
        s.append_event("cli", "cli", store::TEETH_PROBE_ACTOR, EventKind::GateRefused, "labelled-only-fixture", None, "{\"forbidden_holds\":true,\"clean_holds\":true}")
            .unwrap();
        // An old refusal from a Claude Code session, recorded before THOR
        // kept a tool call id: it can never be checked, so it never counts.
        serve::deliver::record_gate_outcome(&mut s, &serve::deliver::GateOutcome { session_id: "0de7dc52-1b97-4b66-948f-61e4438043b2", lineage_id: "l", actor: "hook", at: "2026-09-20T00:00:00Z", refused: true, entity_id: "labelled-only-fixture", target: "git push --force origin main", tool_use_id: None });
    }
    let line = teeth_line(&db, true);
    assert!(line.contains("1 rule(s) of any weight hold a field refusal"), "{line}");
    assert!(line.contains("teeth refusals: 1 of 4 refusal(s) on the log count as field evidence; the other 3 never count"), "{line}");
    assert!(line.contains("1 old refusal(s) carry no tool call id and can never be checked"), "{line}");
    assert!(line.contains("1 refusal from a session that is not a Claude Code session (probe-1) - not counted"), "{line}");
    assert!(line.contains("1 by teeth-probe"), "{line}");
    assert!(line.contains("probe or hand-fed refusals (never proof): 2 - 1 by teeth-probe"), "{line}");
    // Red half: without the transcript's verdict the same refusal is no
    // field evidence at all.
    let dir2 = tempfile::tempdir().unwrap();
    let db2 = dir2.path().join("t.db");
    {
        let mut s = EventStore::new(&db2).unwrap();
        let mut bitten = rule("bitten-fixture");
        bitten.text = "never run git push with --force".to_string();
        bitten.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "git push".to_string(),
        }];
        bitten.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
        legacy_declare(&mut s, &bitten);
        serve::deliver::record_delivery(&mut s, "0de7dc52-1b97-4b66-948f-61e4438043b2", "l", "hook", "2026-09-29T00:00:00Z", &["bitten-fixture".to_string()]);
        serve::deliver::record_gate_outcome(&mut s, &serve::deliver::GateOutcome { session_id: "0de7dc52-1b97-4b66-948f-61e4438043b2", lineage_id: "l", actor: "hook", at: "2026-09-29T00:00:01Z", refused: true, entity_id: "bitten-fixture", target: "git push --force origin main", tool_use_id: Some("toolu_x") });
    }
    let line = teeth_line(&db2, true);
    assert!(line.contains("0 rule(s) of any weight hold a field refusal"), "{line}");
    assert!(line.contains("1 rule(s) pass the structural part alone"), "{line}");
    assert!(line.contains("1 refusal(s) not verified yet"), "{line}");
}

/// The ROT line - every live rule and orientation without a
/// current verdict, whatever its weight (D8), its heavy subset beside the
/// plan's starting line, and the A4-only share with its drain estimate -
/// and the verdict line, read through `model::store::settlement`. A
/// rewrite by a bin leaves the rule undecided, with the reason named.
#[test]
fn teeth_line_counts_rot_and_verdicts_through_the_one_reader() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut heavy = rule("heavy-owed");
        heavy.severity = Some(model::item::Severity::Irreversible);
        legacy_declare(&mut s, &heavy);
        legacy_declare(&mut s, &rule("light-owed"));
        let mut a4 = rule("a4-owed");
        a4.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() }];
        a4.check = Some(model::item::Check::Forbidden { literals: vec!["--mirr0r-zz".to_string()] });
        legacy_declare(&mut s, &a4);
        legacy_declare(&mut s, &rule("noted"));
        serve::teeth::fixture::decide(&mut s, "noted");
        legacy_declare(&mut s, &rule("rewritten"));
        serve::teeth::fixture::decide(&mut s, "rewritten");
        let existing = store::show(&s, "rewritten").unwrap();
        let mut rewritten = existing.clone();
        rewritten.text = format!("{} - reworded by a bin", existing.text);
        store::revise(&mut s, "s", "l", "a", &existing, &rewritten).unwrap();
    }
    let line = teeth_line(&db, true);
    assert!(line.contains("teeth rot: 4 live rule(s) and orientation(s) have no current verdict"), "{line}");
    assert!(line.contains("1 of them heavy"), "{line}");
    assert!(line.contains("1 of them owe only the A4 naming fix (at 16 per evaluation: 1 evaluation(s))"), "{line}");
    assert!(line.contains("teeth verdicts: 0 proven and 0 wired on the rule track; 1 note(s)"), "{line}");
    assert!(line.contains("  undecided: rewritten [global] its text changed after its last trial"), "{line}");
    assert!(!line.contains("honest_no"), "{line}");
}

/// Every dispute doctor lists carries the writer's reason beside it; one
/// stored before a reason was required says "no reason recorded".
#[test]
fn teeth_line_shows_the_reason_beside_each_dispute_and_marks_the_old_ones() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let dispute = serve::teeth::Disputes { legitimate_calls: vec!["git bundle list-heads backup.bundle".to_string()], ..Default::default() };
        for (id, text, because) in [
            ("dsp-new", "Never run `git bundle list-heads` on a backup, prove it by cloning.", Some("list-heads is only the example, the rule is about cloning")),
            ("dsp-old", "Avoid zzz qqq www `git bundle list-heads` for eee rrr ttt.", None),
        ] {
            let mut item = rule(id);
            item.text = text.to_string();
            item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git bundle".to_string() }];
            let mut corpus = serve::legit::Corpus::load(&s);
            let tried = serve::teeth::trial_for_write(&mut s, Some(&db), &serve::teeth::SessionCtx::default(), &mut corpus, &item, None, None, &dispute, false);
            let serve::teeth::WriteTrial::Tried { item: stored, record, .. } = tried else { panic!("expected a note by dispute") };
            store::declare_in_scoped_because(&mut s, "s", "l", "a", &stored, None, None, Some(&record), None, because).unwrap();
        }
    }
    let line = teeth_line(&db, true);
    assert!(
        line.contains("  note by dispute: dsp-new [global] legitimate_calls ['git bundle list-heads backup.bundle'], may_change [] - because: list-heads is only the example, the rule is about cloning"),
        "{line}"
    );
    assert!(line.contains("  note by dispute: dsp-old [global] legitimate_calls ['git bundle list-heads backup.bundle'], may_change [] - because: no reason recorded"), "{line}");

    // The agent's "confirm the dispute" call is a bare revise with a reason
    // (no trial record of its own): doctor shows the reason it gave.
    {
        let mut s = EventStore::open_existing(&db).unwrap();
        let old = store::show(&s, "dsp-old").unwrap();
        store::revise_tried_scoped(&mut s, "s", "l", "a", &old, &old, &old, Some("checked the file: list-heads is incidental here"), None, None, None, None).unwrap();
    }
    let line = teeth_line(&db, true);
    assert!(
        line.contains("  note by dispute: dsp-old [global] legitimate_calls ['git bundle list-heads backup.bundle'], may_change [] - because: checked the file: list-heads is incidental here"),
        "a reason given by a bare revise is shown: {line}"
    );
}

/// The "wired, literal never seen" count (70 listed,
/// 29 of them requires rules whose trial can never count a literal, and 35
/// that a real session had been refused by - the call corpus drops refused
/// calls). It now names only a forbidden rule whose literal no call carried
/// and that no real session was refused by.
#[test]
fn teeth_line_never_seen_counts_only_forbidden_rules_that_never_refused_a_real_call() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let session = "0de7dc52-1b97-4b66-948f-61e4438043b2";
    {
        let mut s = EventStore::new(&db).unwrap();
        let on = |item: &mut Item, command: &str| {
            item.bindings = vec![model::item::Binding::Target {
                kind: model::item::TargetKind::Command,
                value: command.to_string(),
            }];
        };
        let mut quiet = rule("ban-quiet");
        quiet.text = "never run deploy-zz with --zz-quiet".to_string();
        on(&mut quiet, "deploy-zz");
        quiet.check = Some(model::item::Check::Forbidden { literals: vec!["--zz-quiet".to_string()] });
        let mut bitten = rule("ban-bitten");
        bitten.text = "never run ship-zz with --zz-bitten".to_string();
        on(&mut bitten, "ship-zz");
        bitten.check = Some(model::item::Check::Forbidden { literals: vec!["--zz-bitten".to_string()] });
        let mut asks = rule("requires-quiet");
        asks.text = "pack-zz must carry --zz-asked".to_string();
        on(&mut asks, "pack-zz");
        asks.check = Some(model::item::Check::Requires { when: "pack-zz".to_string(), required: vec!["--zz-asked".to_string()], exempt: Vec::new() });
        for item in [&quiet, &bitten, &asks] {
            legacy_declare(&mut s, item);
            serve::teeth::fixture::decide(&mut s, &item.id);
        }
        // A real session's hook refused a call under `ban-bitten`.
        serve::deliver::record_delivery(&mut s, session, "l", "hook", "2026-10-02T00:00:00Z", &["ban-bitten".to_string()]);
        serve::deliver::record_gate_outcome(&mut s, &serve::deliver::GateOutcome { session_id: session, lineage_id: "l", actor: "hook", at: "2026-10-02T00:00:01Z", refused: true, entity_id: "ban-bitten", target: "ship-zz --zz-bitten", tool_use_id: Some("toolu_x") });
    }
    let line = teeth_line(&db, true);
    assert!(line.contains("3 wired on the rule track"), "{line}");
    assert!(line.contains("; 1 wired forbidden rule(s) whose literal no real call on record ever carried and that never refused one;"), "{line}");
    assert!(line.contains("wired, literal never seen") && line.contains("ban-quiet"), "{line}");
    let named = line.lines().find(|l| l.contains("wired, literal never seen")).unwrap_or_default();
    assert!(!named.contains("ban-bitten") && !named.contains("requires-quiet"), "{line}");
}

/// Rules settled only by a machine blocker are listed per project
/// and blocker, and never counted as rot.
#[test]
fn teeth_line_lists_blocked_rules_per_project_and_blocker() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut gamma = rule("gamma-keeps");
        gamma.text = "NOTES.md must keep the line `keep me`.".to_string();
        gamma.project = Some("gamma".to_string());
        gamma.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Path, value: "NOTES.md".to_string() }];
        gamma.check = Some(model::item::Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() });
        legacy_declare(&mut s, &gamma);
    }
    let line = teeth_line(&db, true);
    assert!(line.contains("  blocked: gamma - no registered working copy: gamma-keeps"), "{line}");
    assert!(line.contains("teeth rot: 0 live rule(s)"), "{line}");
}

/// Q24: an old contains check THOR's retest counted as a tooth although
/// its text does not name the literal is named on its own line, with the
/// fragment it guards and the recorded cutoff - for the owner to judge.
#[test]
fn teeth_line_names_old_contains_checks_with_the_fragment_they_guard() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let beta = dir.path().join("beta");
    let hooks = dir.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&beta).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "--quiet"]);
    git(&["config", "core.hooksPath", &hooks.display().to_string()]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "fixture"]);
    std::fs::write(beta.join(".thor-project"), "beta\n").unwrap();
    std::fs::write(beta.join("NOTES.md"), "keep me\nplain line\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "initial"]);
    {
        let mut s = EventStore::new(&db).unwrap();
        crate::install::register_root(&mut s, &beta, "beta", None).unwrap();
        let mut old = rule("old-keeps");
        old.text = "NOTES.md keeps its opening line.".to_string();
        old.project = Some("beta".to_string());
        old.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Path, value: "NOTES.md".to_string() }];
        old.check = Some(model::item::Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() });
        legacy_declare(&mut s, &old);
        serve::teeth::fixture::decide(&mut s, "old-keeps");
    }
    let cutoff = model::store::a4_cutoff(&EventStore::open_existing(&db).unwrap()).expect("the retest recorded the cutoff");
    let line = teeth_line(&db, true);
    assert!(line.contains("teeth rot: 0 live rule(s)"), "{line}");
    assert!(line.contains("teeth old contains (Q24): 1 rule(s) on the rule track"), "{line}");
    assert!(line.contains(&format!("the A4 cutoff is log seq {cutoff}, recorded once and never moved")), "{line}");
    assert!(
        line.contains("  old contains, text does not name it: old-keeps [beta] it guards 'keep me' in NOTES.md (its check was set at log seq"),
        "{line}"
    );
}

/// A check an agent cleared or moved with a because is a
/// weakening the owner sees in doctor, beside the rules taken off the rule
/// track - not only in the item's history. THOR's own writes are not.
#[test]
fn teeth_line_names_a_check_cleared_or_moved_by_a_write_that_is_not_thors() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut plan = rule("plan-here");
        plan.check = Some(model::item::Check::PathExists { path: "files/PLAN.md".to_string() });
        let mut moved = rule("moved-here");
        moved.text = "The fixture keeps `keep me` in its notes.".to_string();
        moved.check = Some(model::item::Check::Contains { path: "docs/A.md".to_string(), literal: "keep me".to_string() });
        legacy_declare(&mut s, &plan);
        legacy_declare(&mut s, &moved);
        let mut cleared = plan.clone();
        cleared.check = None;
        let baseline = model::gate::ClearedFields { check: true, ..Default::default() }.baseline(&plan);
        store::revise_because(&mut s, "s", "l", "mcp", &baseline, &cleared, &plan, Some("the file is in a full anchor")).unwrap();
        let mut elsewhere = moved.clone();
        elsewhere.check = Some(model::item::Check::Contains { path: "docs/B.md".to_string(), literal: "keep me".to_string() });
        store::revise_because(&mut s, "s", "l", "mcp", &moved, &elsewhere, &moved, Some("the file moved")).unwrap();
        // The same file, another literal: the line names both literals.
        let mut reworded = rule("reworded-here");
        reworded.text = "The fixture keeps `keep me` or `keep it` in its notes.".to_string();
        reworded.check = Some(model::item::Check::Contains { path: "docs/C.md".to_string(), literal: "keep me".to_string() });
        legacy_declare(&mut s, &reworded);
        let mut other = reworded.clone();
        other.check = Some(model::item::Check::Contains { path: "docs/C.md".to_string(), literal: "keep it".to_string() });
        store::revise_because(&mut s, "s", "l", "mcp", &reworded, &other, &reworded, Some("the other phrase is the one that matters")).unwrap();
    }
    let line = teeth_line(&db, true);
    assert!(
        line.contains("reworded-here - check changed from contains 'keep me' in docs/C.md to contains 'keep it' in docs/C.md at log seq"),
        "{line}"
    );
    assert!(
        line.contains("  check weakened: plan-here - check cleared (path_exists files/PLAN.md) at log seq 3 (because: the file is in a full anchor; door: mcp)"),
        "{line}"
    );
    assert!(
        line.contains("  check weakened: moved-here - check moved from contains docs/A.md to contains docs/B.md at log seq 4 (because: the file moved; door: mcp)"),
        "{line}"
    );
}

/// Refused because a tooth THOR built from the text bites,
/// then stored as a note whose text no longer names it - the reword line;
/// and a rule taken off the rule track, with its reason and door.
#[test]
fn teeth_line_names_a_reword_after_a_refusal_and_a_rule_taken_off_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let body = serde_json::json!({
            "id": "force-push",
            "code": "forcing",
            "forcing": ["forbidden '--force' on 'git push' refuses 'git push --force' and lets 'git push' through"],
            "text_sha": "x",
        })
        .to_string();
        s.append_event("s", "s", store::TEETH_WRITE_ACTOR, EventKind::GateRefused, "force-push", None, &body).unwrap();
        let mut noted = rule("force-push");
        noted.text = "Never rewrite shared history.".to_string();
        legacy_declare(&mut s, &noted);
        serve::teeth::fixture::decide(&mut s, "force-push");
        legacy_declare(&mut s, &rule("gone-rule"));
        s.append_event("s", "s", "mcp", EventKind::ItemServed, "gone-rule", None, "{\"served_at\":\"2999-01-01T00:00:00Z\"}").unwrap();
        store::retract(&mut s, "s", "l", "mcp", "gone-rule", "the thing it named was removed", None).unwrap();
    }
    let line = teeth_line(&db, true);
    assert!(
        line.contains("force-push: refused with forbidden '--force' on 'git push' at log seq 1, then stored as a note that no longer names it"),
        "{line}"
    );
    assert!(line.contains("  taken off the rule track: gone-rule - retracted at log seq"), "{line}");
    assert!(line.contains("(reason: the thing it named was removed; door: mcp)"), "{line}");

    // Green: a refused write followed by one that hangs the named tooth
    // is on the rule track - no reword line.
    let dir2 = tempfile::tempdir().unwrap();
    let db2 = dir2.path().join("t.db");
    {
        let mut s = EventStore::new(&db2).unwrap();
        let body = serde_json::json!({
            "id": "force-push",
            "code": "forcing",
            "forcing": ["forbidden '--force' on 'git push' refuses 'git push --force' and lets 'git push' through"],
            "text_sha": "x",
        })
        .to_string();
        s.append_event("s", "s", store::TEETH_WRITE_ACTOR, EventKind::GateRefused, "force-push", None, &body).unwrap();
        let mut hung = rule("force-push");
        hung.text = "Never run `git push --force` on main.".to_string();
        hung.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() }];
        hung.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
        legacy_declare(&mut s, &hung);
        serve::teeth::fixture::decide(&mut s, "force-push");
    }
    let line = teeth_line(&db2, true);
    assert!(!line.contains("reworded:"), "{line}");

    // Green too: stored on the rule track with another tooth, whose text
    // does not name '--force' either - a rule, never "stored as a note".
    let dir3 = tempfile::tempdir().unwrap();
    let db3 = dir3.path().join("t.db");
    {
        let mut s = EventStore::new(&db3).unwrap();
        let body = serde_json::json!({
            "id": "force-push",
            "code": "forcing",
            "forcing": ["forbidden '--force' on 'git push' refuses 'git push --force' and lets 'git push' through"],
            "text_sha": "x",
        })
        .to_string();
        s.append_event("s", "s", store::TEETH_WRITE_ACTOR, EventKind::GateRefused, "force-push", None, &body).unwrap();
        let mut other = rule("force-push");
        other.text = "Never run `git push --mirror` on main.".to_string();
        other.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() }];
        other.check = Some(model::item::Check::Forbidden { literals: vec!["--mirror".to_string()] });
        legacy_declare(&mut s, &other);
        serve::teeth::fixture::decide(&mut s, "force-push");
    }
    let line = teeth_line(&db3, true);
    assert!(!line.contains("reworded:"), "{line}");
}

/// THE ORDERING THIS ENFORCES: heaviest severity first (`model::item::
/// severity_rank`, the same ranking `serve::rank` itself already selects
/// delivery order by), because severity is the whole reason this line
/// exists - an Irreversible rule with no teeth is a worse gap than a
/// Costly one, and showing only a handful must not let that difference
/// wash out into an arbitrary pick. Within the same severity, the item
/// fired most often since its last verdict goes first: a live, exercised
/// risk outranks a merely theoretical one.
#[test]
fn teeth_line_names_the_toothless_heavy_rules_heaviest_first_then_by_how_often_they_fired() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut costly_rare = rule("costly-and-rarely-served");
        costly_rare.severity = Some(model::item::Severity::Costly);
        legacy_declare(&mut s, &costly_rare);

        let mut irreversible_busy = rule("irreversible-and-often-served");
        irreversible_busy.severity = Some(model::item::Severity::Irreversible);
        legacy_declare(&mut s, &irreversible_busy);
        for i in 0..3 {
            serve::deliver::record_delivery(
                &mut s, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z",
                &["irreversible-and-often-served".to_string()],
            );
        }

        let mut irreversible_rare = rule("irreversible-and-never-served");
        irreversible_rare.severity = Some(model::item::Severity::Irreversible);
        legacy_declare(&mut s, &irreversible_rare);
    }
    let line = teeth_line(&db, false);
    let named: Vec<&str> = line.lines().filter(|l| l.starts_with("  toothless:")).collect();
    assert_eq!(named.len(), 3, "{line}");
    assert!(named[0].contains("irreversible-and-often-served"), "heaviest and busiest first: {line}");
    assert!(named[1].contains("irreversible-and-never-served"), "same severity, less busy, second: {line}");
    assert!(named[2].contains("costly-and-rarely-served"), "lighter severity last: {line}");
}

/// THE TWENTY-ITEM CAP, the same `NAMES_AT_MOST`/`name_cap` mechanism
/// `decay_line`'s and `judgement_debt_line`'s own named lists already
/// share: past twenty, the rest are held back and counted in a tail line
/// - `--full` lifts it, same as it already does for those two.
#[test]
fn teeth_line_caps_the_toothless_list_at_twenty_with_a_tail_and_full_names_them_all() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for n in 0..25 {
            let mut item = rule(&format!("toothless-{n:02}"));
            item.severity = Some(model::item::Severity::Costly);
            legacy_declare(&mut s, &item);
        }
    }
    let capped = teeth_line(&db, false);
    let capped_named = capped.lines().filter(|l| l.starts_with("  toothless: toothless-")).count();
    assert_eq!(capped_named, NAMES_AT_MOST, "must name at most twenty: {capped}");
    assert!(capped.contains("  toothless: and 5 more, not named here"), "{capped}");

    let full = teeth_line(&db, true);
    let full_named = full.lines().filter(|l| l.starts_with("  toothless: toothless-")).count();
    assert_eq!(full_named, 25, "--full must name every one of them: {full}");
    assert!(!full.contains("not named here"), "{full}");
}

/// THE SAME INVARIANT `proof_line_the_bare_no_catch_count_in_its_own_
/// summary_always_equals_its_named_list` pins down for `proof_line`,
/// here for `teeth_line`'s own pair: `heavy - heavy_with_teeth` in the
/// summary sentence and the `toothless` list built alongside it in the
/// same loop. Both new named lists this change added carry the identical
/// risk - a summary and its own list drifting apart - so both get the
/// identical regression test, reading the real claimed number back out
/// of the sentence (`number_before`) rather than hard-coding it.
#[test]
fn teeth_line_the_toothless_count_in_its_own_summary_always_equals_its_named_list() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for n in 0..7 {
            let mut item = rule(&format!("toothless-invariant-{n:02}"));
            item.severity = Some(model::item::Severity::Costly);
            legacy_declare(&mut s, &item);
        }
        // A heavy, armed rule too - a bug that folded the toothed and
        // toothless populations together would inflate the claimed
        // count without inflating the list, and this is what would
        // catch that.
        let mut armed = rule("armed-invariant");
        armed.severity = Some(model::item::Severity::Irreversible);
        armed.check = Some(model::item::Check::Forbidden { literals: vec!["nope".to_string()] });
        legacy_declare(&mut s, &armed);
    }
    // --full: the named list must never be capped, or a real mismatch
    // past the cap would hide behind the tail line instead of failing.
    let line = teeth_line(&db, true);
    let claimed = number_before(&line, " can only inform");
    let named = line.lines().filter(|l| l.starts_with("  toothless:")).count();
    assert_eq!(claimed, named, "the summary count and its own named list must agree: {line}");
    assert_eq!(claimed, 7, "sanity: exactly the seven toothless fixtures, never the armed one: {line}");
}
