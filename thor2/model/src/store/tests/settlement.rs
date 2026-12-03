use super::*;

/// A reason that names the rule's own command settles
/// NOTHING, before or after a check was tried - THOR's trial
/// decides. The same rule on the note track settles.
#[test]
fn a_reason_that_names_the_trigger_no_longer_settles_and_a_note_does() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-n-old", "n")).unwrap();
    let mut heavy = heavy_command_rule("named-heavy", "n");
    heavy.tags = vec![format!(
        "{}an authorised fixture-command-named-heavy run is typed exactly like a wrong one",
        NO_CATCH_ON_COMMAND_REASON_PREFIX
    )];
    declare(&mut store, "s", "l", "a", &heavy).unwrap();
    serve_n(&mut store, "named-heavy", "hook", 1);
    assert!(file_now(&mut store, &eval_report("eval-n-new", "n")).is_err(), "a reason is no answer");
    try_a_check_then_give_it_up(&mut store, &heavy);
    assert!(
        file_now(&mut store, &eval_report("eval-n-new", "n")).is_err(),
        "not after a try either"
    );
    settle_by_naming_the_trigger(&mut store, "named-heavy");
    file_now(&mut store, &eval_report("eval-n-new", "n")).expect("a note verdict settles it");
}

/// The one reader: no label, reason or open point settles a rule
/// any more - not `teeth:proven-guard`, not `teeth:wired-not-proven`, not
/// an old engine's `teeth:informing`/`not-tried`/`refuses-legitimate-use`
/// /`anchor-collapsed`, not a no-literal reason, not an answer-guard tag,
/// and not an open point naming it. Only a current verdict does.
#[test]
fn settlement_ignores_tags_and_reasons() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-w9-old", "w9")).unwrap();
    let labels = [
        TEETH_PROVEN_TAG.to_string(),
        TEETH_WIRED_TAG.to_string(),
        TEETH_INFORMING_TAG.to_string(),
        TEETH_NOT_TRIED_TAG.to_string(),
        TEETH_REFUSES_LEGITIMATE_TAG.to_string(),
        TEETH_ANCHOR_COLLAPSED_TAG.to_string(),
        format!("{NO_LITERAL_REASON_PREFIX}an authorised run of this command reads exactly like a wrong one"),
        format!("{ANSWER_GUARD_TAG_PREFIX}some-rulebook-entry"),
    ];
    let mut ids = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        let mut rule = heavy_command_rule(&format!("labelled-{i}"), "w9");
        rule.text = format!("fixture heavy rule labelled-{i}: never with --force");
        rule.tags = vec![label.clone()];
        rule.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
        legacy(&mut store, &rule);
        serve_n(&mut store, &rule.id, "hook", 1);
        assert!(settlement(&store, &rule.id, None).is_owed(), "{label} settles nothing: {:?}", settlement(&store, &rule.id, None));
        ids.push(rule.id);
    }
    let mut point = open_point("open-labelled", "w9");
    point.text = format!("{} still has to refuse a real --force push", ids.join(", "));
    declare(&mut store, "s", "l", "a", &point).unwrap();
    let err = file_now(&mut store, &eval_report("eval-w9-new", "w9")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    for id in &ids {
        assert!(refusal.problem.contains(&format!("'{id}'")), "an open point carries nothing: {}", refusal.problem);
    }

    // Green: the same rules with a verdict of THOR's trial settle.
    for id in &ids {
        let rule = show(&store, id).unwrap();
        let record = sealed(&rule, RecordedVerdict::RuleWired);
        revise_tried_scoped(&mut store, "s", "l", "a", &rule, &rule, &rule, None, None, Some(&record), None, None).unwrap();
        assert_eq!(settlement(&store, id, None), Settlement::Settled(Settled::Rule { proven: false }));
    }
    file_now(&mut store, &eval_report("eval-w9-new", "w9")).expect("verdicts settle them");
}

