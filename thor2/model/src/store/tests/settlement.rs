use super::*;

/// A reason that names the rule's own command settles
/// NOTHING, before or after a check was tried (K14) - THOR's trial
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

/// D8: lowering a heavy rule's severity (a raw fixture event, the shape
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
    let owed: Vec<String> = evaluation_teeth_batch(&store, Some("ls")).owed_now.into_iter().map(|(id, _)| id).collect();
    assert!(owed.contains(&"owed-heavy".to_string()) && owed.contains(&"noted-heavy".to_string()), "{owed:?}");
}

/// F9: a file check of a project with no usable registered working copy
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
    let points = open_points(&store, Some("u"));
    assert_eq!(points.len(), 1);
    assert!(!points[0].machine, "filed by an agent: legacy");

    retract(&mut store, "s", "l", "a", "open-u-1", "resolved during the next evaluation", None).expect("a legacy point is still closed by a retraction");
    assert!(open_points(&store, Some("u")).is_empty());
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

    let points = open_points(&store, Some("x"));
    assert_eq!(points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["open-x-1", "open-x-2"]);
    assert!(points.iter().all(|p| p.carried == 0 && !p.machine));

    // THOR's own point, written later, still leads the list.
    let blocker = Blocker::NoWorkingCopy { project: "x".to_string() };
    let actor = SystemActor::new(EVAL_MACHINE_ACTOR);
    write_machine_point(&mut store, actor, "sess", "x", &blocker, "fixture machine point text").unwrap().expect("written");
    let points = open_points(&store, Some("x"));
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
    assert!(is_machine_point(&store, &id));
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
    assert!(!is_machine_point(&store, &id) && open_points(&store, Some("Acme Demo")).is_empty());
    assert!(retract_machine_point(&mut store, machine(), "sess", &id, "again").unwrap().is_none(), "not live: nothing written");

    let reopened = write_machine_point(&mut store, machine(), "sess", "Acme Demo", &blocker, "third text").unwrap().expect("re-opened");
    assert_eq!(reopened.kind, EventKind::FactRevised);
    assert_eq!(show(&store, &id).unwrap().text, "third text");
    assert!(is_machine_point(&store, &id));
    let listed = open_points(&store, Some("Acme Demo"));
    assert_eq!(listed.iter().map(|p| (p.id.as_str(), p.machine)).collect::<Vec<_>>(), vec![(id.as_str(), true)], "live again, on the same id");
    assert_eq!(
        store.get_events_by_entity(&id).unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(),
        vec![EventKind::FactCreated, EventKind::FactRevised, EventKind::FactRetracted, EventKind::FactRevised],
        "its history shows every time the blocker held and lifted"
    );
}

/// K10: a rule is held only by a blocker THOR itself found. An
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
    assert!(!is_machine_point(&store, &forged.id));
    assert!(open_points(&store, Some("mb")).iter().all(|p| !p.machine));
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

/// F10: while THOR's machine pass has not finished - the start record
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

/// D: an evaluation report already filed for ANOTHER
/// project, moved onto this one, is a filing for this one - through both
/// revise doors.
#[test]
fn moving_a_filed_report_to_another_project_is_held_to_that_projects_filing_gate() {
    let mut store = EventStore::in_memory().unwrap();
    legacy_thinly_answered(&mut store, "unboxed-d", Some("dd"));
    serve_n(&mut store, "unboxed-d", "hook", 1);
    file_now(&mut store, &eval_report("eval-elsewhere", "other")).unwrap();

    let filed = show(&store, "eval-elsewhere").unwrap();
    let mut moved = filed.clone();
    moved.project = Some("dd".to_string());
    // Through a door with no filing context: refused outright.
    let err = revise(&mut store, "s", "l", "a", &filed, &moved).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("not coming through a THOR tool call"), "{}", refusal.problem);

    // With the context of an evaluation of 'dd': held to that project's
    // own lists, which hold the owed rule.
    let start = record_start(&mut store, "s", "dd");
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap();
    let err = revise_because_scoped(&mut store, "s", "l", "a", &filed, &moved, &filed, None, Some(&ctx)).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("no current verdict from THOR's trial"), "the assistant's own revise door too: {}", refusal.problem);
    assert_eq!(show(&store, "eval-elsewhere").unwrap().project.as_deref(), Some("other"), "nothing moved");
}

