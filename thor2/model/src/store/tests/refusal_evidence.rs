use super::*;

pub(super) fn wired_forbidden(id: &str, project: &str, literal: &str) -> Item {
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

/// An event of the retired probe (actor `teeth-probe`, both of its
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
/// the very store the refusing process has open, and nothing that
/// no longer settles anything.
/// The printed retest command is the shell-neutral form the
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

/// A-2eeb was refused for carrying a working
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
    let note = global_write_crowded_in_projects(&store, &global, None).unwrap().expect("full in alpha");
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
    assert_eq!(global_write_crowded_in_projects(&store, &global, None).unwrap(), None);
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
    assert_eq!(global_write_crowded_in_projects(&store, &global, None).unwrap(), None);
}

/// A revise that keeps a global item's binding is not asked again (the
/// gate skips an already-held binding the same way), and a project item
/// is never asked: its own pool is already counted by the gate.
#[test]
fn a_kept_global_binding_and_a_project_item_get_no_note() {
    let mut store = EventStore::in_memory().unwrap();
    project_with_occupants(&mut store, "alpha", "ssh fixture-host", crate::item::MAX_ITEMS);
    let global = scoped_command_item("kept-global", 8, "ssh fixture-host", None);
    assert_eq!(global_write_crowded_in_projects(&store, &global, Some(&global)).unwrap(), None);
    let scoped = scoped_command_item("scoped", 8, "ssh fixture-host", Some("alpha"));
    assert_eq!(global_write_crowded_in_projects(&store, &scoped, None).unwrap(), None);
    // Moving a project item to global IS asked, and the note names the project and its occupants.
    let note = global_write_crowded_in_projects(&store, &global, Some(&scoped)).unwrap().expect("a note for the move to global");
    assert!(note.contains("in project 'alpha'"), "{note}");
    assert!(note.contains(&format!("({} occupant(s))", crate::item::MAX_ITEMS)), "{note}");
}