/// A verdict counts only while the rule is the one tried: a rewrite of
/// its text makes it owed again, with the reason named.
#[test]
fn settlement_resets_when_the_rule_is_rewritten() {
    let mut store = EventStore::in_memory().unwrap();
    let rule = force_push_rule("rewritten");
    declare_tried(&mut store, &rule, &sealed(&rule, RecordedVerdict::RuleWired));
    assert_eq!(settlement(&store, "rewritten", None), Settlement::Settled(Settled::Rule { proven: false }));
    let mut changed = rule.clone();
    changed.text = "Never run `git push --force`, not even on a branch of your own.".to_string();
    legacy_revise(&mut store, &changed);
    assert_eq!(
        settlement(&store, "rewritten", None),
        Settlement::Owed { why: "its text changed after its last trial".to_string() }
    );
    // Back to the text it was tried with: the same record counts again.
    legacy_revise(&mut store, &rule);
    assert_eq!(settlement(&store, "rewritten", None), Settlement::Settled(Settled::Rule { proven: false }));
}

/// Lowering a heavy rule's severity (a raw fixture event, the shape
/// any bin can write) never takes it out of rot - the severity is part of
/// the fingerprint, so a settled rule is owed again, and an owed one
/// stays owed and stays in the filing's batch, light or not.
#[test]
fn lowering_severity_never_takes_a_rule_out_of_rot() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-ls-old", "ls")).unwrap();
    let mut noted = heavy_command_rule("noted-heavy", "ls");
    noted.tags = vec![];
    declare_noted(&mut store, &noted);
    assert!(!settlement(&store, "noted-heavy", None).is_owed());
    let mut lowered = noted.clone();
    lowered.severity = None;
    legacy_revise(&mut store, &lowered);
    assert_eq!(
        settlement(&store, "noted-heavy", None),
        Settlement::Owed { why: "its severity changed after its last trial".to_string() }
    );

    legacy_thinly_answered(&mut store, "owed-heavy", Some("ls"));
    let mut light = show(&store, "owed-heavy").unwrap();
    light.severity = None;
    legacy_revise(&mut store, &light);
    assert!(settlement(&store, "owed-heavy", None).is_owed());
    let owed: Vec<String> = evaluation_teeth_batch(&store, Some("ls")).unwrap().owed_now.into_iter().map(|(id, _)| id).collect();
    assert!(owed.contains(&"owed-heavy".to_string()) && owed.contains(&"noted-heavy".to_string()), "{owed:?}");
}

