//! Tests of the first four outcomes: an untryable check, A4, a check false right now, a whole-command ban, and a forbidden check on a tool.

use super::*;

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
/// when the write attaches it (the leak).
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
/// named lands; its verdict reads Undecided("A4:...") and the receipt names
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
