use super::*;

/// FIELD TEST 12, R4: the serving path read every call in the sh dialect,
/// where a backslash is an escape, so `node tools\push.mjs` became the word
/// `toolspush.mjs` and a rule anchored at `node tools/push.mjs` never fired
/// for the PowerShell spelling. A PowerShell call is read as PowerShell now.
#[test]
fn a_powershell_call_with_a_backslash_path_reaches_a_forward_slash_command_anchor() {
    let mut rule = base("push-rule", Kind::Rule);
    rule.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "node tools/push.mjs".to_string() }];
    let facts = [rule];
    let running_in = |command: &str, dialect: crate::shell::Dialect| {
        let mut input = ServeInput { dialect, ..ServeInput::default() };
        input.add_command(command);
        ids(select(&facts, &input))
    };
    use crate::shell::Dialect::{PowerShell, Sh};
    for command in ["node tools\\push.mjs 10.0.0.9", "node .\\tools\\push.mjs 10.0.0.9", "node tools/push.mjs 10.0.0.9"] {
        assert_eq!(running_in(command, PowerShell), vec!["push-rule".to_string()], "{command}");
    }
    assert_eq!(running_in("node tools/push.mjs 10.0.0.9", Sh), vec!["push-rule".to_string()]);
    for command in ["node tools/pushx.mjs 10.0.0.9", "node other/push.mjs 10.0.0.9", "node tools\\pushx.mjs 10.0.0.9"] {
        assert!(running_in(command, PowerShell).is_empty(), "{command}");
    }
}

/// THE DEFECT: a read-only `cat server/package.json | grep
/// test` served facts about changing that file.
#[test]
fn a_read_only_call_does_not_serve_advice_about_changing_the_file_it_reads() {
    let facts = [
        fact_at("bump", Kind::Rule, "server/package.json", "Bump the version with the set-version script."),
        fact_at("what", Kind::Orientation, "server/package.json", "The suite version lives in this file."),
    ];
    assert!(select(&facts, &running("cat server/package.json | grep -n test")).is_empty());
    assert!(select(&facts, &running("git diff --stat server/package.json")).is_empty());
    // The same file, changed: both come back.
    assert_eq!(ids(select(&facts, &running("sed -i s/1/2/ server/package.json"))).len(), 2);
    assert_eq!(ids(select(&facts, &running("cat server/package.json > copy.json"))).len(), 2);
    assert_eq!(ids(select(&facts, &running("npm install left-pad && cat server/package.json"))).len(), 2);
}

/// A fact that is about reading - it names the very tool - still arrives
/// (the grep trap in a log file).
#[test]
fn a_read_only_call_still_serves_a_fact_that_names_the_reader() {
    let facts = [fact_at("trap", Kind::Rule, "logs/app.log", "A grep on this log misses lines with a NUL byte; use rg -a.")];
    assert_eq!(ids(select(&facts, &running("grep -n error logs/app.log"))), vec!["trap"]);
    // Another reader is not named, so it stays quiet.
    assert!(select(&facts, &running("tail -n 5 logs/app.log")).is_empty());
}

/// Only a place-only match is held back: a fact reached through its command
/// anchor, a moment or a host is served as before.
#[test]
fn a_read_only_call_serves_what_another_binding_reached() {
    let mut by_command = fact_at("cmd", Kind::Rule, "server/package.json", "Bump the version.");
    by_command.item.bindings.push(Binding::Target { kind: TargetKind::Command, value: "cat".to_string() });
    assert_eq!(ids(select(&[by_command], &running("cat server/package.json"))), vec!["cmd"]);
}

/// The other half of the report: an anchor on package-lock.json must never
/// be reached by package.json (and the reverse), read-only or not.
#[test]
fn a_lock_file_anchor_is_not_reached_by_the_manifest_next_to_it() {
    let lock = || fact_at("lock", Kind::Rule, "server/package-lock.json", "Regenerate with npm install.");
    let manifest = fact_at("manifest", Kind::Rule, "server/package.json", "Bump the version.");
    assert!(select(&[lock()], &running("sed -i s/1/2/ server/package.json")).is_empty());
    assert!(select(&[manifest], &running("sed -i s/1/2/ server/package-lock.json")).is_empty());
    assert_eq!(ids(select(&[lock()], &running("sed -i s/1/2/ server/package-lock.json"))), vec!["lock"]);
}

fn bound_to_command(id: &str, anchor: &str) -> LiveItem {
    let mut c = base(id, Kind::Rule);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: anchor.to_string() }];
    c
}

fn tool_call(name: &str) -> ServeInput {
    let mut input = ServeInput::default();
    input.add_tool_name(name);
    input
}

/// THE SERVING SIDE OF THE TOOL-NAME FIX (the guards were fixed first,
/// `shell::tool_segment`): an anchor spelled exactly as the tool still
/// reaches that tool's call.
#[test]
fn an_anchor_spelled_as_the_tool_still_reaches_the_tool_call() {
    for tool in ["Agent", "Workflow", "Write", "Grep"] {
        let facts = [bound_to_command("on-tool", tool)];
        assert_eq!(ids(select(&facts, &tool_call(tool))), vec!["on-tool"], "{tool}");
    }
    let facts = [bound_to_command("on-mcp", "mcp__thor__remember")];
    assert_eq!(ids(select(&facts, &tool_call("mcp__thor__remember"))), vec!["on-mcp"]);
}

/// A lower-case shell word is not the tool of the same name: a note about
/// the shell program `grep` was served on every call of the Grep tool.
#[test]
fn a_shell_word_anchor_no_longer_reaches_the_tool_of_the_same_name() {
    for (anchor, tool) in [("grep", "Grep"), ("agent", "Agent"), ("write", "Write"), ("glob", "Glob")] {
        let facts = [bound_to_command("on-shell-word", anchor)];
        assert!(select(&facts, &tool_call(tool)).is_empty(), "{anchor} must not reach the {tool} tool");
    }
}

/// The shell program itself still gets its note, alone or inside a
/// compound call.
#[test]
fn a_shell_call_still_reaches_its_command_anchor() {
    let facts = [bound_to_command("on-grep", "grep")];
    assert_eq!(ids(select(&facts, &running("grep -P x file"))), vec!["on-grep"]);
    assert_eq!(ids(select(&facts, &running("cd repo && grep -rn x ."))), vec!["on-grep"]);
    assert!(select(&facts, &running("ls")).is_empty());
}

/// The Grep and Glob TOOLS are offered as a tool name, not as a shell
/// command: a search of the place a fact is anchored at still draws it
/// Whatever the fact says.
#[test]
fn a_grep_tool_call_is_not_a_read_only_shell_call() {
    let facts = [fact_at("anchored", Kind::Orientation, "src/lib.rs", "This file is generated.")];
    let mut input = ServeInput::default();
    input.add_tool_name("Grep");
    input.add_target(TargetKind::Path, "src/lib.rs");
    assert_eq!(ids(select(&facts, &input)), vec!["anchored"]);
}

// ------------------------------------------- a command anchors like a file