/// A file check of a project with no usable registered working copy
/// is settled while that blocker holds - it takes no batch place, since
/// nothing the agent runs settles it - and owed again the moment the
/// project is registered. A contains literal missing from the registered
/// working tree while the default branch still has it blocks the same
/// way, until the tree has it again. A global rule's file check is
/// blocked too, by THOR's blocker for rules with no project.
#[test]
fn a_blocked_rule_is_settled_only_while_its_blocker_holds() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-gamma-old", "gamma")).unwrap();
    let mut rule = heavy_command_rule("gamma-keeps", "gamma");
    rule.text = "NOTES.md must keep the line `keep me`.".to_string();
    rule.tags = vec![];
    rule.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }];
    rule.check = Some(Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() });
    legacy(&mut store, &rule);
    serve_n(&mut store, "gamma-keeps", "hook", 1);
    assert_eq!(
        settlement(&store, "gamma-keeps", None),
        Settlement::Settled(Settled::Blocked(Blocker::NoWorkingCopy { project: "gamma".to_string() }))
    );
    file_now(&mut store, &eval_report("eval-gamma-1", "gamma")).expect("a blocked rule holds no filing");

    // Registered: a real checkout named gamma, NOTES.md committed on main.
    let checkout = dir.path().join("gamma");
    std::fs::create_dir_all(&checkout).unwrap();
    let hooks = dir.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&checkout).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "fixture"]);
    std::fs::write(checkout.join("NOTES.md"), "keep me\nplain line\n").unwrap();
    git(&["add", "NOTES.md"]);
    git(&["commit", "-q", "-m", "notes"]);
    let record = project_record("gamma");
    let body = body_with_root(&canonical_body(&record).unwrap(), checkout.to_str().unwrap(), "2026-09-29T00:00:00Z").unwrap();
    store.append_event("install", "install", INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
    assert!(settlement(&store, "gamma-keeps", None).is_owed(), "registered: owed again");
    let err = file_now(&mut store, &eval_report("eval-gamma-2", "gamma")).unwrap_err();
    assert!(err.to_string().contains("'gamma-keeps'"), "{err}");

    // Mid-change in the owner's checkout: the default branch still has it.
    std::fs::write(checkout.join("NOTES.md"), "plain line\n").unwrap();
    assert_eq!(
        settlement(&store, "gamma-keeps", None),
        Settlement::Settled(Settled::Blocked(Blocker::WorkingTreeDiffers { path: "NOTES.md".to_string() }))
    );
    std::fs::write(checkout.join("NOTES.md"), "keep me\nplain line\n").unwrap();
    assert!(settlement(&store, "gamma-keeps", None).is_owed(), "the tree has it again: owed");

    // A global rule's file check: blocked by THOR's own
    // blocker for rules with no project - never the agent's, and it
    // holds no filing.
    let mut global = rule.clone();
    global.id = "global-keeps".to_string();
    global.project = None;
    legacy(&mut store, &global);
    assert_eq!(settlement(&store, "global-keeps", None), Settlement::Settled(Settled::Blocked(Blocker::global_rules())));

    // A no-project rule whose check names an ABSOLUTE path needs no
    // working copy: it is tried directly, so it is held by no blocker and
    // belongs to no global open point. A relative path keeps the blocker.
    let here = checkout.join("NOTES.md").display().to_string();
    let mut absolute = rule.clone();
    absolute.id = "global-absolute".to_string();
    absolute.project = None;
    absolute.check = Some(Check::PathExists { path: here });
    absolute.text = format!("The file {} stays where the notes live.", absolute.check.as_ref().map(crate::store::check_in_words).unwrap_or_default());
    legacy(&mut store, &absolute);
    assert_eq!(crate::checkout::read_time_blocker(&store, &absolute), None, "an absolute path needs no working copy");
    assert_ne!(
        settlement(&store, "global-absolute", None),
        Settlement::Settled(Settled::Blocked(Blocker::global_rules())),
        "not held in the global open point"
    );
    let mut relative = absolute.clone();
    relative.check = Some(Check::PathExists { path: "NOTES.md".to_string() });
    assert_eq!(crate::checkout::read_time_blocker(&store, &relative), Some(Blocker::global_rules()));
    for path in ["C:/work/x", r"C:\work\x", "//server/share/x", r"\\server\share\x", "/srv/x"] {
        assert!(crate::checkout::is_absolute_path(path), "{path}");
    }
    for path in ["x/y", "NOTES.md", "./x", "../x", "C:x"] {
        assert!(!crate::checkout::is_absolute_path(path), "{path}");
    }
}

/// Retracted, or taken off the rule track: settled; a rule with a note
/// verdict by dispute or with a pending check: settled as such.
#[test]
fn a_retracted_or_archived_rule_and_every_note_shape_are_settled() {
    let mut store = EventStore::in_memory().unwrap();
    legacy_thinly_answered(&mut store, "to-retract", Some("rt"));
    retract(&mut store, "s", "l", "a", "to-retract", "fixture-command-to-retract no longer exists", None).unwrap();
    assert_eq!(settlement(&store, "to-retract", None), Settlement::Settled(Settled::Retracted));

    let mut report = heavy_command_rule("now-a-report", "rt");
    report.kind = Kind::Report;
    report.bindings = vec![];
    report.severity = None;
    report.tags = vec![];
    legacy(&mut store, &report);
    assert_eq!(settlement(&store, "now-a-report", None), Settlement::Settled(Settled::OffTheRuleTrack));

    let mut disputed = heavy_command_rule("disputed", "rt");
    disputed.tags = vec![];
    let mut fields = trial_fields(&disputed, RecordedVerdict::Note);
    fields.disputes.legitimate_calls = vec!["fixture-command-disputed --dry-run".to_string()];
    fields.pending = Some(PendingCheck {
        check: Check::Contains { path: "NOTES.md".to_string(), literal: "x".to_string() },
        why: PendingWhy::NoWorkingCopy,
    });
    declare_tried(&mut store, &disputed, &TrialRecord::seal(fields));
    assert_eq!(
        settlement(&store, "disputed", None),
        Settlement::Settled(Settled::Note { pending: Some(PendingWhy::NoWorkingCopy), by_dispute: true })
    );
}

