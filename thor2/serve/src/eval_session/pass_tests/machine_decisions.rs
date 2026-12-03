#![cfg(test)]

use super::*;
use std::sync::OnceLock;

/// One committed checkout per module for the tests that only READ it (the trials never write a
/// working copy): built once, beside the test program so a clean build removes it. A test that
/// changes its checkout builds its own with `Fx::checkout`.
fn shared_checkout(slot: &'static OnceLock<PathBuf>, key: &str, files: &[(&str, &str)]) -> PathBuf {
    slot.get_or_init(|| {
        let program = std::env::current_exe().expect("the path of the test program");
        let stem = program.file_stem().expect("a test program has a name").to_string_lossy().into_owned();
        let folder = program.parent().expect("a test program has a folder").join(format!("shared-checkouts-{stem}-{key}"));
        let _ = fs::remove_dir_all(&folder);
        crate::test_fixtures::committed_checkout(&folder.join(key), key, files, true)
    })
    .clone()
}

/// Project `beta`: a notes file with a line the rules look for.
fn shared_beta() -> PathBuf {
    static BETA: OnceLock<PathBuf> = OnceLock::new();
    shared_checkout(&BETA, "beta", &[("NOTES.md", "keep me\nplain line\n")])
}

/// Project `alpha`: a plan file.
fn shared_alpha() -> PathBuf {
    static ALPHA: OnceLock<PathBuf> = OnceLock::new();
    shared_checkout(&ALPHA, "alpha", &[("files/PLAN.md", "the plan\n")])
}

/// Every old rule the machine can decide gets exactly ONE write - a `fact_revised`
/// by `teeth-eval` carrying its trial record - and a rule it cannot decide
/// gets none. The totals and every item's outcome are in the start record.
#[test]
fn machine_pass_applies_one_write_per_decided_rule() {
    let mut fx = Fx::new();
    let beta = shared_beta();
    fx.register("beta", &beta);
    fx.legacy(&rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    fx.legacy(&rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("beta")));
    fx.legacy(&rule("subj", "Keep commit subjects under 60 characters.", vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    fx.legacy(&rule("wipe", "Never wipe the data volume.", vec![cmd("acme-tool")], forbidden(&["--wipe"]), Some("beta")));

    let start = fx.start(S1, "beta");
    let machine = start.frozen.machine.clone().unwrap();
    assert_eq!((machine.bites, machine.notes, machine.a4_only, machine.needs_agent, machine.blocked, machine.not_reached), (2, 1, 1, 0, 0, 0), "{machine:?}");
    assert_eq!(outcome_of(&start, "co"), MachineOutcome::Rule);
    assert_eq!(outcome_of(&start, "fp"), MachineOutcome::Rule);
    assert_eq!(outcome_of(&start, "subj"), MachineOutcome::Note);
    assert_eq!(outcome_of(&start, "wipe"), MachineOutcome::A4Only);

    for id in ["co", "fp", "subj"] {
        let writes = fx.machine_writes(id);
        assert_eq!(writes.len(), 1, "{id}: one write");
        assert_eq!(writes[0].kind, EventKind::FactRevised);
        assert!(matches!(model::store::trial_of(&writes[0]), Ok(Some(_))), "{id}: the write carries its record");
        assert_eq!(item_of(&start, id).seq, Some(writes[0].seq), "{id}: the start record names the write");
    }
    assert!(fx.machine_writes("wipe").is_empty(), "the machine cannot choose words: no write");
    assert_eq!(model::store::current_verdict(&fx.store, "co"), CurrentVerdict::RuleProven);
    assert_eq!(model::store::current_verdict(&fx.store, "fp"), CurrentVerdict::RuleWired);
    assert_eq!(model::store::current_verdict(&fx.store, "subj"), CurrentVerdict::Note);
    assert!(matches!(model::store::current_verdict(&fx.store, "wipe"), CurrentVerdict::Undecided { .. }));

    // A second start (another session) finds the three decided and tries
    // only the one still open: nothing is written twice.
    let again = fx.start(S2, "beta");
    assert_eq!(again.frozen.machine.as_ref().unwrap().items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["wipe"]);
    assert_eq!(fx.machine_writes("co").len(), 1);
}

/// A requires check on 'git tag' that fired on 'git tag -l'
/// earlier. The listing form is one THOR builds itself, the check refuses it,
/// so the machine clears the check and the because names 'git tag -l'.
#[test]
fn real_call_corpus_names_git_tag_l() {
    let mut fx = Fx::new();
    let item = rule(
        "tag",
        "Tag every release annotated with -a.",
        vec![cmd("git tag")],
        Some(Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string()], exempt: Vec::new() }),
        Some("beta"),
    );
    fx.legacy(&item);
    fx.served(S2, "tag", "git tag -l");
    fx.served(S2, "tag", "git tag -a v1.2 -m release");

    let start = fx.start(S1, "beta");
    let decided = item_of(&start, "tag");
    assert_eq!(decided.outcome, MachineOutcome::Note, "{decided:?}");
    assert!(decided.detail.contains("'git tag -l'"), "the note names the legitimate call it refused: {}", decided.detail);
    let now = model::store::show(&fx.store, "tag").unwrap();
    assert_eq!(now.check, None, "the over-blocking check is cleared");
    let write = fx.machine_writes("tag").pop().unwrap();
    assert!(write.body.contains("'git tag -l'"), "the because on the log names it: {}", write.body);
}