/// D, the other half: adding the tag through the assistant's own door
/// (`revise_because`) is a filing too - it never ran the gate at all.
#[test]
fn tagging_a_report_through_the_assistants_revise_door_is_gated() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-e", "ee"));
    serve_n(&mut store, "owed-e", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    let mut plain = eval_report("plain-e", "ee");
    plain.tags = vec!["notes".to_string()];
    declare(&mut store, "s", "l", "a", &plain).unwrap();
    let mut tagged = plain.clone();
    tagged.tags.push(EVALUATION_REPORT_TAG.to_string());
    // Even with the filing context of an open evaluation: the owed
    // verdict on its list refuses this filing like any other.
    let start = record_start(&mut store, "s", "ee");
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap();
    let err = revise_because_scoped(&mut store, "s", "l", "a", &plain, &tagged, &plain, None, Some(&ctx)).unwrap_err();
    assert!(err.to_string().contains("'owed-e'"), "{err}");
}

/// E: a heavy rule is not retracted on a reason that fits
/// any rule; one that names what changed about it goes through.
#[test]
fn a_heavy_rule_needs_a_reason_about_itself_to_be_retracted() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s", "l", "a", &item).unwrap();
    assert!(retract(&mut store, "s", "l", "a", &item.id, "no longer relevant for this project", None).is_err());
    retract(&mut store, "s", "l", "a", &item.id, "config/app.toml no longer exists", None).unwrap();
}

/// N4: retracting a rule whose check bites is refused unless the reason
/// names a live successor whose check covers it.
#[test]
fn n4_a_retract_may_not_lose_a_check_that_bites_without_a_covering_survivor() {
    let mut store = EventStore::in_memory().unwrap();
    let mut proven = wired_forbidden("n4-proven", "p", "--force");
    proven.severity = None;
    proven.text = "Never push with --force.".to_string();
    proven.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
    declare_tried(&mut store, &proven, &sealed(&proven, RecordedVerdict::RuleWired));
    let mut note = heavy_command_rule("n4-note", "p");
    note.severity = None;
    note.tags = vec![];
    note.check = None;
    note.text = "Pushes go through the release script.".to_string();
    note.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
    legacy(&mut store, &note);

    // Refused: a generic reason, and a survivor that carries no check.
    let err = retract(&mut store, "s", "l", "a", "n4-proven", "folded into the release note", None).unwrap_err().to_string();
    assert!(err.contains("loses") || err.contains("lose that check"), "{err}");
    assert!(err.contains("mcp__thor__revise(id: \"<the survivor's id>\"") && err.contains("--force"), "{err}");
    let err = retract(&mut store, "s", "l", "a", "n4-proven", "folded into 'n4-note'", None).unwrap_err().to_string();
    assert!(err.contains("names no live item whose check covers it"), "{err}");
    assert!(show(&store, "n4-proven").is_ok(), "nothing was retracted");

    // A survivor with a NARROWER literal set does not cover it.
    let mut narrow = wired_forbidden("n4-narrow", "p", "--no-verify");
    narrow.severity = None;
    narrow.text = "Never commit with --no-verify.".to_string();
    narrow.bindings = proven.bindings.clone();
    declare_tried(&mut store, &narrow, &sealed(&narrow, RecordedVerdict::RuleWired));
    assert!(retract(&mut store, "s", "l", "a", "n4-proven", "folded into 'n4-narrow'", None).is_err());

    // Allowed: the survivor carries the same check and the reason names it.
    let mut survivor = wired_forbidden("n4-survivor", "p", "--force");
    survivor.severity = None;
    survivor.text = "Never push with --force (kept here).".to_string();
    survivor.bindings = proven.bindings.clone();
    declare_tried(&mut store, &survivor, &sealed(&survivor, RecordedVerdict::RuleWired));
    retract(&mut store, "s", "l", "a", "n4-proven", "folded into 'n4-survivor'", None).expect("a covering survivor");
}