/// UPDATED FOR CHANGE 3, REVERSED ON PURPOSE - see
/// `teeth_batch_since`'s own doc comment, "THE BATCH MUST ALSO REACH A
/// RULE THAT NEVER FIRES". An unfired heavy rule must hold up filing like a
/// rule that fired and is owed - it fills a place from the second pool -
/// or about half of all heavy rules would stay permanently unreachable by
/// any evaluation.
#[test]
fn a_heavy_rule_that_never_fired_since_the_previous_report_now_fills_a_place() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-t-old", "t")).unwrap();
    // Declared after the previous report and never served at all.
    declare(&mut store, "s", "l", "a", &heavy_command_rule("never-fired", "t")).unwrap();

    let err = file_now(&mut store, &eval_report("eval-t-new", "t")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("never-fired"), "{}", refusal.problem);
    assert!(refusal.problem.contains("did not fire since the previous report"), "{}", refusal.problem);

    settle_by_naming_the_trigger(&mut store, "never-fired");
    file_now(&mut store, &eval_report("eval-t-newer", "t")).expect("settled, so it fills its place cleanly");
}

/// An open point an agent filed (a legacy point) holds no
/// filing - not when it is older than the previous report, not when it
/// was never closed or carried.
#[test]
fn a_legacy_open_point_holds_no_filing() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &open_point("open-u-1", "u")).unwrap();
    file_now(&mut store, &eval_report("eval-u-1", "u")).unwrap();
    file_now(&mut store, &eval_report("eval-u-2", "u")).expect("a legacy open point holds no filing");
    let points = open_points(&store, Some("u")).unwrap();
    assert_eq!(points.len(), 1);
    assert!(!points[0].machine, "filed by an agent: legacy");

    retract(&mut store, "s", "l", "a", "open-u-1", "resolved during the next evaluation", None).expect("a legacy point is still closed by a retraction");
    assert!(open_points(&store, Some("u")).unwrap().is_empty());
}

#[test]
fn open_point_carried_count_reads_the_tag_and_defaults_to_zero() {
    assert_eq!(open_point_carried_count(&[]), 0);
    assert_eq!(open_point_carried_count(&["open-point".to_string()]), 0);
    assert_eq!(open_point_carried_count(&["carried:1".to_string()]), 1);
    assert_eq!(open_point_carried_count(&["carried:2".to_string()]), 2);
    assert_eq!(open_point_carried_count(&["carried:not-a-number".to_string()]), 0);
}

#[test]
fn open_points_lists_only_the_named_projects_own_points_oldest_first() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &open_point("open-x-1", "x")).unwrap();
    declare(&mut store, "s", "l", "a", &open_point("open-x-2", "x")).unwrap();
    declare(&mut store, "s", "l", "a", &open_point("open-y-1", "y")).unwrap();

    let points = open_points(&store, Some("x")).unwrap();
    assert_eq!(points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["open-x-1", "open-x-2"]);
    assert!(points.iter().all(|p| p.carried == 0 && !p.machine));

    // THOR's own point, written later, still leads the list.
    let blocker = Blocker::NoWorkingCopy { project: "x".to_string() };
    let actor = SystemActor::new(EVAL_MACHINE_ACTOR);
    write_machine_point(&mut store, actor, "sess", "x", &blocker, "fixture machine point text").unwrap().expect("written");
    let points = open_points(&store, Some("x")).unwrap();
    assert_eq!(
        points.iter().map(|p| (p.id.as_str(), p.machine)).collect::<Vec<_>>(),
        vec![("open-no-working-copy-x", true), ("open-x-1", false), ("open-x-2", false)]
    );
    assert_eq!((points[0].subject.as_deref(), points[0].blocker.as_deref()), (Some("x"), Some("no-working-copy")));
}