/// A contains check whose literal really sits in the file is proven
/// by the machine pass - through THOR's own calls, never by writing the file.
#[test]
fn contains_is_proven_without_touching_the_file() {
    let mut fx = Fx::new();
    let beta = shared_beta();
    fx.register("beta", &beta);
    fx.legacy(&rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    let file = beta.join("NOTES.md");
    let bytes = fs::read(&file).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let digest = teeth::blob_hashes(&beta, &["NOTES.md".to_string()]);

    let start = fx.start(S1, "beta");
    assert_eq!(outcome_of(&start, "co"), MachineOutcome::Rule);
    assert_eq!(
        model::store::settlement(&fx.store, "co", Some(&start)),
        Settlement::Settled(Settled::Rule { proven: true })
    );
    assert_eq!(fs::read(&file).unwrap(), bytes, "not one byte changed");
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified, "and the file was never written");
    assert_eq!(teeth::blob_hashes(&beta, &["NOTES.md".to_string()]), digest);
    assert!(git_clean(&beta), "the working tree is as it was");
}

pub(crate) fn git_clean(root: &Path) -> bool {
    let out = thor_core::test_support::git::output(root, &["status", "--porcelain"]);
    out.status.success() && out.stdout.is_empty()
}

/// Three file-check rules of a project with no registered working copy, and
/// one command rule of it (which needs no working copy).
pub(crate) fn unregistered_gamma(fx: &mut Fx) {
    for (n, literal) in ["alpha line", "beta line", "gamma line"].into_iter().enumerate() {
        fx.legacy(&rule(
            &format!("g-file-{n}"),
            &format!("README.md keeps `{literal}`."),
            vec![path("README.md")],
            contains("README.md", literal),
            Some("gamma"),
        ));
    }
    fx.legacy(&rule("g-cmd", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("gamma")));
}