/// P15: a rule the owner takes down in his own words is retracted in ONE call,
/// although its check bites and no survivor carries it; the refusal for anyone
/// else names that one call.
#[test]
fn a_retract_on_the_owners_words_needs_no_survivor_for_the_check() {
    let mut store = EventStore::in_memory().unwrap();
    let mut proven = wired_forbidden("p15-proven", "p", "--force");
    proven.severity = None;
    proven.text = "Never push with --force.".to_string();
    proven.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
    declare_tried(&mut store, &proven, &sealed(&proven, RecordedVerdict::RuleWired));
    let err = retract(&mut store, "s", "l", "a", "p15-proven", "the owner said to remove it", None).unwrap_err().to_string();
    assert!(err.contains("one retract is enough") && err.contains("whole message"), "{err}");
    assert!(show(&store, "p15-proven").is_ok(), "nothing was retracted");
    retract_on_owner_words(&mut store, "s", "l", "a", "p15-proven", "the owner said: \"remove it\"", None).expect("his words are the decision");
    assert!(show(&store, "p15-proven").is_err(), "retracted in one call");
}

/// N4, file checks: a rule with a biting `contains` check on a file in a
/// registered working copy is refused on retract unless a survivor carries
/// the same file and literal (the qwen.mjs case).
#[test]
fn n4_a_contains_check_on_a_registered_file_needs_a_survivor_with_the_same_file_and_literal() {
    let dir = tempfile::tempdir().unwrap();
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
    std::fs::write(checkout.join("qwen.mjs"), "const model = 'qwen';\nkeep me\n").unwrap();
    git(&["add", "qwen.mjs"]);
    git(&["commit", "-q", "-m", "qwen"]);
    let mut store = EventStore::in_memory().unwrap();
    let record = project_record("gamma");
    let body = body_with_root(&canonical_body(&record).unwrap(), checkout.to_str().unwrap(), "2026-09-29T00:00:00Z").unwrap();
    store.append_event("install", "install", INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();

    let make = |id: &str, text: &str, literal: &str| {
        let mut item = heavy_command_rule(id, "gamma");
        item.severity = None;
        item.tags = vec![];
        item.text = text.to_string();
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "qwen.mjs".to_string() }];
        item.check = Some(Check::Contains { path: "qwen.mjs".to_string(), literal: literal.to_string() });
        item
    };
    let guard = make("n4-file-guard", "qwen.mjs keeps the line `keep me` for the runner.", "keep me");
    declare_tried(&mut store, &guard, &sealed(&guard, RecordedVerdict::RuleWired));

    // Refused: a generic reason, with the revise that carries the check over.
    let err = retract(&mut store, "s", "l", "a", "n4-file-guard", "folded into the model note", None).unwrap_err().to_string();
    assert!(err.contains("names no live item whose check covers it"), "{err}");
    assert!(err.contains("check_path") && err.contains("qwen.mjs") && err.contains("keep me"), "the revise names the file and literal: {err}");
    assert!(show(&store, "n4-file-guard").is_ok(), "nothing was retracted");

    // A survivor on the same file with ANOTHER literal does not cover it.
    let other = make("n4-file-other", "qwen.mjs keeps the line `const model` too.", "const model");
    declare_tried(&mut store, &other, &sealed(&other, RecordedVerdict::RuleWired));
    assert!(retract(&mut store, "s", "l", "a", "n4-file-guard", "folded into 'n4-file-other'", None).is_err());

    // Allowed: the survivor carries the same file and literal.
    let same = make("n4-file-same", "qwen.mjs also keeps `keep me`, in the survivor.", "keep me");
    declare_tried(&mut store, &same, &sealed(&same, RecordedVerdict::RuleWired));
    retract(&mut store, "s", "l", "a", "n4-file-guard", "folded into 'n4-file-same'", None).expect("a covering survivor");

    // A check that cannot run now (the file is gone) is not a biting check.
    std::fs::remove_file(checkout.join("qwen.mjs")).unwrap();
    retract(&mut store, "s", "l", "a", "n4-file-same", "the file is gone, nothing left to guard", None).expect("a dead check retracts as before");
}