/// THOR's own open point: written once, left alone when nothing changed,
/// revised when its text did, closed with a derived reason, and re-opened
/// on the same id when the blocker is back - by `eval-machine` only.
#[test]
fn a_machine_point_is_written_closed_and_reopened_by_eval_machine_only() {
    let mut store = EventStore::in_memory().unwrap();
    let blocker = Blocker::WorkingTreeDiffers { path: "docs/NOTES.md".to_string() };
    let machine = || SystemActor::new(EVAL_MACHINE_ACTOR);
    let id = machine_point_id("Acme Demo", &blocker);
    assert_eq!(id, "open-working-tree-differs-acme-demo-docs-notes-md");

    let created = write_machine_point(&mut store, machine(), "sess", "Acme Demo", &blocker, "first text").unwrap().expect("created");
    assert_eq!((created.kind, created.actor.as_str(), created.session_id.as_str()), (EventKind::FactCreated, EVAL_MACHINE_ACTOR, "sess"));
    let item = show(&store, &id).unwrap();
    assert_eq!(item.tags, vec!["open-point".to_string(), "about:docs/NOTES.md".to_string(), "blocker:working-tree-differs".to_string()]);
    assert!(is_machine_point(&store, &id).unwrap());
    assert!(write_machine_point(&mut store, machine(), "sess", "Acme Demo", &blocker, "first text").unwrap().is_none(), "same text: nothing written");
    let revised = write_machine_point(&mut store, machine(), "sess", "Acme Demo", &blocker, "second text").unwrap().expect("revised");
    assert_eq!(revised.kind, EventKind::FactRevised);

    // Nobody else writes on it: not a retract, not a revise, not a create.
    let err = retract(&mut store, "s", "l", "mcp", &id, "closing it by hand", None).unwrap_err().to_string();
    assert!(err.contains("this open point is THOR's own") && err.contains("closes itself when its subject settles"), "{err}");
    let err = declare(&mut store, "s", "l", "mcp", &open_point("open-no-working-copy-acme", "acme")).unwrap_err().to_string();
    assert!(err.contains("THOR's own"), "{err}");
    assert!(write_machine_point(&mut store, SystemActor::new("retest"), "sess", "Acme Demo", &blocker, "x").is_err());

    let closed = retract_machine_point(&mut store, machine(), "sess", &id, "docs/NOTES.md holds the literal again").unwrap();
    assert_eq!(closed.map(|e| e.kind), Some(EventKind::FactRetracted));
    assert!(!is_machine_point(&store, &id).unwrap() && open_points(&store, Some("Acme Demo")).unwrap().is_empty());
    assert!(retract_machine_point(&mut store, machine(), "sess", &id, "again").unwrap().is_none(), "not live: nothing written");

    let reopened = write_machine_point(&mut store, machine(), "sess", "Acme Demo", &blocker, "third text").unwrap().expect("re-opened");
    assert_eq!(reopened.kind, EventKind::FactRevised);
    assert_eq!(show(&store, &id).unwrap().text, "third text");
    assert!(is_machine_point(&store, &id).unwrap());
    let listed = open_points(&store, Some("Acme Demo")).unwrap();
    assert_eq!(listed.iter().map(|p| (p.id.as_str(), p.machine)).collect::<Vec<_>>(), vec![(id.as_str(), true)], "live again, on the same id");
    assert_eq!(
        store.get_events_by_entity(&id).unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(),
        vec![EventKind::FactCreated, EventKind::FactRevised, EventKind::FactRetracted, EventKind::FactRevised],
        "its history shows every time the blocker held and lifted"
    );
}