/// A project with no registered working copy - ONE machine point
/// holding all its file-check rules, written by `eval-machine`, with the
/// exact command that clears it; none of them in the agent's batch, and the
/// filing is not refused for them.
#[test]
fn one_point_per_project_wide_blocker() {
    let mut fx = Fx::new();
    unregistered_gamma(&mut fx);
    let start = fx.start(S1, "gamma");
    let machine = start.frozen.machine.clone().unwrap();
    assert_eq!((machine.blocked, machine.bites, machine.needs_agent, machine.a4_only), (3, 1, 0, 0), "{machine:?}");
    assert_eq!(start.frozen.batch(), &[] as &[String]);
    assert_eq!(start.frozen.a4_list(), &[] as &[String]);

    let points = model::store::open_points(&fx.store, Some("gamma")).unwrap();
    assert_eq!(points.len(), 1, "one point for the whole project: {points:?}");
    let point = &points[0];
    assert_eq!(point.id, "open-no-working-copy-gamma");
    assert!(point.machine);
    assert_eq!((point.subject.as_deref(), point.blocker.as_deref()), (Some("gamma"), Some("no-working-copy")));
    for id in ["g-file-0", "g-file-1", "g-file-2"] {
        assert!(point.text.contains(&format!("'{id}'")), "the point names {id}: {}", point.text);
    }
    assert!(!point.text.contains("'g-cmd'"), "a command rule needs no working copy: {}", point.text);
    let command = model::store::register_command_for(Some(&fx.db));
    assert!(point.text.contains(&format!("open that project's folder on this machine and run: {command}")), "{}", point.text);
    assert!(point.text.contains("if the project is not on this machine, nothing needs doing"), "{}", point.text);
    let events = fx.events_of(&point.id);
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].actor.as_str(), events[0].session_id.as_str()), ("eval-machine", S1));
    assert_eq!(machine.points.iter().map(|p| (p.id.as_str(), p.rules.len())).collect::<Vec<_>>(), vec![("open-no-working-copy-gamma", 3)]);

    // Held by the machine's blocker at this start: not the agent's, and the
    // report files.
    for id in ["g-file-0", "g-file-1", "g-file-2"] {
        assert!(matches!(model::store::settlement(&fx.store, id, Some(&start)), Settlement::Settled(Settled::Blocked(_))), "{id}");
    }
    let note = start_note(&start);
    assert!(note.contains("3 held by a blocker only the owner can lift") && note.contains("'open-no-working-copy-gamma' (holds 3 rule(s)"), "{note}");
    file(&mut fx, &start, "eval-gamma-1").expect("rules held by a machine blocker hold no filing");

    // The same state at the next start: the point is left exactly as it is.
    fx.start(S2, "gamma");
    assert_eq!(fx.events_of("open-no-working-copy-gamma").len(), 1, "nothing new to say: nothing written");
}