/// A note, and a rule with no check, retract exactly as before.
#[test]
fn n4_retracting_a_note_or_a_rule_without_a_biting_check_is_unchanged() {
    let mut store = EventStore::in_memory().unwrap();
    let mut note = heavy_command_rule("n4-plain", "p");
    note.severity = None;
    note.tags = vec![];
    note.check = None;
    legacy(&mut store, &note);
    retract(&mut store, "s", "l", "a", "n4-plain", "stale, the deploy moved to CI", None).expect("a note retracts freely");

    // A legacy rule whose check no trial has decided bites nothing yet.
    let mut undecided = wired_forbidden("n4-undecided", "p", "--force");
    undecided.severity = None;
    legacy(&mut store, &undecided);
    retract(&mut store, "s", "l", "a", "n4-undecided", "stale, the deploy moved to CI", None).expect("no biting check, no block");
}

fn wired_forbidden(id: &str, project: &str, literal: &str) -> Item {
    let mut item = heavy_command_rule(id, project);
    item.tags = vec![TEETH_WIRED_TAG.to_string()];
    item.check = Some(Check::Forbidden { literals: vec![literal.to_string()] });
    item
}

/// A heavy Rule anchored to a file, carrying a `Contains` check on it -
/// the one kind `probe_both_sides_settle` may settle from a probe alone
/// (see that function's own doc comment). The binding is a `Path`, not
/// the `Command` `heavy_command_rule` starts from, so a fixture built
/// from this one is never mistaken for a command-anchored rule by
/// anything that reads `item.bindings`.
fn wired_contains(id: &str, project: &str, path: &str, literal: &str) -> Item {
    let mut item = heavy_command_rule(id, project);
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }];
    item.tags = vec![TEETH_WIRED_TAG.to_string()];
    item.check = Some(Check::Contains { path: path.to_string(), literal: literal.to_string() });
    item
}

/// A Claude Code session id, the shape `serve::attest` requires.
const REAL_SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

fn refused_in(store: &mut EventStore, session: &str, id: &str, target: &str) -> i64 {
    let body = serde_json::json!({"at": "2026-09-27T00:00:00Z", "target": target, "tool_use_id": "toolu_fixture"})
        .to_string();
    store.append_event(session, session, "hook", EventKind::GateRefused, id, None, &body).unwrap().seq
}

fn served_in(store: &mut EventStore, session: &str, id: &str) {
    store.append_event(session, session, "hook", EventKind::ItemServed, id, None, "{}").unwrap();
}

/// A refusal on record settles NOTHING - not an unverified one,
/// not one whose verification says no, and not even one verified as
/// field evidence from the session's own transcript. A refusal only sets
/// the "proven" label of a trial; the rule is settled by the trial's
/// verdict.
#[test]
fn no_refusal_settles_anything_attested_or_not() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-bit-old", "bit")).unwrap();
    legacy(&mut store, &wired_forbidden("bit-rule", "bit", "--force"));
    served_in(&mut store, REAL_SESSION, "bit-rule");
    let seq = refused_in(&mut store, REAL_SESSION, "bit-rule", "fixture-command-bit-rule --force");
    assert!(settlement(&store, "bit-rule", None).is_owed(), "unverified");
    attested(&mut store, REAL_SESSION, "bit-rule", seq, true);
    assert_eq!(attested_field_refusals(&store.get_all_events().unwrap()), HashSet::from([seq]));
    assert!(settlement(&store, "bit-rule", None).is_owed(), "verified as field evidence, still no verdict");
    let err = file_now(&mut store, &eval_report("eval-bit-new", "bit")).unwrap_err();
    assert!(err.to_string().contains("'bit-rule'"), "{err}");

    // A refusal under a non-hook actor, and one from a session with no
    // other activity, are the same: nothing.
    refused_in(&mut store, "lonely", "bit-rule", "fixture-command-bit-rule --force");
    store
        .append_event("s", "l", "probe", EventKind::GateRefused, "bit-rule", None, &serde_json::json!({"target": "x --force"}).to_string())
        .unwrap();
    assert!(settlement(&store, "bit-rule", None).is_owed());

    // Green: the trial's verdict settles it.
    let rule = show(&store, "bit-rule").unwrap();
    let mut named = rule.clone();
    named.text = "fixture heavy rule bit-rule: never with --force".to_string();
    revise_tried_scoped(&mut store, "s", "l", "a", &rule, &named, &rule, None, None, Some(&sealed(&named, RecordedVerdict::RuleWired)), None, None)
        .unwrap();
    file_now(&mut store, &eval_report("eval-bit-new", "bit")).expect("the verdict settles it");
}

