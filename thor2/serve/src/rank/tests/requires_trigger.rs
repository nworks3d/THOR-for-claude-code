//! A rule whose check is `requires` is bound to every command that can create its
//! trigger, so the refusal reaches them all. Its TEXT is advice only when the call
//! carries the trigger.

use super::*;
use model::item::Check;
use serde_json::json;

const TRIGGER: &str = "rebuild-prod";
const ANSWER: &str = "go-owner";

fn deploy_gate() -> LiveItem {
    let mut c = base("deploy-gate", Kind::Rule);
    c.item.severity = Some(Severity::Irreversible);
    c.item.text = "A production rebuild needs the owner's go.".to_string();
    c.item.bindings = ["touch", "echo", "Write", "Edit"]
        .iter()
        .map(|name| Binding::Target { kind: TargetKind::Command, value: name.to_string() })
        .chain([Binding::Moment(Action::Deploy)])
        .collect();
    c.item.check = Some(Check::Requires { when: TRIGGER.to_string(), required: vec![ANSWER.to_string()], exempt: Vec::new() });
    c
}

fn plain_note() -> LiveItem {
    let mut c = base("echo-note", Kind::Rule);
    c.item.text = "Echo goes to stdout.".to_string();
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "echo".to_string() }];
    c
}

/// The input the moment-of-action hook builds for a shell call.
fn shell_call(command: &str) -> (ServeInput, serde_json::Value) {
    let tool_input = json!({ "command": command });
    let mut input = ServeInput::default();
    input.add_command(command);
    input.add_call_input(&tool_input);
    (input, tool_input)
}

/// The input the hook builds for a file tool call.
fn file_call(tool: &str, path: &str, text: &str) -> (ServeInput, serde_json::Value) {
    let tool_input = json!({ "file_path": path, "content": text });
    let mut input = ServeInput::default();
    input.add_tool_name(tool);
    input.add_call_input(&tool_input);
    input.add_file(path);
    (input, tool_input)
}

fn refused(items: &[LiveItem], tool: &str, tool_input: &serde_json::Value) -> bool {
    let content = crate::guard_verdict::tool_input_values(tool_input);
    let command = tool_input.get("command").and_then(|c| c.as_str());
    crate::absent_guard::find_requires_violation(items, tool, command, &content).is_some()
}

#[test]
fn the_rule_is_not_shown_on_a_call_without_its_trigger() {
    let items = [deploy_gate(), plain_note()];
    for command in ["echo ok", "sleep 15; echo ok", "touch notes.txt"] {
        let (input, tool_input) = shell_call(command);
        let shown = ids(select(&items, &input));
        assert!(!shown.contains(&"deploy-gate".to_string()), "{command}: {shown:?}");
        assert!(!refused(&items, "Bash", &tool_input), "{command} owes no answer");
    }
    let (input, tool_input) = file_call("Edit", "docs/notes.md", "some text");
    assert!(!ids(select(&items, &input)).contains(&"deploy-gate".to_string()));
    assert!(!refused(&items, "Edit", &tool_input));
}

#[test]
fn a_rule_without_a_check_is_still_shown_on_the_same_call() {
    let items = [deploy_gate(), plain_note()];
    let (input, _) = shell_call("sleep 15; echo ok");
    assert_eq!(ids(select(&items, &input)), vec!["echo-note"]);
}

#[test]
fn the_rule_is_shown_and_refused_on_a_call_that_creates_the_trigger_without_the_answer() {
    let items = [deploy_gate()];
    let (input, tool_input) = shell_call(&format!("touch {TRIGGER}"));
    assert_eq!(ids(select(&items, &input)), vec!["deploy-gate"]);
    assert!(refused(&items, "Bash", &tool_input));

    let (input, tool_input) = file_call("Write", &format!("C:/work/{TRIGGER}"), "x");
    assert_eq!(ids(select(&items, &input)), vec!["deploy-gate"]);
    assert!(refused(&items, "Write", &tool_input));
}

#[test]
fn the_rule_is_shown_and_not_refused_when_the_call_carries_the_answer() {
    let items = [deploy_gate()];
    let (input, tool_input) = shell_call(&format!("echo {ANSWER} > {TRIGGER}"));
    assert_eq!(ids(select(&items, &input)), vec!["deploy-gate"]);
    assert!(!refused(&items, "Bash", &tool_input));
}

#[test]
fn a_moment_that_reaches_the_rule_does_not_show_it_without_the_trigger() {
    // `deploy` is detected from the command, which says nothing of the trigger.
    let items = [deploy_gate()];
    let mut input = ServeInput::default();
    input.add_moment(Action::Deploy);
    input.add_call_input(&json!({ "command": "fly deploy" }));
    assert!(select(&items, &input).is_empty());
    // Without the call text (check, why, doctor) nothing is held back.
    let mut bare = ServeInput::default();
    bare.add_moment(Action::Deploy);
    assert_eq!(ids(select(&items, &bare)), vec!["deploy-gate"]);
}

#[test]
fn a_trigger_that_names_its_binding_is_carried_by_any_call_that_reaches_it() {
    let mut gate = deploy_gate();
    gate.item.check = Some(Check::Requires { when: "Write".to_string(), required: vec![ANSWER.to_string()], exempt: Vec::new() });
    let items = [gate];
    let (input, _) = file_call("Write", "docs/notes.md", "text");
    assert_eq!(ids(select(&items, &input)), vec!["deploy-gate"]);
    let (input, _) = shell_call("echo ok");
    assert!(select(&items, &input).is_empty(), "echo reaches a binding but is not the named trigger");
}