/// Two OLD rules with NO project carry a
/// file check - one absolute, one relative. Neither can be tried anywhere,
/// and giving either a project would narrow a rule meant for every
/// repository, so they are THOR's blocker: never on the agent's batch (whose
/// only exit was to delete the two true checks), one point for the owner
/// naming the non-destructive way, and the report files. Their checks stay.
/// Once no such rule is left, the next start closes the point itself.
#[test]
fn a_global_file_check_is_a_machine_blocker_never_the_agents_batch() {
    let mut fx = Fx::new();
    let beta = shared_beta();
    fx.register("beta", &beta);
    let abs_dir = tempfile::tempdir().unwrap();
    std::fs::write(abs_dir.path().join("settings.txt"), "a readable text file\n").unwrap();
    let here = abs_dir.path().join("settings.txt").display().to_string().replace('\\', "/");
    fx.legacy(&rule("glob-abs", &format!("The test program lives at {here}."), vec![path(&here)], Some(Check::PathExists { path: here.clone() }), None));
    fx.legacy(&rule("glob-rel", "Every repo keeps `eol=lf` in .gitattributes.", vec![cmd("git add")], contains(".gitattributes", "eol=lf"), None));
    let start = fx.start(S1, "beta");
    let machine = start.frozen.machine.clone().unwrap();
    // An ABSOLUTE path needs no working copy: it is tried directly and is not
    // held by the blocker. Only the relative one is.
    assert_ne!(outcome_of(&start, "glob-abs"), MachineOutcome::Blocked);
    assert_eq!(outcome_of(&start, "glob-rel"), MachineOutcome::Blocked);
    assert!(start.frozen.batch().is_empty() && start.frozen.a4_list().is_empty(), "{:?} {:?}", start.frozen.batch(), start.frozen.a4_list());
    // One point for the whole store, in no project.
    assert!(model::store::open_points(&fx.store, Some("beta")).unwrap().is_empty(), "not beta's own point");
    let points = model::store::open_points(&fx.store, None).unwrap();
    let point = points.iter().find(|p| p.id == model::store::GLOBAL_RULES_POINT_ID).unwrap_or_else(|| panic!("{points:?}"));
    assert_eq!((point.subject.as_deref(), point.blocker.as_deref()), (Some(model::store::GLOBAL_RULES_SUBJECT), Some("no-working-copy")));
    assert!(!point.text.contains("'glob-abs'") && point.text.contains("'glob-rel'"), "{}", point.text);
    assert!(point.text.contains("Nothing needs doing") && point.text.contains("clearing a check that is true is never the way"), "{}", point.text);
    assert!(point.text.contains("give it that project (mcp__thor__revise"), "{}", point.text);
    assert!(point.text.contains("one for the whole memory"), "{}", point.text);
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![model::store::GLOBAL_RULES_POINT_ID]);
    assert!(start_note(&start).contains("one point for the whole memory: holds 1 rule(s) with no project"), "{}", start_note(&start));
    let id = "glob-rel";
    assert!(matches!(model::store::settlement(&fx.store, id, Some(&start)), Settlement::Settled(Settled::Blocked(_))), "{id}");
    assert!(matches!(model::store::settlement(&fx.store, id, None), Settlement::Settled(Settled::Blocked(_))), "{id}: not rot at read time either");
    assert!(!matches!(model::store::settlement(&fx.store, "glob-abs", None), Settlement::Settled(Settled::Blocked(_))), "glob-abs is tried directly");
    assert!(model::store::show(&fx.store, "glob-rel").unwrap().check.is_some(), "glob-rel: its check stays");
    file(&mut fx, &start, "eval-beta-1").expect("rules held by THOR's blocker hold no filing");

    // Both turn out to be about beta and get beta (the named way). Nothing
    // with no project carries a file check now: the next start closes the
    // point.
    let before = model::store::show(&fx.store, id).unwrap();
    let moved = Item { project: Some("beta".to_string()), ..before.clone() };
    model::store::revise_because(&mut fx.store, "s", "l", "a", &before, &moved, &before, Some("fixture: the rule is about beta")).unwrap();
    let next = fx.start(S2, "beta");
    let closed = &next.frozen.machine.as_ref().unwrap().points_closed;
    assert!(
        closed.iter().any(|(id, why)| id == model::store::GLOBAL_RULES_POINT_ID && why.contains("no rule with no project carries a file check")),
        "{closed:?}"
    );
}

/// The store-wide point is lifted when only an ABSOLUTE-path rule with no
/// project is left (the trial tries it for real, so it holds nothing), and
/// stays held while a rule with no project and a RELATIVE path is left.
#[test]
fn the_store_wide_point_ignores_an_absolute_path_rule_and_keeps_a_relative_one() {
    let mut fx = Fx::new();
    let abs_dir = tempfile::tempdir().unwrap();
    std::fs::write(abs_dir.path().join("settings.txt"), "a readable text file\n").unwrap();
    let here = abs_dir.path().join("settings.txt").display().to_string().replace('\\', "/");
    let global = Blocker::global_rules();
    fx.legacy(&rule("glob-abs", &format!("The test program lives at {here}."), vec![path(&here)], Some(Check::PathExists { path: here.clone() }), None));
    let reason = lifted(&fx.store, "beta", &global).expect("an absolute path holds nothing: the point is lifted");
    assert!(reason.contains("no rule with no project carries a file check"), "{reason}");

    fx.legacy(&rule("glob-rel", "Every repo keeps `eol=lf` in .gitattributes.", vec![cmd("git add")], contains(".gitattributes", "eol=lf"), None));
    assert_eq!(lifted(&fx.store, "beta", &global), None, "a relative path still needs a working copy");

    model::store::retract(&mut fx.store, "s", "l", "a", "glob-rel", "fixture: the rule about 'git add' and 'eol=lf' is gone", None).unwrap();
    assert!(lifted(&fx.store, "beta", &global).is_some(), "only the absolute rule is left");
}

