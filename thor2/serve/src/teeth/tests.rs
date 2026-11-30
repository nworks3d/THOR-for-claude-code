//! Units of `serve::teeth` - one per outcome of `decide`, plus the red and
//! green probes of step 7b of the build (R7b.x / G7b.x in the names).

#![cfg(test)]

use super::*;
use model::item::{Kind, Severity};
use std::fs;

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";
const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";

/// A reason tag as rules written before step 8 carry it, naming what the
/// rule is about. Since step 8 it answers nothing.
fn no_literal(subject: &str) -> String {
    format!("no-literal:a change to {subject} leaves no fixed text in any call")
}

/// A store on disk (so `command_root` never falls back to the temp folder
/// for a registered project) and the folder its checkouts live in.
struct Fx {
    dir: tempfile::TempDir,
    db: PathBuf,
    store: EventStore,
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let store = EventStore::new(&db).unwrap();
        Fx { dir, db, store }
    }

    fn base(&self) -> &Path {
        self.dir.path()
    }

    /// A git checkout of project `key` under the fixture folder, holding
    /// `files`, committed when `commit`; its git hooks point at an empty
    /// folder, so no shared hook ever acts on it (builder rule 11).
    fn checkout(&self, key: &str, files: &[(&str, &str)], commit: bool) -> PathBuf {
        let root = self.base().join(key);
        fs::create_dir_all(&root).unwrap();
        let hooks = self.base().join("no-hooks");
        fs::create_dir_all(&hooks).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["config", "core.hooksPath", &hooks.to_string_lossy()]);
        git(&root, &["config", "user.email", "fixture@example.invalid"]);
        git(&root, &["config", "user.name", "fixture"]);
        fs::write(root.join(crate::project::MARKER_FILE_NAME), format!("{key}\n")).unwrap();
        for (name, content) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        if commit {
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-q", "-m", "fixture"]);
        }
        crate::project::checkout_top(&root)
    }

    /// Register `root` as `key`'s working copy, raw, the way the installer
    /// writes it (a test holds no `SystemActor`).
    fn register(&mut self, key: &str, root: &Path) {
        let item = Item {
            id: model::store::project_opened_id(key),
            kind: Kind::Report,
            text: format!("Project {key}: a fixture record."),
            bindings: vec![],
            severity: None,
            project: Some(key.to_string()),
            tags: vec!["project-record".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let body = model::store::canonical_body(&item).unwrap();
        let body = format!(
            "{},\"root\":{},\"root_at\":\"2026-09-28T10:00:00Z\"}}",
            &body[..body.len() - 1],
            serde_json::to_string(&root.to_string_lossy()).unwrap()
        );
        self.store.append_event("install", "install", "installer", EventKind::FactCreated, &item.id, None, &body).unwrap();
    }

    fn served(&mut self, session: &str, trigger: &str) {
        crate::deliver::record_delivery_with_trigger(&mut self.store, session, session, "hook", "2026-09-28T00:00:00Z", &["any".to_string()], Some(trigger));
    }

    /// A write, raw, the way an older store holds it (no gate).
    fn legacy(&mut self, item: &Item) -> Event {
        let body = model::store::canonical_body(item).unwrap();
        let kind = if self.store.get_events_by_entity(&item.id).unwrap().is_empty() {
            EventKind::FactCreated
        } else {
            EventKind::FactRevised
        };
        if kind == EventKind::FactCreated {
            self.store.append_event("legacy", &item.id, "migration", kind, &item.id, None, &body).unwrap()
        } else {
            self.store.append_mutate_checked("legacy", &item.id, "migration", kind, &item.id, None, &body).unwrap()
        }
    }

    fn run(&self, item: &Item, before: Option<&Item>, session: &SessionCtx, disputes: &Disputes) -> Trial {
        self.run_because(item, before, None, session, disputes)
    }

    fn run_because(&self, item: &Item, before: Option<&Item>, because: Option<&str>, session: &SessionCtx, disputes: &Disputes) -> Trial {
        let root = crate::project::registered_checkout(&self.store, item.project.as_deref());
        let env = Env { store: &self.store, db: Some(&self.db) };
        let corpus = Corpus::load(&self.store);
        let hist = history_for_write(&self.store, before, item, because);
        let write = Write { item, before, because, parent_rev: None };
        trial(&env, &write, &root, session, &corpus, disputes, &hist)
    }

    fn write(&self, item: &Item) -> Trial {
        self.run(item, None, &SessionCtx::default(), &Disputes::default())
    }

    fn retest(&self, id: &str) -> Retest {
        retest(&self.store, Some(&self.db), id, &Corpus::load(&self.store)).unwrap()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn cmd(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn path(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Path, value: value.to_string() }
}

fn rule(id: &str, text: &str, bindings: Vec<Binding>, check: Option<Check>, project: Option<&str>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: Some(Severity::Irreversible),
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("It turns out to be harmless.".to_string()),
        check,
    }
}

fn forbidden(literals: &[&str]) -> Option<Check> {
    Some(Check::Forbidden { literals: literals.iter().map(|l| l.to_string()).collect() })
}

fn contains(p: &str, literal: &str) -> Option<Check> {
    Some(Check::Contains { path: p.to_string(), literal: literal.to_string() })
}

fn receipt(t: &Trial) -> String {
    t.receipt.join("\n")
}

fn refusal(t: &Trial) -> (RefuseCode, String) {
    match &t.outcome {
        Outcome::Refuse { code, message } => (*code, message.clone()),
        other => panic!("expected a refusal, got {other:?}\n{}", receipt(t)),
    }
}

fn session_in(project: &str, checkout: Option<&Path>, id: &str) -> SessionCtx {
    SessionCtx {
        own_checkout: checkout.map(Path::to_path_buf),
        own_project: Some(project.to_string()),
        session_id: Some(id.to_string()),
    }
}

// ------------------------------------------------------ (1) untryable, K20

/// R7b.12 (F6, K20): a contains check for project gamma, which has no
/// registered working copy, written from inside gamma: refused, naming the
/// one command that registers it, with `--db`.
#[test]
fn r7b_12_an_unregistered_project_refuses_a_file_check_from_inside_it() {
    let fx = Fx::new();
    let gamma = fx.checkout("gamma", &[("README.md", "x marks it\n")], true);
    let item = rule("g-rule", "Keep `x marks it` in README.md.", vec![path("README.md")], contains("README.md", "x marks it"), Some("gamma"));
    let t = fx.run(&item, None, &session_in("gamma", Some(&gamma), S1), &Disputes::default());
    let (code, message) = refusal(&t);
    assert_eq!(code, RefuseCode::Untryable);
    assert!(message.contains("THOR cannot try this file check: 'gamma' has no registered working copy"), "{message}");
    assert!(message.contains("--register-root --db") && message.contains(&fx.db.display().to_string()), "{message}");
    assert!(message.contains("then write this again"), "{message}");
    assert!(t.record.is_none() && t.check.is_none());
}

/// G7b.5 (K20): the same rule written from a session in alpha is a note
/// that keeps its check PENDING; once gamma is registered and its file holds
/// the literal, a retest makes it a rule and `apply` hangs the author's own
/// check.
#[test]
fn g7b_5_a_pending_check_is_hung_once_its_project_is_registered() {
    let mut fx = Fx::new();
    let item = rule("g-rule", "Keep `x marks it` in README.md.", vec![path("README.md")], contains("README.md", "x marks it"), Some("gamma"));
    let t = fx.run(&item, None, &session_in("alpha", None, S1), &Disputes::default());
    match &t.outcome {
        Outcome::Note { pending: Some(p), by_dispute: false } => {
            assert_eq!(p.why, PendingWhy::NoWorkingCopy);
            assert_eq!(Some(&p.check), item.check.as_ref());
        }
        other => panic!("{other:?}"),
    }
    assert!(t.check.is_none(), "a note carries no check");
    assert!(receipt(&t).contains("could not be tried here because 'gamma' has no registered working copy"), "{}", receipt(&t));
    let stored = stored_item(&item, &t).unwrap();
    assert_eq!(stored.tags, vec![model::store::TEETH_NOTE_TAG.to_string()]);
    model::store::declare_in_scoped(&mut fx.store, "s", "l", "a", &stored, None, None, t.record.as_ref(), None).unwrap();
    assert_eq!(model::store::current_verdict(&fx.store, "g-rule"), model::store::CurrentVerdict::Note);

    // Still unregistered: the retest says blocked, and there is nothing to write.
    let r = fx.retest("g-rule");
    assert!(matches!(r.outcome, Maintenance::Blocked(Blocker::NoWorkingCopy { .. })), "{:?}", r.outcome);
    assert!(r.write.is_none());

    let gamma = fx.checkout("gamma", &[("README.md", "x marks it\n")], true);
    fx.register("gamma", &gamma);
    let r = fx.retest("g-rule");
    assert!(matches!(&r.outcome, Maintenance::Rule { check, .. } if Some(check) == item.check.as_ref()), "{:?}\n{:?}", r.outcome, r.lines);
    apply(&mut fx.store, &r, retest_actor()).unwrap();
    let now = model::store::show(&fx.store, "g-rule").unwrap();
    assert_eq!(now.check, item.check, "the machine hangs the author's own check");
    assert!(matches!(
        model::store::current_verdict(&fx.store, "g-rule"),
        model::store::CurrentVerdict::RuleProven | model::store::CurrentVerdict::RuleWired
    ));
}

/// Outcome (1), the other two fixes: a global rule's file check, and a
/// malformed dispute.
#[test]
fn a_global_file_check_and_an_empty_dispute_are_refused_naming_the_fix() {
    let fx = Fx::new();
    let item = rule("glob", "Keep `x` in README.md.", vec![path("README.md")], contains("README.md", "x"), None);
    let (code, message) = refusal(&fx.write(&item));
    assert_eq!(code, RefuseCode::Untryable);
    assert!(message.contains("give it the project whose checkout holds README.md"), "{message}");

    let item = rule("d", "Never run `git push --force`.", vec![cmd("git push")], None, None);
    let disputes = Disputes { legitimate_calls: vec!["  ".to_string()], ..Default::default() };
    let (code, message) = refusal(&fx.run(&item, None, &SessionCtx::default(), &disputes));
    assert_eq!(code, RefuseCode::Untryable);
    assert!(message.contains("one entry is empty") && message.contains("then write this again"), "{message}");
}

// ------------------------------------------------------------------ (2) A4

/// Outcome (2): a check whose literal the text does not name is refused
/// when the write attaches it (the measured 2026-09-26 leak).
#[test]
fn a_check_whose_literal_the_text_never_names_is_refused() {
    let fx = Fx::new();
    let item = rule("disk", "Never repartition the data disk.", vec![cmd("diskpart")], forbidden(&["zqxj-never-typed"]), None);
    let (code, message) = refusal(&fx.write(&item));
    assert_eq!(code, RefuseCode::A4);
    assert!(message.contains("'zqxj-never-typed' is not named anywhere in the rule's own text"), "{message}");
    assert!(message.contains("or drop the check"), "{message}");
}

/// R7b.14 (F12, K23): an unpin of a rule whose forbidden literal was never
/// named lands; its verdict reads Undecided("A4: ...") and the receipt names
/// the fix. A later write that names it gives the rule its verdict.
#[test]
fn r7b_14_an_unpin_with_an_old_a4_failure_lands_undecided() {
    let mut fx = Fx::new();
    let pinned = rule("old", "Never force-push to main.", vec![cmd("git push"), Binding::Always], forbidden(&["--force"]), None);
    fx.legacy(&pinned);
    let mut unpinned = pinned.clone();
    unpinned.bindings = vec![cmd("git push")];
    let t = fx.run(&unpinned, Some(&pinned), &SessionCtx::default(), &Disputes::default());
    match &t.outcome {
        Outcome::Undecided { why } => assert!(why.starts_with("A4: '--force'") && why.contains("revise the text to name it"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(t.check, unpinned.check, "the check stays");
    let stored = stored_item(&unpinned, &t).unwrap();
    let because = Some("no longer needed at every session start");
    model::store::revise_tried_scoped(&mut fx.store, "s", "l", "a", &pinned, &stored, &pinned, because, None, t.record.as_ref(), None, None)
        .unwrap();
    match model::store::current_verdict(&fx.store, "old") {
        model::store::CurrentVerdict::Undecided { why } => assert!(why.starts_with("A4: '--force'"), "{why}"),
        other => panic!("{other:?}"),
    }

    let mut named = stored.clone();
    named.text = "Never run `git push --force` on main.".to_string();
    let t = fx.run(&named, Some(&stored), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
}

// ------------------------------------------------------ (3) false right now

/// Outcome (3): a contains check whose literal is not in the registered
/// checkout is refused, naming the root and what is missing.
#[test]
fn a_file_check_that_is_false_now_is_refused() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "intro only\n")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let (code, message) = refusal(&fx.write(&item));
    assert_eq!(code, RefuseCode::FalseNow);
    assert!(message.contains("your check is false in") && message.contains("NOTES.md does not contain 'keep me'"), "{message}");
}

/// R7b.13 (F11, K20): the literal is only in the session's own linked
/// worktree of beta, not in beta's registered checkout: a note with the
/// check pending, never a rule (hanging it would refuse every edit of that
/// file in the main checkout).
#[test]
fn r7b_13_true_only_in_the_sessions_worktree_is_a_pending_note() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "intro only\n")], true);
    fx.register("beta", &beta);
    let wt = fx.base().join("beta-wt");
    git(&beta, &["worktree", "add", "-q", "-b", "wt", &wt.to_string_lossy()]);
    fs::write(wt.join("NOTES.md"), "intro only\nkeep me\n").unwrap();
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    let t = fx.run(&item, None, &session_in("beta", Some(&wt), S1), &Disputes::default());
    match &t.outcome {
        Outcome::Note { pending: Some(p), .. } => assert_eq!(p.why, PendingWhy::NotTrueInRegisteredCheckout),
        other => panic!("{other:?}\n{}", receipt(&t)),
    }
    assert!(t.check.is_none());
}