/// A rule is held only by a blocker THOR itself found. An
/// open point an agent filed about it settles nothing; neither does a
/// Report that merely looks like THOR's point. And for one evaluation the
/// blocker counts only when its machine pass found it AT THE START.
#[test]
fn only_a_machine_blocker_settles_a_rule() {
    let mut store = EventStore::in_memory().unwrap();
    // A rule with no verdict, and an agent-filed open point naming it.
    legacy_thinly_answered(&mut store, "mb-rule", Some("mb"));
    let mut point = open_point("open-mb-rule", "mb");
    point.text = "mb-rule still needs a real call, later.".to_string();
    declare(&mut store, "s", "l", "a", &point).unwrap();
    assert!(settlement(&store, "mb-rule", None).is_owed(), "an agent-filed open point settles nothing");

    // The same, shaped like THOR's own point and written raw by another
    // actor (what an older binary could have left): not a machine point.
    let blocker = Blocker::NoWorkingCopy { project: "mb".to_string() };
    let forged = Item { id: machine_point_id("mb", &blocker), tags: machine_point_tags(&blocker), ..point.clone() };
    let body = serde_json::to_string(&forged).unwrap();
    store.append_event("s", "l", "a", EventKind::FactCreated, &forged.id, None, &body).unwrap();
    assert!(!is_machine_point(&store, &forged.id).unwrap());
    assert!(open_points(&store, Some("mb")).unwrap().iter().all(|p| !p.machine));
    assert!(settlement(&store, "mb-rule", None).is_owed());

    // A file check in a project with no registered working copy: held by
    // the machine's own blocker, read from the registration.
    let mut rule = heavy_command_rule("mb-file", "mb");
    rule.text = "NOTES.md must keep the line `keep me`.".to_string();
    rule.tags = vec![];
    rule.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }];
    rule.check = Some(Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() });
    legacy(&mut store, &rule);
    assert_eq!(settlement(&store, "mb-file", None), Settlement::Settled(Settled::Blocked(blocker.clone())));

    // For one evaluation: blocked only when its pass found it blocked.
    let first = record_start_only(&mut store, "mb-session", "mb");
    let unseen = decide_start(&mut store, &first, vec![], 0, vec![], vec![]);
    assert!(settlement(&store, "mb-file", Some(&unseen)).is_owed(), "the pass never found it blocked");
    let second = record_start_only(&mut store, "mb-session-2", "mb");
    let items = vec![machine_item("mb-file", MachineOutcome::Blocked, "blocked: 'mb' has no registered working copy", Some(&blocker))];
    let seen = decide_start(&mut store, &second, vec![], 0, vec![], items);
    assert_eq!(settlement(&store, "mb-file", Some(&seen)), Settlement::Settled(Settled::Blocked(blocker)));
    file_in(&mut store, &eval_report("eval-mb-1", "mb"), &seen).expect("a rule held by the machine's blocker holds no filing");
}