/// A start asked for under another spelling of a project the memory already
/// holds is filed under the spelling it has, and THOR's own record under the
/// other spelling does not keep that spelling alive for the next start.
#[test]
fn a_start_is_filed_under_the_spelling_the_memory_already_has() {
    let mut fx = Fx::new();
    fx.legacy(&rule("acme-rule", "Acme keeps its notes.", vec![cmd("git add")], None, Some("Acme tool tracking")));
    let start = fx.start(S1, "Acme-tool-tracking");
    assert_eq!(start.frozen.project, "Acme tool tracking");
    assert_eq!(model::store::show(&fx.store, &start.id).unwrap().project.as_deref(), Some("Acme tool tracking"));

    // A record of THOR's own left under the other spelling by an older build.
    let stray = Item {
        id: "evaluation-start-acme-tool-tracking-9999".to_string(),
        kind: Kind::Report,
        text: "THOR's own record".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("Acme-tool-tracking".to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&stray).unwrap();
    fx.store.append_event(S1, S1, model::store::EVAL_MACHINE_ACTOR, EventKind::FactCreated, &stray.id, None, &body).unwrap();
    assert!(
        fx.store.project_scope_counts().iter().any(|(name, _)| name == "Acme-tool-tracking"),
        "fixture sanity: the stray record makes the other spelling a scope"
    );
    fx.quiet_others(S2, "Acme tool tracking");
    let next = fx.start(S2, "Acme-tool-tracking");
    assert_eq!(next.frozen.project, "Acme tool tracking", "THOR's own record is not a spelling an assistant could keep");
}

/// An OLD orientation
/// carries a `path_exists` check on a file it is not anchored to, and the only
/// way to name the file (anchor the rule to it) is refused by the crowding
/// cap. When every fact on that place is a rule whose check can refuse AND is
/// heavier than this one, no fact there honestly gives way: THOR's own point
/// holds the rule, its check kept, never the agent's batch - and the point no
/// longer hands the decision to the owner. When an occupant goes, the point
/// closes and the rule is the agent's again.
#[test]
fn a_path_check_on_a_full_place_of_heavier_guards_stays_thors_point() {
    let mut fx = Fx::new();
    let alpha = shared_alpha();
    fx.register("alpha", &alpha);
    let occupants = ["plan-guard-a", "plan-guard-b", "plan-guard-c", "plan-guard-d"];
    for id in occupants {
        let mut guard = rule(id, &format!("files/PLAN.md keeps `the plan` ({id})."), vec![path("files/PLAN.md")], contains("files/PLAN.md", "the plan"), Some("alpha"));
        guard.severity = Some(model::item::Severity::Costly);
        fx.legacy(&guard);
        crate::teeth::fixture::decide(&mut fx.store, id);
    }
    let project_binding = Binding::Target { kind: TargetKind::Project, value: "alpha".to_string() };
    let orientation = rule("plan-here", "The plan lives in files/PLAN.md of this repo.", vec![project_binding], Some(Check::PathExists { path: "files/PLAN.md".to_string() }), Some("alpha"));
    fx.legacy(&Item { kind: Kind::Orientation, severity: None, ..orientation });

    let start = fx.start(S1, "alpha");
    assert_eq!(outcome_of(&start, "plan-here"), MachineOutcome::Blocked, "{:?}", item_of(&start, "plan-here"));
    assert!(start.frozen.batch().is_empty() && start.frozen.a4_list().is_empty(), "{:?} {:?}", start.frozen.batch(), start.frozen.a4_list());
    let points = model::store::open_points(&fx.store, Some("alpha")).unwrap();
    let point = points.iter().find(|p| p.machine && p.id.starts_with("open-anchor-full-")).unwrap_or_else(|| panic!("{points:?}"));
    assert_eq!((point.subject.as_deref(), point.blocker.as_deref()), (Some("files/PLAN.md"), Some("anchor-full")));
    assert!(point.text.contains("'plan-here'") && point.text.contains("files/PLAN.md"), "{}", point.text);
    for id in occupants {
        assert!(point.text.contains(&format!("'{id}'")), "the point names the occupant {id}: {}", point.text);
    }
    assert!(point.text.contains("clearing a check that is true is never the way past this"), "{}", point.text);
    assert!(point.text.contains("no fact there honestly gives way"), "{}", point.text);
    assert!(!point.text.contains("owner decides"), "a full place is never the owner's to decide: {}", point.text);
    assert!(!point.text.contains("drop the check"), "never a text that makes clearing the cheapest exit: {}", point.text);
    for at in [Some(&start), None] {
        assert!(matches!(model::store::settlement(&fx.store, "plan-here", at), Settlement::Settled(Settled::Blocked(_))), "{at:?}");
    }
    assert!(model::store::show(&fx.store, "plan-here").unwrap().check.is_some(), "its check stays");
    file(&mut fx, &start, "eval-alpha-1").expect("a rule held by THOR's blocker holds no filing");

    // One occupant goes: the place has room, the point closes at the next
    // start, and the rule is the agent's again - anchoring works.
    model::store::retract(&mut fx.store, "s", "l", "a", "plan-guard-d", "fixture: folded into 'plan-guard-a' about files/PLAN.md", None).unwrap();
    let next = fx.start(S2, "alpha");
    let machine = next.frozen.machine.clone().unwrap();
    assert!(machine.points_closed.iter().any(|(id, why)| id.starts_with("open-anchor-full-") && why.contains("has room")), "{:?}", machine.points_closed);
    assert_eq!(outcome_of(&next, "plan-here"), MachineOutcome::NeedsAgent);
    assert_eq!(next.frozen.batch(), &["plan-here".to_string()]);
}

/// THE OWNER'S DECISION: a full place is the AGENT's to solve, by
/// THOR's rules - never "the owner decides". Field case the point
/// said the owner decides which fact gives way, the agent asked the owner, and
/// the owner answered "decide yourself by THOR's rules". When a fact on the
/// place is lighter, or carries no check that can refuse, the rule goes to the
/// agent's batch, and its line names every occupant with its severity and
/// whether it carries a check, and the three honest exits.
#[test]
fn a_full_place_with_a_light_occupant_is_the_agents_batch_naming_occupants_and_exits() {
    let mut fx = Fx::new();
    let alpha = shared_alpha();
    fx.register("alpha", &alpha);
    let occupants = ["plan-note-a", "plan-note-b", "plan-note-c", "plan-note-d"];
    for id in occupants {
        let note = rule(id, &format!("A decision about the plan ({id})."), vec![path("files/PLAN.md")], None, Some("alpha"));
        fx.legacy(&Item { kind: Kind::Orientation, severity: None, ..note });
    }
    let project_binding = Binding::Target { kind: TargetKind::Project, value: "alpha".to_string() };
    let orientation = rule("plan-here", "The plan lives in files/PLAN.md of this repo.", vec![project_binding], Some(Check::PathExists { path: "files/PLAN.md".to_string() }), Some("alpha"));
    fx.legacy(&Item { kind: Kind::Orientation, severity: None, ..orientation });

    let start = fx.start(S1, "alpha");
    assert_eq!(outcome_of(&start, "plan-here"), MachineOutcome::NeedsAgent, "{:?}", item_of(&start, "plan-here"));
    assert_eq!(start.frozen.batch(), &["plan-here".to_string()]);
    let detail = item_of(&start, "plan-here").detail.clone();
    for id in occupants {
        assert!(detail.contains(&format!("'{id}' (no severity, no check")), "each occupant with its weight and check: {detail}");
    }
    for exit in ["FOLD", "MOVE", "RETRACT"] {
        assert!(detail.contains(exit), "the three honest exits: {detail}");
    }
    assert!(detail.contains("\"value\": \"files/PLAN.md\""), "then the binding that names the file: {detail}");
    assert!(!detail.contains("owner decides"), "{detail}");
    let points = model::store::open_points(&fx.store, Some("alpha")).unwrap();
    assert!(!points.iter().any(|p| p.id.starts_with("open-anchor-full-")), "no point for the owner: {points:?}");
    assert!(start_note(&start).contains("'plan-note-a' (no severity, no check"), "{}", start_note(&start));
    assert!(model::store::settlement(&fx.store, "plan-here", None).is_owed(), "owed by the agent, not held by THOR");
}

/// A per-project point for the rules with no project - the shape
/// the build wrote, `open-no-working-copy-global-rules-in-<p>`
/// - is closed by the next start of that project, replaced by the one
///   store-wide point, so the rules are never held twice.
#[test]
fn a_per_project_point_for_global_rules_is_replaced_by_the_store_wide_one() {
    let mut fx = Fx::new();
    let beta = shared_beta();
    fx.register("beta", &beta);
    fx.legacy(&rule("glob-rel", "Every repo keeps `eol=lf` in .gitattributes.", vec![cmd("git add")], contains(".gitattributes", "eol=lf"), None));
    let old_id = "open-no-working-copy-global-rules-in-beta";
    let blocker = Blocker::global_rules();
    let old = Item {
        id: old_id.to_string(),
        kind: Kind::Report,
        text: "THOR's own open point: fixture text of the older build".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("beta".to_string()),
        tags: model::store::machine_point_tags(&blocker),
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&old).unwrap();
    fx.store.append_event(S1, S1, model::store::EVAL_MACHINE_ACTOR, EventKind::FactCreated, old_id, None, &body).unwrap();
    assert!(model::store::is_machine_point(&fx.store, old_id).unwrap(), "fixture sanity: THOR's own point");

    let start = fx.start(S2, "beta");
    let machine = start.frozen.machine.clone().unwrap();
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![model::store::GLOBAL_RULES_POINT_ID]);
    assert!(machine.points_closed.iter().any(|(id, why)| id == old_id && why.contains("replaced by THOR's one store-wide point")), "{:?}", machine.points_closed);
    assert!(model::store::open_points(&fx.store, Some("beta")).unwrap().is_empty(), "the old point is closed");
}