/// The writer of a verification: only THOR's attester, once per refusal.
/// A second verification of the same refusal appends nothing, and any
/// other system actor is refused before anything is read.
#[test]
fn a_refusal_verification_is_recorded_by_the_attester_once() {
    let mut store = EventStore::in_memory().unwrap();
    let before = store.get_all_events().unwrap().len();
    let first = record_refusal_verification(&mut store, REAL_SESSION, SystemActor::new(ATTESTER_ACTOR), "r", 7, true, "held")
        .unwrap();
    assert!(first.is_some());
    let again = record_refusal_verification(&mut store, REAL_SESSION, SystemActor::new(ATTESTER_ACTOR), "r", 7, false, "no")
        .unwrap();
    assert!(again.is_none(), "a refusal is verified once");
    let wrong = record_refusal_verification(&mut store, REAL_SESSION, SystemActor::new("retest"), "r", 8, true, "x");
    assert!(matches!(wrong, Err(WriteError::Refused(_))), "{wrong:?}");
    let events = store.get_all_events().unwrap();
    assert_eq!(events.len(), before + 1);
    let verdicts = recorded_refusal_verdicts(&events);
    assert_eq!(verdicts.get(&7), Some(&(true, "held".to_string())));
    assert_eq!(attested_field_refusals(&events), HashSet::from([7]));
}

/// A verification written raw under any other actor is never read.
#[test]
fn only_the_attester_s_verdicts_are_read() {
    let mut store = EventStore::in_memory().unwrap();
    let body = serde_json::json!({"refusal_seq": 3, "field": true, "why": "forged"}).to_string();
    store.append_event("s", "s", "hook", EventKind::GateStoodAside, "r", None, &body).unwrap();
    assert!(attested_field_refusals(&store.get_all_events().unwrap()).is_empty());
}

/// The trial's store holds exactly the item, as written, and nothing else.
#[test]
fn one_item_store_holds_exactly_the_item_as_written() {
    let item = force_push_rule("solo");
    let store = one_item_store(&item).unwrap();
    assert_eq!(show(&store, "solo").unwrap(), item);
    assert_eq!(store.get_all_events().unwrap().len(), 1);
    assert!(store.item_binding_projection_current());
}