/// A blocker that held at one evaluation's start and no longer holds:
/// the rule is the next start's to decide - in that start's batch when it
/// needs the agent - and it holds that filing until it has a verdict.
#[test]
fn a_blocker_that_stopped_holding_puts_the_rule_in_the_next_batch() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut rule = heavy_command_rule("bs-keeps", "gamma");
    rule.text = "NOTES.md must keep its first line.".to_string();
    rule.tags = vec![];
    rule.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }];
    rule.check = Some(Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() });
    legacy(&mut store, &rule);
    let blocker = Blocker::NoWorkingCopy { project: "gamma".to_string() };

    let first = record_start_only(&mut store, "bs-session-1", "gamma");
    let items = vec![machine_item("bs-keeps", MachineOutcome::Blocked, "blocked: no registered working copy", Some(&blocker))];
    let first = decide_start(&mut store, &first, vec![], 0, vec![], items);
    assert_eq!(settlement(&store, "bs-keeps", Some(&first)), Settlement::Settled(Settled::Blocked(blocker.clone())));
    file_in(&mut store, &eval_report("eval-gamma-1", "gamma"), &first).expect("blocked at the start: not this filing's");

    // The project gets registered: the blocker no longer holds.
    let checkout = dir.path().join("gamma");
    std::fs::create_dir_all(checkout.join(".git")).unwrap();
    std::fs::write(checkout.join("NOTES.md"), "keep me\nplain line\n").unwrap();
    let record = project_record("gamma");
    let body = body_with_root(&canonical_body(&record).unwrap(), checkout.to_str().unwrap(), "2026-09-29T00:00:00Z").unwrap();
    store.append_event("install", "install", INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
    assert!(settlement(&store, "bs-keeps", None).is_owed(), "registered: owed again, read now");
    assert_eq!(
        settlement(&store, "bs-keeps", Some(&first)),
        Settlement::Settled(Settled::Blocked(blocker)),
        "the first evaluation is judged by what held at ITS start"
    );

    // The next start tries it for real; here its text does not name the
    // literal, so it needs the agent: it is on that start's A4 list.
    let second = record_start_only(&mut store, "bs-session-2", "gamma");
    let items = vec![machine_item("bs-keeps", MachineOutcome::A4Only, "A4: 'keep me' not named in the text", None)];
    let second = decide_start(&mut store, &second, vec![], 0, vec!["bs-keeps".to_string()], items);
    assert_eq!(settlement(&store, "bs-keeps", Some(&second)), Settlement::Owed { why: "A4: 'keep me' not named in the text".to_string() });
    let err = file_in(&mut store, &eval_report("eval-gamma-2", "gamma"), &second).unwrap_err().to_string();
    assert!(err.contains("'bs-keeps'") && err.contains("A4: 'keep me' not named in the text"), "{err}");

    // A verdict written after that start - by the evaluating session's
    // own attested call - settles it.
    let settled = settle_by_naming_the_trigger(&mut store, "bs-keeps");
    attest(&mut store, "bs-session-2", "bs-keeps", settled.seq);
    assert!(!settlement(&store, "bs-keeps", Some(&second)).is_owed());
    file_in(&mut store, &eval_report("eval-gamma-2", "gamma"), &second).expect("decided since the start");
}

/// While THOR's machine pass has not finished - the start record
/// holds no batch - nothing can be filed, and the refusal says to end the
/// turn once.
#[test]
fn filing_is_refused_while_the_start_record_holds_no_batch() {
    let mut store = EventStore::in_memory().unwrap();
    let pending = record_start_only(&mut store, "sd-session", "sd");
    assert!(!pending.frozen.decided());
    let err = file_in(&mut store, &eval_report("eval-sd-1", "sd"), &pending).unwrap_err().to_string();
    assert!(err.contains(STILL_DECIDING), "{err}");
    assert!(show(&store, "eval-sd-1").is_err(), "nothing stored");

    let decided = decide_start(&mut store, &pending, vec![], 0, vec![], vec![]);
    assert_eq!(open_evaluation_start(&store, "sd-session", "sd"), Some(decided.clone()), "read back with its batch");
    file_in(&mut store, &eval_report("eval-sd-1", "sd"), &decided).expect("the batch is written and empty: it files");
    let actor = SystemActor::new(EVAL_MACHINE_ACTOR);
    assert!(
        record_evaluation_batch(&mut store, actor, &decided, "again", vec![], 0, vec![], MachinePass::default()).is_err(),
        "an evaluation's lists are written once"
    );
}

/// G: an open point is closed by a retraction with a reason,
/// never by revising its tag away or its carry count down.
#[test]
fn an_open_point_cannot_lose_its_tag_or_its_carry_by_revise() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &open_point("open-h-1", "hh")).unwrap();
    let existing = show(&store, "open-h-1").unwrap();
    let mut untagged = existing.clone();
    untagged.tags = vec!["from-report:eval-hh-1".to_string()];
    assert!(revise(&mut store, "s", "l", "a", &existing, &untagged).is_err(), "dropping the tag must be refused");

    let mut carried = existing.clone();
    carried.tags.push(format!("{OPEN_POINT_CARRIED_PREFIX}1"));
    revise(&mut store, "s", "l", "a", &existing, &carried).unwrap();
    let now = show(&store, "open-h-1").unwrap();
    let mut uncarried = now.clone();
    uncarried.tags.retain(|t| !t.starts_with(OPEN_POINT_CARRIED_PREFIX));
    assert!(revise(&mut store, "s", "l", "a", &now, &uncarried).is_err(), "lowering the carry must be refused");
}