// ----------------------------------------------- (4) a whole-command ban, K19

/// R7b.7 (FB 1, K19): anchor 'sshpass' with the literal 'sshpass' is a
/// whole-command ban: a rule, wired - not a refusal, not a note. The same
/// for 'git push' / 'git push'.
#[test]
fn r7b_7_a_collapsed_check_is_a_whole_command_ban() {
    let fx = Fx::new();
    let item = rule("sp", "Never run `sshpass`; use keys.", vec![cmd("sshpass")], forbidden(&["sshpass"]), None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    assert_eq!(t.check, item.check);
    assert!(receipt(&t).contains("whole-command ban: refuses 'sshpass x' (refused), lets 'echo sshpass' through"), "{}", receipt(&t));

    let item = rule("gp", "Never `git push` this repository until the owner says go.", vec![cmd("git push")], forbidden(&["git push"]), None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    assert!(receipt(&t).contains("lets 'echo git push' and 'git --version' through"), "{}", receipt(&t));
}

/// K19's advice: 'git push --force' with the literal '--force' prints the
/// cleaner anchor THOR tried and found biting.
#[test]
fn a_whole_command_ban_prints_the_cleaner_anchor_as_advice() {
    let fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push --force")], forbidden(&["--force"]), None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    let r = receipt(&t);
    assert!(r.contains("refuses 'git push --force x' (refused), lets 'echo git push --force', 'git --version' and 'git push' through"), "{r}");
    assert!(r.contains("Advice: bind to 'git push' with the literal '--force' - THOR tried exactly that and it bites"), "{r}");
}

// ------------------------------------------- N14: a forbidden check on a tool

/// N14: a `forbidden` check works on a tool call by the tool's NAME. A rule
/// bound to an MCP tool whose forbidden literal is the tool's own name refuses
/// that tool, and only that tool: not a sibling tool, and not a shell command
/// that merely mentions the name in its text. The write-time trial reports it
/// as a rule.
#[test]
fn n14_a_whole_tool_ban_refuses_the_tool_call_and_nothing_that_only_mentions_it() {
    let mut fx = Fx::new();
    let tool = "mcp__demo__preview_start";
    let item = rule("no-preview", "Never use mcp__demo__preview_start; the owner starts previews himself.", vec![cmd(tool)], forbidden(&[tool]), None);
    // The trial at remember time reports a rule, not a note.
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    fx.legacy(&item);
    let root = fx.dir.path().to_path_buf();
    let judge = |tool: &str, input: serde_json::Value| {
        crate::guard_verdict::pre_tool(&fx.store, tool, Some(&input), None, Some(&root), Some(&root), None).verdict
    };
    let refused = judge(tool, json!({ "prompt": "start it" }));
    assert!(refused.as_ref().is_some_and(|v| v.rule_id.as_deref() == Some("no-preview")), "{refused:?}");
    assert!(judge(tool, json!({})).is_some(), "an empty input is the tool call too");
    assert!(judge("mcp__demo__other", json!({ "prompt": "start it" })).is_none(), "a sibling tool is not reached");
    assert!(judge("Bash", json!({ "command": "echo mcp__demo__preview_start" })).is_none(), "a shell command naming it in text is not the tool");
    assert!(judge("Grep", json!({ "pattern": "mcp__demo__preview_start" })).is_none(), "a search for the name is not the tool");
}

/// A value literal on a tool is looked for in the tool's input values only,
/// on token boundaries; the tool's reach still decides which calls are judged.
#[test]
fn n14_a_value_literal_on_a_tool_is_found_in_its_input_values_only() {
    let mut fx = Fx::new();
    let tool = "mcp__demo__run";
    let item = rule("no-skip", "Never pass --no-verify through mcp__demo__run.", vec![cmd(tool)], forbidden(&["--no-verify"]), None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    fx.legacy(&item);
    let root = fx.dir.path().to_path_buf();
    let judge = |tool: &str, input: serde_json::Value| {
        crate::guard_verdict::pre_tool(&fx.store, tool, Some(&input), None, Some(&root), Some(&root), None).verdict
    };
    assert!(judge(tool, json!({ "cmd": "git commit --no-verify" })).is_some());
    assert!(judge(tool, json!({ "cmd": "git commit" })).is_none());
    assert!(judge("Grep", json!({ "pattern": "git commit --no-verify" })).is_none(), "another tool is not reached");
}

/// A `key=value` literal on a tool addresses ONE top-level input field: the
/// trial tries it as that field (and the same field with a longer value), and
/// the guard refuses the field but not the word in a brief, a longer value or a
/// field whose name only ends the same way.
#[test]
fn a_field_literal_on_a_tool_matches_that_field_and_nothing_else() {
    let mut fx = Fx::new();
    let item = rule("no-fable", "Never spawn an Agent with `model=fable`.", vec![cmd("Agent")], forbidden(&["model=fable"]), None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    assert!(receipt(&t).contains("Agent with model=fable (refused)") && receipt(&t).contains("Agent with model=fable2"), "{}", receipt(&t));
    fx.legacy(&item);
    let root = fx.dir.path().to_path_buf();
    let judge = |input: serde_json::Value| {
        crate::guard_verdict::pre_tool(&fx.store, "Agent", Some(&input), None, Some(&root), Some(&root), None).verdict
    };
    assert!(judge(json!({ "model": "fable", "prompt": "do the work" })).is_some());
    assert!(judge(json!({ "model": "sonnet", "prompt": "fable wrote the first draft" })).is_none(), "the word in a brief is not the field");
    assert!(judge(json!({ "model": "fable2", "prompt": "x" })).is_none(), "a longer value is another model");
    assert!(judge(json!({ "xmodel": "fable", "prompt": "x" })).is_none(), "another field name");
    assert!(judge(json!({ "prompt": "x", "nested": { "model": "fable" } })).is_none(), "only top-level fields are addressed");
}

/// The same for a `requires` answer: `model=sonnet` is satisfied by that field
/// only - not by the word `Sonnet` in the brief, a longer value or another key.
#[test]
fn a_field_answer_on_a_tool_is_satisfied_by_that_field_only() {
    let mut fx = Fx::new();
    let check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["model=sonnet".to_string(), "model=haiku".to_string()], exempt: Vec::new() });
    let item = rule("name-a-model", "Every Agent call names `model=sonnet` or `model=haiku`.", vec![cmd("Agent")], check, None);
    let t = fx.write(&item);
    assert_eq!(t.outcome, Outcome::Rule { proven: false }, "{}", receipt(&t));
    fx.legacy(&item);
    let root = fx.dir.path().to_path_buf();
    let judge = |input: serde_json::Value| {
        crate::guard_verdict::pre_tool(&fx.store, "Agent", Some(&input), None, Some(&root), Some(&root), None).verdict
    };
    assert!(judge(json!({ "model": "sonnet", "prompt": "do the work" })).is_none());
    assert!(judge(json!({ "model": "Haiku", "prompt": "do the work" })).is_none(), "case is ignored, as for every answer");
    assert!(judge(json!({ "model": "fable", "prompt": "Sonnet wrote the first draft" })).is_some(), "the word in a brief is not the field");
    assert!(judge(json!({ "model": "sonnet2", "prompt": "x" })).is_some(), "a longer value is another model");
    assert!(judge(json!({ "xmodel": "sonnet", "prompt": "x" })).is_some(), "another field name");
    assert!(judge(json!({ "prompt": "x" })).is_some(), "no model at all");
}

/// Measured on the real calls: a field NAME must never answer or trip a plain
/// literal. An Agent call with a `subagent_type` field and a brief that never
/// says "subagent" still lacks the answer "subagent".
#[test]
fn a_field_name_never_answers_a_plain_requires_answer_or_trips_a_plain_literal() {
    let mut fx = Fx::new();
    let ask = Some(Check::Requires { when: "Agent".to_string(), required: vec!["subagent".to_string()], exempt: Vec::new() });
    let ban = forbidden(&["model"]);
    fx.legacy(&rule("forbid-subagents", "Every Agent brief says the word subagent.", vec![cmd("Agent")], ask, None));
    fx.legacy(&rule("no-model-word", "Never write the word model in an Agent call: `model`.", vec![cmd("Agent")], ban, None));
    let root = fx.dir.path().to_path_buf();
    let judge = |input: serde_json::Value| {
        crate::guard_verdict::pre_tool(&fx.store, "Agent", Some(&input), None, Some(&root), Some(&root), None).verdict
    };
    let refused = judge(json!({ "subagent_type": "Explore", "prompt": "noop" }));
    assert!(refused.as_ref().is_some_and(|v| v.rule_id.as_deref() == Some("forbid-subagents")), "{refused:?}");
    assert!(judge(json!({ "subagent_type": "Explore", "prompt": "no subagents here" })).is_none());
    let named = judge(json!({ "model": "haiku", "prompt": "subagent" }));
    assert!(named.is_none(), "the field name `model` is not the word model: {named:?}");
}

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

/// Step 33: a contains check whose rule is not about that file's content is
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

/// Step 33: the same check is proven when the rule's text names the file.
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

/// Field case 2026-10-03: a contains check on a phrase that sits ONLY in a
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

/// The same literal as a tooth THOR derives from the text: it used to be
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

    // A retest of a rule with no check follows the write gate (field test 13,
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

/// FIELD TEST 2, defect 2 (2026-10-01): the rule RECOMMENDS a flag ("use git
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

/// FIELD TEST 10 (2026-10-02, a-38c5614df8feac5d): the rule PRESCRIBES a route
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

/// FIELD 2026-10-03 (a retracted rule): "Gebruik op de NAS `sudo docker compose
/// -p x up -d` - kaal `docker compose up -d` ... botst" prescribes the first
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

// --------------------------------------------------------- history, D7

/// R7b.5 (Z5, D7): an earlier biting check replaced by a raw revise with no
/// because, whose literal the current text still names, turns a would-be
/// note into "needs the agent", naming that check.
#[test]
fn r7b_5_an_earlier_biting_check_removed_without_a_because_needs_the_agent() {
    let mut fx = Fx::new();
    let armed = rule("f-rule", "Never push with --force to main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let first = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    fx.legacy(&bare);
    let r = fx.retest("f-rule");
    match &r.outcome {
        Maintenance::NeedsAgent(why) => {
            assert!(why.contains(&format!("the check it carried at log seq {} (forbidden '--force' on 'git push') still bites", first.seq)), "{why}");
            assert!(why.contains("Restore it: check_kind forbidden, check_literals ['--force']"), "{why}");
        }
        other => panic!("{other:?}\n{:?}", r.lines),
    }
}

/// D7 at the write itself: a revise that drops a biting check the text
/// still names, with no because, is refused - that check forces as history;
/// the same revise with a because lands as a note and lists the check.
#[test]
fn a_write_dropping_a_biting_check_needs_a_because_or_it_forces() {
    let mut fx = Fx::new();
    let armed = rule("f-rule", "Never push with --force to main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let head = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    let (code, message) = refusal(&fx.run(&bare, Some(&armed), &SessionCtx::default(), &Disputes::default()));
    assert_eq!(code, RefuseCode::Forcing);
    assert!(message.contains(&format!("the check it carried at log seq {} (forbidden '--force' on 'git push') still bites", head.seq)), "{message}");
    let t = fx.run_because(&bare, Some(&armed), Some("the flag is allowed on the mirror"), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Note { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("because: 'the flag is allowed on the mirror'"), "{}", receipt(&t));
}

/// D7: the teeth of an earlier text are tried and recorded, and force
/// nothing - the current text no longer composes them.
#[test]
fn the_teeth_of_an_earlier_text_are_tried_and_force_nothing() {
    let mut fx = Fx::new();
    let first = rule("old-text", "Never run `git push --force` on main.", vec![cmd("git push")], None, None);
    let mut first_stored = first.clone();
    first_stored.tags = vec![no_literal("git push")];
    fx.legacy(&first_stored);
    let mut now = first_stored.clone();
    now.text = "Ask before pushing to main.".to_string();
    fx.legacy(&now);
    let t = fx.run(&now, Some(&now), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(t.outcome, Outcome::Note { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    assert!(receipt(&t).contains("built from the rule's earlier texts were tried and recorded"), "{}", receipt(&t));
    let attempts = &t.record.as_ref().unwrap().fields().attempts;
    assert!(
        attempts.iter().any(|a| a.form.starts_with("derived forbidden '--force' on 'git push'") && a.outcome == AttemptOutcome::Refused),
        "the earlier text's tooth was tried: {attempts:?}"
    );
}

/// R7b.9 (FB 12, D7): a contains check removed by a revise carrying a
/// because is listed "dropped at seq N, because: ..." and never makes the
/// rule need the agent.
#[test]
fn r7b_9_a_check_removed_with_a_because_forces_nothing() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("AGENTS.md", "# AGENTS\n")], true);
    fx.register("beta", &beta);
    let armed = rule("ag", "Keep the AGENTS heading in AGENTS.md.", vec![path("AGENTS.md")], contains("AGENTS.md", "AGENTS"), Some("beta"));
    let first = fx.legacy(&armed);
    let mut bare = armed.clone();
    bare.check = None;
    // A revise carrying a because, raw, the shape every binary writes it in.
    let body = model::store::canonical_body(&bare).unwrap();
    let body = format!("{},\"because\":\"the heading is renamed next week\"}}", &body[..body.len() - 1]);
    fx.store.append_mutate_checked("s", "ag", "a", EventKind::FactRevised, "ag", None, &body).unwrap();
    let r = fx.retest("ag");
    assert!(matches!(r.outcome, Maintenance::Note { .. }), "{:?}\n{:?}", r.outcome, r.lines);
    let lines = r.lines.join("\n");
    assert!(lines.contains(&format!("dropped at seq {}, because: 'the heading is renamed next week'", first.seq)), "{lines}");
}

// ----------------------------------------------------------- retest, apply

/// G7b.6 (F9, K10): the literal is missing from the registered working tree
/// but present in the default branch's HEAD: blocked, nothing written.
#[test]
fn g7b_6_a_working_tree_mid_change_is_blocked() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\n")], true);
    fx.register("beta", &beta);
    let item = rule("co", "NOTES.md keeps `keep me`.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta"));
    fx.legacy(&item);
    fs::write(beta.join("NOTES.md"), "mid-edit\n").unwrap();
    let before = fx.store.get_all_events().unwrap().len();
    let r = fx.retest("co");
    assert_eq!(
        match &r.outcome {
            Maintenance::Blocked(b) => Some(b.clone()),
            _ => None,
        },
        Some(Blocker::WorkingTreeDiffers { path: "NOTES.md".to_string() }),
        "{:?}",
        r.outcome
    );
    assert!(r.write.is_none());
    assert!(apply(&mut fx.store, &r, retest_actor()).is_err());
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "nothing written");
}

/// G7b.7 (X9): a light checked rule at a binding full of heavier rivals:
/// `apply` answers "needs the agent (crowded at ...)" and writes nothing.
#[test]
fn g7b_7_apply_at_a_crowded_binding_needs_the_agent() {
    let mut fx = Fx::new();
    let mut light = rule("light", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    light.severity = None;
    fx.legacy(&light);
    for n in 0..4 {
        fx.legacy(&rule(&format!("heavy-{n}"), &format!("Heavy rival {n}."), vec![cmd("git push")], None, None));
    }
    let r = fx.retest("light");
    assert!(matches!(r.outcome, Maintenance::Rule { .. }), "{:?}\n{:?}", r.outcome, r.lines);
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::NeedsAgent(why)) => assert!(why.starts_with("crowded at git push: fold this rule into a neighbour"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before);
}

/// PR's compare-and-swap: `apply` is refused when the rule moved between
/// the retest and the write; with the head unchanged it lands with its
/// record.
#[test]
fn apply_is_refused_on_a_moved_head() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    let r = fx.retest("fp");
    assert!(matches!(r.outcome, Maintenance::Rule { .. }), "{:?}", r.outcome);
    let mut moved = item.clone();
    moved.text = "Never run `git push --force` on main or release.".to_string();
    fx.legacy(&moved);
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::Moved(why)) => assert!(why.contains("changed while it was being tried (fingerprint moved) - run retest again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before);

    let r = fx.retest("fp");
    let written = apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert_eq!(written.actor, "retest");
    assert_eq!(model::store::current_verdict(&fx.store, "fp"), model::store::CurrentVerdict::RuleWired);
}

/// `apply` of a note clears the check on purpose, with the trial's because,
/// and the item reads as a note from its record.
#[test]
fn apply_writes_a_note_and_clears_the_check() {
    let mut fx = Fx::new();
    let item = rule(
        "tag",
        "Tag every release annotated with -a.",
        vec![cmd("git tag")],
        Some(Check::Requires { when: "git tag".to_string(), required: vec!["-a".to_string()], exempt: Vec::new() }),
        None,
    );
    fx.legacy(&item);
    let r = fx.retest("tag");
    assert!(matches!(&r.outcome, Maintenance::Note { because } if because.contains("was not stored")), "{:?}", r.outcome);
    let written = apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert!(written.body.contains("\"because\":"), "the note carries the trial's because");
    let now = model::store::show(&fx.store, "tag").unwrap();
    assert!(now.check.is_none());
    assert!(now.tags.contains(&model::store::TEETH_NOTE_TAG.to_string()), "{:?}", now.tags);
    assert_eq!(model::store::current_verdict(&fx.store, "tag"), model::store::CurrentVerdict::Note);
}

/// A retest never demotes on an A4 failure: it needs the agent, and prints
/// the call that fixes it.
#[test]
fn a_retest_never_demotes_on_a4() {
    let mut fx = Fx::new();
    let item = rule("disk", "Never repartition the data disk.", vec![cmd("diskpart")], forbidden(&["zqxj-never-typed"]), None);
    fx.legacy(&item);
    match fx.retest("disk").outcome {
        Maintenance::NeedsAgent(why) => assert!(why.starts_with("A4: ") && why.contains("revise the text to name it"), "{why}"),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------- the real calls, M8

/// DR M8: the replay counts only the calls the anchor reaches, and the
/// whole-hit replay changes the receipt only - the stored item is the same
/// with and without real calls in the log.
#[test]
fn the_replay_counts_reached_calls_and_changes_only_the_text() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let quiet = fx.write(&item);
    fx.served(S2, "git push --force origin main");
    fx.served(S2, "echo git push --force");
    fx.served(S2, "ls -la");
    let loud = fx.write(&item);
    assert!(receipt(&loud).contains("reaches 1 whole real call(s) in the log; would refuse 1"), "{}", receipt(&loud));
    assert!(!receipt(&loud).contains("unknown"), "no call was cut: {}", receipt(&loud));
    assert!(receipt(&quiet).contains("reaches 0 whole real call(s)"), "{}", receipt(&quiet));
    assert_eq!(quiet.outcome, loud.outcome);
    assert_eq!(stored_item(&item, &quiet), stored_item(&item, &loud));
}

/// Field test 5 (D2): a call of a few hundred characters used to be cut at 120
/// and so never tried; it is now recorded whole and counted.
#[test]
fn a_long_call_is_tried_whole() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.served(S2, &format!("git push origin {} --force", "x".repeat(200)));
    let loud = fx.write(&item);
    assert!(receipt(&loud).contains("reaches 1 whole real call(s) in the log; would refuse 1"), "{}", receipt(&loud));
}

/// Field test 5 (D2): "reaches 2 real calls (16 more cut) ... would refuse 0"
/// read as a safe tooth while the cut calls could well be refused. Calls the
/// log recorded cut are named as NOT TRIED, never folded into a zero.
#[test]
fn calls_the_log_cut_are_reported_as_not_tried_never_as_safe() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.served(S2, "git push origin main");
    // Two calls an older build recorded cut at exactly 120 characters.
    for (i, session) in [S1, S2].iter().enumerate() {
        let old: String = format!("git push origin feature-{i} {}", "z".repeat(200)).chars().take(120).collect();
        let body = serde_json::json!({"served_at": "2026-09-28T00:00:00Z", "trigger": old}).to_string();
        fx.store.append_event(session, session, "hook", EventKind::ItemServed, "any", None, &body).unwrap();
    }
    let trial = fx.write(&item);
    let text = receipt(&trial);
    assert!(text.contains("reaches 1 whole real call(s) in the log; would refuse 0"), "{text}");
    assert!(text.contains("unknown: 2 of 3 reached call(s) not tried"), "{text}");
}

#[test]
fn a_cut_call_that_carries_the_literal_counts_toward_the_majority() {
    let mut r = Replay {
        reached: 1,
        cut: 5,
        refused_cut: (0..5).map(|i| format!("git push --force {i}")).collect(),
        ..Default::default()
    };
    assert!(r.majority(), "5 of the 6 calls that could be judged carry the literal");
    r.refused_cut.truncate(2);
    assert!(!r.majority(), "2 of 3 judged calls is under the 5-call floor");
}

/// DR M8: an inner trigger that occurs in reached calls but that the matcher
/// never finds there is named - end it with * for a family of names.
#[test]
fn a_blind_inner_trigger_is_named() {
    let mut fx = Fx::new();
    fx.served(S2, "mkdir /c/tmp/thor-probe-eval");
    let item = rule(
        "mk",
        "A mkdir under /thor must carry -p.",
        vec![cmd("mkdir")],
        Some(Check::Requires { when: "/thor".to_string(), required: vec!["-p".to_string()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(
        receipt(&t).contains("the trigger is blind to how it is really typed: it occurs in 1 reached call(s) and the matcher finds it in 0"),
        "{}",
        receipt(&t)
    );
}

// ------------------------------------------------- the fences around it

/// The trial and the legacy proof never call a guard arm directly: every
/// attempt goes through `guard_verdict`, the hook's own pipeline.
#[test]
fn prove_and_teeth_never_call_a_guard_arm_directly() {
    let offenders = |text: &str| -> bool {
        let code = text.split("#[cfg(test)]").next().unwrap_or(text);
        code.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| l.contains("absent_guard::find_"))
    };
    for (name, text) in [("prove.rs", include_str!("../prove.rs")), ("teeth.rs", include_str!("../teeth.rs"))] {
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
    // (step 20, K10), never the agent's: it has no row here.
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
    // (step 26): the line names every occupant, the exits and the binding.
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

// --------------------------------------------- exits the wiring exposed (step 8)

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

// ------------------------------------------ old contains stock (Q24)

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

/// Q24, green: an OLD contains check that bites both ways in the working copy
/// registered for its project is a rule although its text does not name the
/// literal; the receipt and the record carry the fragment it guards, the first
/// apply records the A4 cutoff, and `history` shows the fragment.
#[test]
fn q24_an_old_contains_check_that_bites_is_a_rule_showing_the_fragment_it_guards() {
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

/// Q24, red: an old contains check whose literal is no longer in its file is
/// not a tooth - A4 answers exactly as before, with one line saying why.
#[test]
fn q24_an_old_contains_check_whose_literal_left_its_file_is_not_a_tooth() {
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

/// Q24, red: A4 stays in force for every NEW write, contains included, and
/// for every write that sets or changes the check of an old rule.
#[test]
fn q24_a_new_or_changed_contains_check_whose_literal_the_text_does_not_name_is_refused() {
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

/// Q24, red: a revise of the text, or of the anchors, ends the exemption for
/// good - the write lands undecided (K23), and the next retest needs the
/// agent for A4 instead of counting the old check again.
#[test]
fn q24_a_revise_of_the_text_or_the_anchors_ends_the_exemption() {
    for change in ["text", "anchors"] {
        let mut fx = Fx::new();
        beta_with(&mut fx, "keep me\nplain line\n");
        let old = old_contains(&mut fx, "old");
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
        let _ = old;
    }
}

/// Q24: the exemption is granted by a retest only - a write that changes
/// nothing about the check, text or anchors (here the severity) lands
/// undecided, exactly as before, and never carries the mark.
#[test]
fn q24_the_exemption_is_never_granted_at_a_write() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    let old = old_contains(&mut fx, "old");
    let mut lighter = old.clone();
    lighter.severity = Some(Severity::Costly);
    let t = fx.run(&lighter, Some(&old), &SessionCtx::default(), &Disputes::default());
    assert!(matches!(&t.outcome, Outcome::Undecided { why } if why.starts_with("A4: 'keep me'")), "{:?}", t.outcome);
    assert!(t.record.as_ref().unwrap().fields().a4_old_stock.is_none());
}

/// Q24, 5: no other check kind is exempt - an old forbidden or absent check
/// whose literal the text does not name needs the agent for A4, however well
/// it bites.
#[test]
fn q24_no_other_check_kind_is_exempt() {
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

/// Q24: `apply` writes an old-stock verdict only against the cutoff it was
/// judged by - one recorded in between (another run) sends it back to retest.
#[test]
fn q24_apply_refuses_when_the_cutoff_was_recorded_in_between() {
    let mut fx = Fx::new();
    beta_with(&mut fx, "keep me\nplain line\n");
    old_contains(&mut fx, "old");
    let r = fx.retest("old");
    let judged = mark_of(&r).unwrap().cutoff;
    fx.legacy(&plain(&["unrelated"]));
    let later = model::store::prospective_a4_cutoff(&fx.store);
    assert!(later > judged);
    model::store::record_a4_cutoff(&mut fx.store, retest_actor(), later).unwrap();
    let before = fx.store.get_all_events().unwrap().len();
    match apply(&mut fx.store, &r, retest_actor()) {
        Err(ApplyError::Moved(why)) => assert!(why.contains("run retest again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "nothing written");
}

/// A rule of project alpha with nothing to try, named after `words`.
fn plain(words: &[&str]) -> Item {
    rule(&words.join("-"), "Run the linter before a release.", vec![cmd("make release")], None, Some("alpha"))
}

// ------------------------------------- step 24: a text revise keeps a true check

/// The setup of field defect 5 (2026-10-01): a true contains check on a rule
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

/// Field defect 5: rewording a rule to name its check's literal cleared its
/// TRUE check, because its bindings never reach a write to the file. A
/// text-only revise keeps the check now: undecided, with the rebind named as
/// a step of its own - and the store reads it back as owed, not as a note.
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
/// shows: the check is kept, and - the owner's decision, step 26 - making room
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

// ------------------------------------------------ step 29: scope of the trial

/// Field 2026-10-02: a rule of one project forbidding `git push` counted 57
/// pushes made in two OTHER repositories as refused, while the live hook let
/// them through (a command run in the folder of another known project is that
/// project's business). The trial's store held one rule and so knew no other
/// project; it now knows the projects the real store holds.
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

/// FIELD TEST 11 (2026-10-02): a placeholder written in angle brackets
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

// ------------------------------------------- the reason reads whole, 2026-10-07

/// Field case b-559c4de06b30d8d3 (store history, seq 261247): a ban on `git`
/// with four literals, some of whose built forms are refused and some let
/// through, and no clean form refused. The reason used to render "it refuses
/// , which a check must let through" - an empty call - and cost the rule its
/// tooth with no way to read why.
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

// ------------------------------------------------------ the matcher revision

/// Run `body` with this thread's matcher revision standing in for `rev`.
fn under_matcher(rev: &str, body: impl FnOnce()) {
    MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = Some(rev.to_string()));
    body();
    MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = None);
}

/// A comment, a blank line or a reindent is no change of behaviour and must
/// not make every verdict look old; a changed line of code is one.
#[test]
fn the_matcher_revision_follows_code_not_comments() {
    let base = "fn refuses(x: &str) -> bool {\n    x.contains(\"--force\")\n}\n";
    let commented = "// Whether x is refused.\nfn refuses(x: &str) -> bool {\r\n\n        x.contains(\"--force\")   \n}\n// end\n";
    let changed = "fn refuses(x: &str) -> bool {\n    x.contains(\"--force-with-lease\")\n}\n";
    assert_eq!(matcher_rev_of(&[base]), matcher_rev_of(&[commented]));
    assert_ne!(matcher_rev_of(&[base]), matcher_rev_of(&[changed]));
    assert_ne!(matcher_rev_of(&[base, "x"]), matcher_rev_of(&["x", base]), "the order of the sources counts");
    assert_eq!(matcher_rev_of(&[base]).len(), 12);
    assert_eq!(matcher_rev(), matcher_rev(), "one build, one revision");
}

/// Every verdict a trial writes names the matcher that decided it.
#[test]
fn a_verdict_records_the_matcher_that_decided_it() {
    let fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let t = fx.write(&item);
    assert_eq!(t.record.as_ref().unwrap().fields().matcher_rev, Some(matcher_rev()));
    under_matcher("old-matcher", || {
        let t = fx.write(&item);
        assert_eq!(t.record.as_ref().unwrap().fields().matcher_rev.as_deref(), Some("old-matcher"));
    });
}

/// A verdict an older matcher wrote is found, and stops being found once
/// this build has written its own.
#[test]
fn a_verdict_from_an_older_matcher_is_due_to_be_tried_again() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    assert!(!decided_by_older_matcher(&fx.store, "fp"), "no verdict at all is not an old one");
    assert_eq!(decided_by(&fx.store, "fp"), None);
    under_matcher("old-matcher", || {
        let r = fx.retest("fp");
        apply(&mut fx.store, &r, retest_actor()).unwrap();
    });
    assert_eq!(decided_by(&fx.store, "fp"), Some(Some("old-matcher".to_string())));
    assert!(decided_by_older_matcher(&fx.store, "fp"));
    let r = fx.retest("fp");
    apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert_eq!(decided_by(&fx.store, "fp"), Some(Some(matcher_rev())));
    assert!(!decided_by_older_matcher(&fx.store, "fp"));
}

/// How a verdict now compares with the one a rule holds.
#[test]
fn a_verdict_is_compared_by_its_class() {
    use model::store::CurrentVerdict as Old;
    let rule_now = Maintenance::Rule { check: Check::Forbidden { literals: vec!["--force".to_string()] }, proven: false };
    let note_now = Maintenance::Note { because: "no tooth holds".to_string() };
    let agent_now = Maintenance::NeedsAgent("fix it".to_string());
    let blocked_now = Maintenance::Blocked(Blocker::WorkingTreeDiffers { path: "NOTES.md".to_string() });
    let undecided = Old::Undecided { why: "never tried".to_string() };

    assert_eq!(change_of(&Old::RuleWired, &rule_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::RuleProven, &rule_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::Note, &note_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::Note, &rule_now), Some(Change::Promote));
    assert_eq!(change_of(&Old::RuleWired, &note_now), Some(Change::Demote));
    assert_eq!(change_of(&Old::RuleProven, &note_now), Some(Change::Demote));
    assert_eq!(change_of(&Old::RuleWired, &agent_now), Some(Change::Unresolved));
    assert_eq!(change_of(&Old::Note, &blocked_now), Some(Change::Unresolved));
    assert_eq!(change_of(&undecided, &rule_now), None, "no verdict, nothing to compare");
}

/// `compare` skips nothing that holds a verdict, writes nothing, and reports
/// a rule this build decides the same as unchanged; a rule with no verdict is
/// left to a plain retest.
#[test]
fn compare_tries_a_decided_rule_again_and_writes_nothing() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    let corpus = Corpus::load(&fx.store);
    assert!(compare(&fx.store, Some(&fx.db), "fp", &corpus).unwrap().is_none(), "no verdict yet");
    under_matcher("old-matcher", || {
        let r = fx.retest("fp");
        apply(&mut fx.store, &r, retest_actor()).unwrap();
    });
    let before = fx.store.get_all_events().unwrap().len();
    let compared = compare(&fx.store, Some(&fx.db), "fp", &corpus).unwrap().expect("it holds a verdict");
    assert_eq!(compared.change, Change::Unchanged);
    assert_eq!(compared.old_rev.as_deref(), Some("old-matcher"));
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "compare writes nothing");
}

/// A requires check that answers with the absolute-path token is tried with a
/// real absolute path as the answer, and is stored as a rule.
#[test]
fn a_requires_trial_accepts_the_absolute_path_answer() {
    let fx = Fx::new();
    let token = model::shell::ABSOLUTE_PATH_ANSWER.to_string();
    let item = rule(
        "agent-names-a-folder",
        "An Agent brief must name the absolute path of the folder the helper works in.",
        vec![cmd("Agent")],
        Some(Check::Requires { when: "Agent".to_string(), required: vec![token.clone()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let shell_item = rule(
        "tar-names-a-folder",
        "tar must be told an absolute path to extract into.",
        vec![cmd("tar")],
        Some(Check::Requires { when: "tar".to_string(), required: vec![token], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&shell_item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
}