/// Once the folder is registered, the next
/// start closes the point itself - reason 'the working copy is registered
/// now' - and tries those rules for real; no carried point remains.
#[test]
fn point_is_retracted_by_the_machine_when_its_subject_settles() {
    let mut fx = Fx::new();
    unregistered_gamma(&mut fx);
    let first = fx.start(S1, "gamma");
    assert_eq!(first.frozen.machine.as_ref().unwrap().blocked, 3);

    // The owner registers the folder. Its README holds two of the three
    // lines; the third rule's literal is nowhere.
    let gamma = fx.checkout("gamma", &[("README.md", "alpha line\nbeta line\nplain line\n")], true);
    fx.register("gamma", &gamma);
    let second = fx.start(S2, "gamma");
    let machine = second.frozen.machine.clone().unwrap();
    assert_eq!(machine.points_closed, vec![("open-no-working-copy-gamma".to_string(), "the working copy is registered now".to_string())]);
    assert!(machine.points.is_empty() && model::store::open_points(&fx.store, Some("gamma")).unwrap().is_empty(), "no point remains");
    let closing = fx.events_of("open-no-working-copy-gamma").pop().unwrap();
    assert_eq!((closing.kind, closing.actor.as_str()), (EventKind::FactRetracted, "eval-machine"));
    assert!(closing.body.contains("the working copy is registered now"), "{}", closing.body);

    // Tested for real: two are rules now, the third is the agent's.
    assert_eq!(outcome_of(&second, "g-file-0"), MachineOutcome::Rule);
    assert_eq!(outcome_of(&second, "g-file-1"), MachineOutcome::Rule);
    assert_eq!(outcome_of(&second, "g-file-2"), MachineOutcome::NeedsAgent);
    assert_eq!(second.frozen.batch(), &["g-file-2".to_string()]);
    let err = file(&mut fx, &second, "eval-gamma-2").unwrap_err().to_string();
    assert!(err.contains("'g-file-2'") && !err.contains("'g-file-0'"), "{err}");
}