/// R9.10: an event of the retired probe (actor `teeth-probe`, both of its
/// sides holding - the receipt shape it wrote) settles nothing,
/// on a contains check too, and is never field evidence.
#[test]
fn a_probe_event_is_never_field_evidence() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-co-old", "co")).unwrap();
    // Registered, its file holding the literal, so no blocker holds it
    // (a missing working copy, or no project at all would
    // settle it as blocked): owed, and a probe changes nothing about that.
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("co");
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
    std::fs::write(checkout.join("NOTES.md"), "keep me
").unwrap();
    git(&["add", "NOTES.md"]);
    git(&["commit", "-q", "-m", "notes"]);
    let record = project_record("co");
    let body = body_with_root(&canonical_body(&record).unwrap(), checkout.to_str().unwrap(), "2026-09-29T00:00:00Z").unwrap();
    store.append_event("install", "install", INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
    let rule = wired_contains("co-rule", "co", "NOTES.md", "keep me");
    legacy(&mut store, &rule);
    serve_n(&mut store, "co-rule", "hook", 1);
    for kind in [EventKind::GateRefused, EventKind::GateStoodAside] {
        store
            .append_event(
                "probe-session",
                "probe-session",
                TEETH_PROBE_ACTOR,
                kind,
                "co-rule",
                None,
                &serde_json::json!({
                    "at": "2026-09-27T00:00:00Z",
                    "target": "probe-teeth co-rule",
                    "forbidden_holds": true,
                    "clean_holds": true,
                })
                .to_string(),
            )
            .unwrap();
    }
    assert!(attested_field_refusals(&store.get_all_events().unwrap()).is_empty(), "never field evidence");
    assert!(settlement(&store, "co-rule", None).is_owed(), "{:?}", settlement(&store, "co-rule", None));
    let err = file_now(&mut store, &eval_report("eval-co-new", "co")).unwrap_err();
    assert!(err.to_string().contains("'co-rule'"), "the filing stays refused: {err}");
}

/// The filing refusal names the one command that decides each rule, on
/// the very store the refusing process has open (F7), and nothing that
/// no longer settles anything.
/// C3b E1: the printed retest command is the shell-neutral form the
/// evaluation routine's `allowed-tools` entry allows - forward slashes, no
/// `&` - and it always starts with that entry's own text, with or without
/// a space in a path.
#[test]
fn the_retest_command_is_the_form_its_allow_entry_allows() {
    for (program, db) in [
        ("C:\\thor2\\bin\\serve.exe", "C:\\thor2\\thor.db"),
        ("C:\\Program Files\\thor2\\bin\\serve.exe", "C:\\Users\\a b\\thor.db"),
        ("/opt/thor2/bin/serve", "/var/thor 2/thor.db"),
    ] {
        let (program, db) = (Path::new(program), Path::new(db));
        let command = retest_command_with(program, Some(db), "rule-a");
        let entry = retest_allow_entry(program, Some(db));
        let prefix = entry.strip_prefix("Bash(").and_then(|e| e.strip_suffix(":*)")).expect("a Bash(...:*) entry");
        assert!(command.starts_with(prefix), "{command} vs {entry}");
        assert!(prefix.ends_with(" retest"), "{entry}");
        assert!(!command.starts_with('&') && !command.contains('\\'), "no call operator, no backslash: {command}");
        assert!(command.ends_with(" retest --id 'rule-a'"), "{command}");
        assert!(command.contains(" --db "), "every printed command carries --db: {command}");
    }
    assert_eq!(
        retest_command_with(Path::new("C:\\thor2\\bin\\serve.exe"), None, "r"),
        "C:/thor2/bin/serve.exe --db \"<path to thor.db>\" retest --id 'r'"
    );
}

#[test]
fn the_filing_refusal_names_the_retest_command_on_this_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    file_now(&mut store, &eval_report("eval-op-old", "op")).unwrap();
    legacy(&mut store, &wired_forbidden("op-rule", "op", "--force"));
    serve_n(&mut store, "op-rule", "hook", 1);
    let err = file_now(&mut store, &eval_report("eval-op-new", "op")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    let text = refusal.problem;
    let shown = db.display().to_string().replace('\\', "/");
    let shown = if shown.contains(' ') { format!("\"{shown}\"") } else { shown };
    assert!(text.contains(&format!("--db {shown} retest --id 'op-rule'")), "{text}");
    assert!(!text.contains("& \""), "the shell-neutral form, no PowerShell call operator: {text}");
    assert!(text.contains("--apply"), "{text}");
    assert!(!text.contains("probe-teeth"), "a retired command is never named: {text}");
    assert!(!text.contains("tags [\"open-point\"]"), "an open point settles nothing any more: {text}");
    assert!(!text.contains("trial_check"), "no field that does not exist any more: {text}");
}

/// Fix 3: a reason saying nothing can catch the mistake never settles a
/// rule whose own check can refuse - the check is the answer, and the
/// reason beside it contradicts it.
#[test]
fn a_reason_beside_a_refusing_check_never_settles_the_filing() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-rc-old", "rc")).unwrap();
    let mut both = wired_forbidden("rc-rule", "rc", "--force");
    both.tags.push(format!(
        "{}same text as 'fixture-command-rc-rule --force' in a legitimate call",
        NO_CATCH_ON_COMMAND_REASON_PREFIX
    ));
    legacy(&mut store, &both);
    serve_n(&mut store, "rc-rule", "hook", 1);
    let err = file_now(&mut store, &eval_report("eval-rc-new", "rc")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("rc-rule"), "{}", refusal.problem);
}

