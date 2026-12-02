use super::*;
use super::refusal_evidence::wired_forbidden;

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