/// A rule-track contains check whose literal was not committed when it
/// was tried is tried again at every start - and proven once it is. One
/// whose file did not change is left alone.
#[test]
fn an_uncommitted_contains_is_retried_at_the_start() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "intro only\n"), ("STABLE.md", "stays here\n")], true);
    fx.register("beta", &beta);
    fs::write(beta.join("NOTES.md"), "intro only\nkeep me\n").unwrap();
    fx.legacy(&rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    fx.legacy(&rule("st", "STABLE.md keeps `stays here`.", vec![path("STABLE.md")], contains("STABLE.md", "stays here"), Some("beta")));

    let first = fx.start(S1, "beta");
    assert_eq!(outcome_of(&first, "co"), MachineOutcome::Rule);
    assert_eq!(model::store::current_verdict(&fx.store, "co"), CurrentVerdict::RuleWired, "uncommitted: wired");
    assert!(model::store::current_record(&fx.store, "co").unwrap().fields().uncommitted);
    assert_eq!(model::store::current_verdict(&fx.store, "st"), CurrentVerdict::RuleProven);

    // Still uncommitted at the next start: tried again, found the same,
    // nothing rewritten. The untouched file's rule is not even tried.
    let second = fx.start(S2, "beta");
    assert_eq!(second.frozen.machine.as_ref().unwrap().items.iter().map(|i| (i.id.as_str(), i.outcome)).collect::<Vec<_>>(), vec![("co", MachineOutcome::Unchanged)]);
    assert_eq!(fx.machine_writes("co").len(), 1);
    // The start note's TEETH sentence names every outcome, so its parts add
    // up to the number tried.
    assert!(start_note(&second).contains("tried 1 old rule(s)") && start_note(&second).contains("1 tried again and left as they were"), "{}", start_note(&second));

    git(&beta, &["commit", "-q", "-am", "keep me"]);
    let third = fx.start(S3, "beta");
    assert_eq!(outcome_of(&third, "co"), MachineOutcome::Rule);
    assert_eq!(model::store::current_verdict(&fx.store, "co"), CurrentVerdict::RuleProven, "committed: proven");
    let record = model::store::current_record(&fx.store, "co").unwrap();
    assert!(!record.fields().uncommitted && matches!(record.fields().evidence.as_slice(), [TrialEvidence::InHead { .. }]));
    assert_eq!(fx.machine_writes("co").len(), 2);
}