/// Fix 3: the write gate refuses hanging a refusing check beside such a
/// reason, or adding the reason beside the check - and leaves a rule that
/// already carried both correctable.
#[test]
fn the_write_gate_refuses_a_refusing_check_and_a_reason_introduced_together() {
    let mut store = EventStore::in_memory().unwrap();
    let mut both = heavy_command_rule("wg-both", "wg");
    both.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let err = declare(&mut store, "s", "l", "a", &both).unwrap_err();
    assert!(err.to_string().contains("one of the two is wrong"), "{err}");

    let plain = heavy_command_rule("wg-plain", "wg");
    declare(&mut store, "s", "l", "a", &plain).unwrap();
    let mut hung = plain.clone();
    hung.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let err = revise(&mut store, "s", "l", "a", &plain, &hung).unwrap_err();
    assert!(err.to_string().contains("one of the two is wrong"), "{err}");

    let mut old = heavy_command_rule("wg-old", "wg");
    old.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    legacy(&mut store, &old);
    // A rule that already carried both stays correctable: dropping the
    // reason tag lands, and so does a write that leaves its text alone.
    let mut pinned = old.clone();
    pinned.bindings.push(Binding::Always);
    revise(&mut store, "s", "l", "a", &old, &pinned).expect("a write that leaves the text alone lands");
    let mut corrected = pinned.clone();
    corrected.tags = vec!["fixture-topic".to_string()];
    revise(&mut store, "s", "l", "a", &pinned, &corrected).expect("dropping the reason corrects it");
}

/// Field test 2: a-2eeb was refused for carrying a working
/// check beside a reason saying nothing can catch its mistake, while
/// b-2a644 kept exactly that pair through a reword - the gate ran only when
/// a revise touched the check or the tags, and never counted a contains
/// check as one that refuses. Now a text-only revise of an item that
/// carries both is held to it too, and a contains check counts.
#[test]
fn a_text_revise_of_a_rule_carrying_a_check_and_a_reason_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut old = heavy_command_rule("wg-reword", "wg");
    old.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    legacy(&mut store, &old);
    let mut reworded = old.clone();
    reworded.text = "fixture heavy rule wg-reword, reworded".to_string();
    let err = revise(&mut store, "s", "l", "a", &old, &reworded).unwrap_err();
    assert!(err.to_string().contains("one of the two is wrong"), "{err}");

    let mut guarded = heavy_command_rule("wg-contains", "wg");
    guarded.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: "files/INGRESS.md".to_string() }];
    guarded.text = "files/INGRESS.md keeps `only-owner` for the dashboard route.".to_string();
    guarded.check = Some(Check::Contains { path: "files/INGRESS.md".to_string(), literal: "only-owner".to_string() });
    legacy(&mut store, &guarded);
    let mut reworded = guarded.clone();
    reworded.text = "files/INGRESS.md keeps `only-owner` for the dashboard route, reworded.".to_string();
    let err = revise(&mut store, "s", "l", "a", &guarded, &reworded).unwrap_err();
    assert!(err.to_string().contains("one of the two is wrong"), "a contains check counts too: {err}");
}

/// Fix 1: an open point tagged onto the rule itself counts for nothing,
/// so the write gate says so and names the recipe that counts.
#[test]
fn an_open_point_tag_on_the_rule_itself_is_refused_with_the_recipe() {
    let mut store = EventStore::in_memory().unwrap();
    let rule = wired_forbidden("tag-rule", "tg", "--force");
    legacy(&mut store, &rule);
    let mut tagged = rule.clone();
    tagged.tags.push("open:tag-rule:a real push with --force would prove it".to_string());
    let err = revise(&mut store, "s", "l", "a", &rule, &tagged).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("never a tag on the rule itself"), "{text}");
    assert!(text.contains("written and closed by THOR itself"), "{text}");
    assert!(!text.contains("kind \"report\""), "nobody files an open point any more: {text}");
}

/// An open point naming a rule carries nothing any more - with a
/// check or without one, the rule stays owed until THOR's trial decides
/// it.
#[test]
fn an_open_point_never_settles_a_rule_with_or_without_a_check() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-ci-old", "ci")).unwrap();
    let mut informing = heavy_command_rule("ci-check", "ci");
    informing.tags = vec![TEETH_INFORMING_TAG.to_string()];
    informing.check = Some(Check::Forbidden { literals: vec!["up -d --build".to_string()] });
    legacy(&mut store, &informing);
    let mut bare = heavy_command_rule("ci-bare", "ci");
    bare.tags = vec![TEETH_INFORMING_TAG.to_string()];
    legacy(&mut store, &bare);
    serve_n(&mut store, "ci-check", "hook", 1);
    serve_n(&mut store, "ci-bare", "hook", 1);
    let mut point = open_point("open-ci", "ci");
    point.text = "ci-check and ci-bare: the path binding deploy/watch.sh is full".to_string();
    declare(&mut store, "s", "l", "a", &point).unwrap();
    let err = file_now(&mut store, &eval_report("eval-ci-new", "ci")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'ci-check'"), "{}", refusal.problem);
    assert!(refusal.problem.contains("'ci-bare'"), "{}", refusal.problem);
}

// ------------------------------------ a global write on a place full per project

/// A live item at one Command anchor, in `project` (None = global).
fn scoped_command_item(id: &str, nth: usize, command: &str, project: Option<&str>) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: command.to_string() }];
    item.project = project.map(str::to_string);
    item
}

/// `project` registered with a working copy, holding `occupants` live items
/// at `command`.
fn project_with_occupants(store: &mut EventStore, project: &str, command: &str, occupants: usize) {
    declare_project_record(store, &project_record(project), "C:/tmp/fixture", "2026-10-07T10:00:00Z", installer()).unwrap();
    for i in 0..occupants {
        seed_live(store, &scoped_command_item(&format!("{project}-occ-{i}"), i, command, Some(project)));
    }
}

/// Why: the gate compares a global
/// write only with globals, so a rule written global onto a command that is
/// already full in one project was accepted without a word and then
/// outranked in that project. The note names the project and the count.
#[test]
fn a_global_write_on_a_place_full_in_one_project_gets_a_note_naming_it() {
    let mut store = EventStore::in_memory().unwrap();
    project_with_occupants(&mut store, "alpha", "ssh fixture-host", crate::item::MAX_ITEMS);
    project_with_occupants(&mut store, "beta", "ssh fixture-host", 1);
    let global = scoped_command_item("new-global", 8, "ssh fixture-host", None);
    let note = global_write_crowded_in_projects(&store, &global, None).expect("full in alpha");
    assert!(note.contains("project 'alpha' (4 occupant(s))"), "{note}");
    assert!(!note.contains("beta"), "beta has room and must not be named: {note}");
    assert!(note.contains("fold") && note.contains("move") && note.contains("retract"), "the three exits: {note}");
}

/// The other half: no registered project is full there, no note.
#[test]
fn a_global_write_on_a_place_with_room_everywhere_gets_no_note() {
    let mut store = EventStore::in_memory().unwrap();
    project_with_occupants(&mut store, "alpha", "ssh fixture-host", crate::item::MAX_ITEMS - 1);
    project_with_occupants(&mut store, "beta", "ssh fixture-host", 1);
    let global = scoped_command_item("new-global", 8, "ssh fixture-host", None);
    assert_eq!(global_write_crowded_in_projects(&store, &global, None), None);
}

/// A project nobody registered a working copy for is not a place a
/// session ever works in, so a crowd there is not named.
#[test]
fn a_project_without_a_registered_working_copy_is_not_named() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        seed_live(&mut store, &scoped_command_item(&format!("gamma-occ-{i}"), i, "ssh fixture-host", Some("gamma")));
    }
    let global = scoped_command_item("new-global", 8, "ssh fixture-host", None);
    assert_eq!(global_write_crowded_in_projects(&store, &global, None), None);
}

/// A revise that keeps a global item's binding is not asked again (the
/// gate skips an already-held binding the same way), and a project item
/// is never asked: its own pool is already counted by the gate.
#[test]
fn a_kept_global_binding_and_a_project_item_get_no_note() {
    let mut store = EventStore::in_memory().unwrap();
    project_with_occupants(&mut store, "alpha", "ssh fixture-host", crate::item::MAX_ITEMS);
    let global = scoped_command_item("kept-global", 8, "ssh fixture-host", None);
    assert_eq!(global_write_crowded_in_projects(&store, &global, Some(&global)), None);
    let scoped = scoped_command_item("scoped", 8, "ssh fixture-host", Some("alpha"));
    assert_eq!(global_write_crowded_in_projects(&store, &scoped, None), None);
    // Moving a project item to global IS asked.
    assert!(global_write_crowded_in_projects(&store, &global, Some(&scoped)).is_some());
}