/// `begin` writes the start record - judgement list and open points, no
/// batch - before the pass runs at all; every write of the pass lands after
/// it, and the batch record last.
#[test]
fn the_start_record_is_written_before_the_pass() {
    let mut fx = Fx::new();
    fx.legacy(&rule("subj", "Keep commit subjects under 60 characters.", vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    let began = begin(&fx.db, &mut fx.store, S1, "beta", "stop-ask").unwrap();
    assert!(began.fresh && !began.start.frozen.decided());
    let created = fx.events_of(&began.start.id);
    assert_eq!(created.len(), 1);
    assert!(!created[0].body.contains("\"batch\":") && !created[0].body.contains("\"machine\":"), "{}", created[0].body);
    assert!(created[0].body.contains(model::store::STILL_DECIDING), "the note says the lists are not there yet: {}", created[0].body);
    assert!(fx.machine_writes("subj").is_empty(), "the pass has not run");
    assert_eq!(open_evaluation(&fx.store, S1, "beta"), Some(began.start.clone()), "and the evaluation is open already");

    let decided = decide(&mut fx.store, began.start.clone(), WIDE);
    let record = fx.events_of(&decided.id);
    assert_eq!(record.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![EventKind::FactCreated, EventKind::FactRevised]);
    let write = fx.machine_writes("subj").pop().expect("the pass wrote its verdict");
    assert!(record[0].seq < write.seq && write.seq < record[1].seq, "start record, then the pass, then the batch record");
    assert_eq!(decided.batch_seq, Some(record[1].seq));
    assert_eq!(decide(&mut fx.store, decided.clone(), WIDE), decided, "a decided start is never decided twice");
    assert_eq!(fx.events_of(&decided.id).len(), 2);
}
