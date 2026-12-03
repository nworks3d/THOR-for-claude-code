use super::*;
use serde_json::json;

/// The rules of `store` with a route in `calls` that their bindings never reach, most calls first
/// (no time limit).
fn probe(store: &EventStore, calls: &[CallRow]) -> Vec<RouteGap> {
    probe_within(store, calls, None).unwrap().0
}


#[test]
fn the_host_search_ignores_case_in_the_line_and_in_the_words() {
    let search = any_of(&["Staging.Example.Test".to_string(), "deploy.PS1".to_string()]);
    assert!(search.is_match("ssh STAGING.example.test uptime"));
    assert!(search.is_match("run Deploy.ps1 now"));
    assert!(search.is_match("caf\u{e9} STAGING.example.test"), "a line with other letters is lowercased whole");
    assert!(!search.is_match("ssh production.example.test"));
}

fn rule(id: &str, text: &str, bindings: Vec<Binding>) -> Item {
    Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    }
}

fn call(id: &str, t: i64, tool: &str, input: serde_json::Value) -> CallRow {
    serde_json::from_value(json!({ "k": "c", "id": id, "t": t, "tool": tool, "in": input })).unwrap()
}

fn store_with(rule: &Item) -> EventStore {
    let mut store = EventStore::in_memory().unwrap();
    model::store::declare(&mut store, "s", "s", "owner", rule).unwrap();
    store
}

const HOST: &str = "127.0.0.1:27182";

fn fusion_rule() -> Item {
    rule(
        "no-new-bodies",
        "Make no new bodies through the fusion tool; edit the open ones.",
        vec![
            Binding::Target { kind: TargetKind::Host, value: HOST.to_string() },
            Binding::Target { kind: TargetKind::Command, value: "mcp__fusion__create_body".to_string() },
        ],
    )
}

/// The probe reads a relative anchor the way delivery does (`scoped_target_matches`): against
/// the project's working copy, so a rule on "README.md" is not reached by "docs/README.md".
#[test]
fn a_relative_anchor_is_read_against_the_working_copy_like_delivery() {
    let root = std::path::Path::new(if cfg!(windows) { "C:/work/checkout" } else { "/work/checkout" });
    let mut item = rule("readme-rule", "Keep the readme short.", vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }]);
    item.project = Some("p".to_string());
    let touching = |relative: &str| {
        let mut input = ServeInput::default();
        input.targets.push((TargetKind::Path, format!("{}/{relative}", root.display())));
        input
    };
    assert!(reached(&item, &touching("README.md"), &[], Some(root)), "the README at the root");
    assert!(!reached(&item, &touching("docs/README.md"), &[], Some(root)), "another file of the same name");
    assert!(reached(&item, &touching("docs/README.md"), &[], None), "with no working copy known the plain suffix rule stays");
}

/// The field case: a script that talks to the host, written and then run,
/// is a route the rule's bindings never reached.
#[test]
fn a_script_that_names_the_host_is_a_route_the_rule_never_reached() {
    let store = store_with(&fusion_rule());
    let calls = vec![
        call("w1", 100, "Write", json!({ "file_path": "C:/work/fusion-script.ps1", "content": format!("Invoke-RestMethod http://{HOST}/create") })),
        call("p1", 200, "PowerShell", json!({ "command": "powershell -File fusion-script.ps1" })),
        call("p2", 300, "PowerShell", json!({ "command": "Get-Date" })),
    ];
    let gaps = probe(&store, &calls);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    let gap = &gaps[0];
    assert_eq!((gap.rule.as_str(), gap.host.as_str()), ("no-new-bodies", HOST));
    assert_eq!(gap.calls, 2, "the write and the run both mention the host: {gap:?}");
    assert!(gap.example.contains("fusion-script.ps1"), "{}", gap.example);
    assert!(gap.revise.starts_with("mcp__thor__revise(id: \"no-new-bodies\"") && gap.revise.contains("fusion-script.ps1"), "{}", gap.revise);
    assert!(gap.revise.contains(HOST) && gap.revise.contains("mcp__fusion__create_body"), "the existing bindings are kept: {}", gap.revise);
    let text = lines(&gaps).join("\n");
    assert!(text.contains("route probe: rule 'no-new-bodies'") && text.contains("example:"), "{text}");
}

/// A record with no such call: the probe is silent.
#[test]
fn a_clean_record_gives_no_line() {
    let store = store_with(&fusion_rule());
    let calls = vec![
        call("p1", 100, "PowerShell", json!({ "command": "Get-ChildItem" })),
        call("w1", 200, "Write", json!({ "file_path": "notes.md", "content": "nothing about it" })),
    ];
    assert!(probe(&store, &calls).is_empty());
    assert!(lines(&probe(&store, &[])).is_empty());
}

/// A route the rule is already bound to is not listed, and the probe
/// changes nothing in the store.
#[test]
fn a_route_already_bound_is_not_listed_and_nothing_is_written() {
    let mut bound = fusion_rule();
    bound.bindings.push(Binding::Target { kind: TargetKind::Path, value: "C:/work/fusion-script.ps1".to_string() });
    let store = store_with(&bound);
    let before = store.get_next_seq().unwrap();
    let calls = vec![call(
        "w1",
        100,
        "Write",
        json!({ "file_path": "C:/work/fusion-script.ps1", "content": format!("curl http://{HOST}/x") }),
    )];
    assert!(probe(&store, &calls).is_empty(), "the script path is bound");
    assert_eq!(store.get_next_seq().unwrap(), before, "read-only");
}

/// The port: a URL with the port and a bare `ip:port` token both reach a
/// Host binding that names that port, so the probe no longer lists them
/// (the binding fires on them).
#[test]
fn a_call_the_host_binding_with_a_port_reaches_is_not_listed() {
    let store = store_with(&fusion_rule());
    let calls = vec![
        call("c1", 100, "Bash", json!({ "command": format!("curl http://{HOST}/x") })),
        call("c2", 200, "Bash", json!({ "command": format!("nc {HOST}") })),
        call("t1", 300, "mcp__fusion__create_body", json!({ "name": HOST })),
    ];
    assert!(probe(&store, &calls).is_empty(), "{:?}", probe(&store, &calls));
}

fn written(path: &str) -> CallRow {
    call("w", 100, "Write", json!({ "file_path": path, "content": format!("see http://{HOST}/create") }))
}

/// How many real calls the probe counts, and the example it shows, for a
/// record of one write of `path` and one shell call.
fn run_of(path: &str, tool: &str, command: &str) -> (usize, String) {
    let store = store_with(&fusion_rule());
    let calls = vec![written(path), call("p", 200, tool, json!({ "command": command }))];
    let gaps = probe(&store, &calls);
    gaps.first().map(|g| (g.calls, g.example.clone())).unwrap_or((0, String::new()))
}

/// The field case: a document that a command only edits, reads, copies or
/// moves is never a script that command runs.
#[test]
fn a_document_a_command_only_edits_is_not_a_route() {
    for command in [
        "sed -i 's/a/b/' CHANGELOG.md",
        "cat CHANGELOG.md",
        "cp CHANGELOG.md /tmp/old.md",
        "mv docs/CHANGELOG.md docs/OLD.md",
        "echo x >> docs/CHANGELOG.md",
        "git add docs/CHANGELOG.md",
    ] {
        let (calls, example) = run_of("C:/work/docs/CHANGELOG.md", "Bash", command);
        assert_eq!(calls, 0, "a document is no route, written or edited: {command}");
        assert!(example.is_empty(), "{command}: {example}");
    }
}

/// A plain mention of the host is text about it, not a route: a grep for
/// it, an agent brief, a tool argument, an Edit of a document.
#[test]
fn a_plain_mention_of_the_host_is_not_counted() {
    let store = store_with(&fusion_rule());
    let calls = vec![
        call("g", 100, "Bash", json!({ "command": format!("grep -rn '{HOST}' docs/") })),
        call("a", 200, "Agent", json!({ "prompt": format!("The fusion server listens on {HOST}; do not touch it.") })),
        call("e", 300, "Edit", json!({ "file_path": "C:/work/README.md", "old_string": "x", "new_string": format!("server at {HOST}") })),
        call("t", 400, "mcp__other__tool", json!({ "address": HOST })),
    ];
    assert!(probe(&store, &calls).is_empty(), "{:?}", probe(&store, &calls));
}

/// Writing the host into a script is counted, so the rule can be bound
/// before the route is first used.
#[test]
fn a_write_of_a_script_that_names_the_host_is_counted() {
    let store = store_with(&fusion_rule());
    let calls = vec![call("w", 100, "Write", json!({ "file_path": "C:/work/x.py", "content": format!("requests.get('http://{HOST}/x')") }))];
    let gaps = probe(&store, &calls);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert!(gaps[0].revise.contains("C:/work/x.py"), "{}", gaps[0].revise);
}

/// A bare file name is not enough: the same name in another folder is
/// another file.
#[test]
fn the_same_file_name_in_another_folder_is_not_the_script() {
    let (calls, _) = run_of("C:/other/run.ps1", "PowerShell", "powershell -File C:/work/run.ps1");
    assert_eq!(calls, 1);
    let (calls, _) = run_of("C:/work/run.ps1", "PowerShell", "powershell -File C:/other/run.ps1");
    assert_eq!(calls, 1);
    let (calls, _) = run_of("C:/other/run.sh", "Bash", "cd /work && ./run.sh");
    assert_eq!(calls, 2, "a relative path matches by suffix, so ./run.sh may be the written one");
    let (calls, _) = run_of("C:/other/run.sh", "Bash", "bash /work/run.sh");
    assert_eq!(calls, 1, "an absolute path names exactly one folder");
}

/// Every way a command really executes a file is a route.
#[test]
fn a_command_that_executes_the_file_is_a_route() {
    for (tool, path, command) in [
        ("Bash", "C:/work/x.js", "node C:/work/x.js --flag"),
        ("Bash", "C:/work/x.py", "python3 -u C:/work/x.py"),
        ("Bash", "C:/work/x.sh", "bash -x C:/work/x.sh"),
        ("Bash", "C:/work/x.sh", "C:/work/x.sh"),
        ("Bash", "C:/work/x.sh", "sudo FOO=1 C:/work/x.sh"),
        ("Bash", "C:/work/x.sh", "source C:/work/x.sh"),
        ("PowerShell", "C:/work/x.ps1", "powershell -NoProfile -ExecutionPolicy Bypass -File C:\\work\\x.ps1"),
        ("PowerShell", "C:/work/x.ps1", "pwsh C:/work/x.ps1"),
        ("PowerShell", "C:/work/x.ps1", "& 'C:\\work\\x.ps1' -a 1"),
        ("PowerShell", "C:/work/x.ps1", ". C:\\work\\x.ps1"),
        ("PowerShell", "C:/work/x.bat", "cmd /c C:\\work\\x.bat"),
    ] {
        let (calls, example) = run_of(path, tool, command);
        assert_eq!(calls, 2, "{command}");
        assert!(example.contains(&format!("runs {path}")), "{command}: {example}");
    }
}

/// An interpreter given inline code runs no file.
#[test]
fn inline_code_runs_no_file() {
    for command in ["node -e \"require('./x.js')\" x.js", "python -c 'print(1)' x.py", "powershell -Command \"cat x.ps1\""] {
        let path = if command.contains(".js") { "C:/work/x.js" } else if command.contains(".py") { "C:/work/x.py" } else { "C:/work/x.ps1" };
        let (calls, _) = run_of(path, "Bash", command);
        assert_eq!(calls, 1, "{command}");
    }
}

/// From the record on disk: a script written with the host and then run is
/// found by the two cheap passes, an unrelated call is never listed, and a
/// record that fits the budget gives no "stopped" line.
#[test]
fn lines_for_finds_the_script_route_in_the_record_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let rows = [
        call("w1", 100, "Write", json!({ "file_path": "C:/work/fusion-script.ps1", "content": format!("Invoke-RestMethod http://{HOST}/create") })),
        call("p1", 200, "PowerShell", json!({ "command": "powershell -File fusion-script.ps1" })),
        call("p2", 300, "PowerShell", json!({ "command": "Get-Date" })),
        call("p3", 400, "Bash", json!({ "command": "sed -i 's/a/b/' fusion-script.ps1.bak" })),
    ];
    let text: Vec<String> = rows.iter().map(|r| serde_json::to_string(r).unwrap()).collect();
    std::fs::write(corpus::calls_path(&db), text.join("\n") + "\n").unwrap();
    let store = store_with(&fusion_rule());
    let lines = lines_for(&db, &store, 500, Duration::from_secs(30), false);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("2 real call(s)") && lines[0].contains("runs C:/work/fusion-script.ps1"), "{}", lines[0]);
}

/// `serve sweep` is the longer look: it lists every rule and never sends
/// the reader to itself; doctor keeps its short list and the pointer.
#[test]
fn the_sweep_lists_every_rule_and_does_not_point_to_itself() {
    let gaps: Vec<RouteGap> = (0..MAX_RULES_LISTED + 3)
        .map(|i| RouteGap {
            rule: format!("r{i}"),
            host: "h".into(),
            bound_to: "host h".into(),
            reach: Reach::Now,
            calls: 1,
            example: "e".into(),
            revise: "v".into(),
        })
        .collect();
    let short = lines(&gaps);
    assert_eq!(short.len(), MAX_RULES_LISTED + 1);
    assert!(short.last().unwrap().contains("run serve sweep"));
    let all = lines_listing(&gaps, usize::MAX);
    assert_eq!(all.len(), gaps.len());
    assert!(all.iter().all(|l| !l.contains("serve sweep")), "{all:?}");
}

/// A probe past its deadline stops and says how far it got.
#[test]
fn a_probe_past_its_deadline_stops_early() {
    let store = store_with(&fusion_rule());
    let calls: Vec<CallRow> = (0..1000).map(|i| call(&format!("c{i}"), i, "Bash", json!({ "command": format!("curl http://{HOST}/x{i}") }))).collect();
    let past = Instant::now() - Duration::from_secs(1);
    let (_, stopped_at) = probe_within(&store, &calls, Some(past)).unwrap();
    assert!(stopped_at.is_some());
    let (gaps, stopped_at) = probe_within(&store, &calls, None).unwrap();
    assert!(stopped_at.is_none() && gaps.is_empty());
}

// ------------------------------------------------ the extended probe

fn in_folder(id: &str, t: i64, tool: &str, cwd: &str, command: &str) -> CallRow {
    serde_json::from_value(json!({ "k": "c", "id": id, "t": t, "tool": tool, "cwd": cwd, "in": { "command": command } })).unwrap()
}

/// A folder of its own, removed when the returned guard drops, holding `run.ps1`.
fn script_folder(content: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("run.ps1"), content).unwrap();
    dir
}

/// The content comes from the disk, read the way the hook reads it: a
/// script the Write record never saw (or saw clipped) is found, a relative
/// path is resolved against the call's own folder, and the gap says the
/// hook already reaches it.
#[test]
fn a_script_on_the_disk_is_found_by_its_content_and_labelled_as_reached() {
    let dir = script_folder(&format!("$u = 'http://{HOST}/create'\n"));
    let store = store_with(&fusion_rule());
    let cwd = dir.path().to_string_lossy().to_string();
    let calls = vec![in_folder("p1", 200, "PowerShell", &cwd, "powershell -File run.ps1")];
    let needles = needles_of(&rules_of(&store).unwrap());
    let disk = disk_scripts(&calls, &needles, None);
    let (gaps, _) = probe_with(&store, &calls, None, &disk).unwrap();
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(gaps[0].reach, Reach::Now);
    assert!(gaps[0].example.contains("run.ps1"), "{}", gaps[0].example);
    assert!(lines(&gaps)[0].contains("already offers this rule"), "{}", lines(&gaps)[0]);
    // The same call with no folder on record cannot be resolved: no read.
    let calls = vec![in_folder("p2", 200, "PowerShell", "", "powershell -File run.ps1")];
    let disk = disk_scripts(&calls, &needles, None);
    assert!(probe_with(&store, &calls, None, &disk).unwrap().0.is_empty());
}

/// A script that is gone from the disk is a gap the hook cannot reach, and
/// says why; its content still comes from the record.
#[test]
fn a_script_gone_from_the_disk_is_labelled_as_unreachable_with_its_reason() {
    let store = store_with(&fusion_rule());
    let write = call("w1", 100, "Write", json!({ "file_path": "C:/gone/fusion-script.ps1", "content": format!("curl http://{HOST}/x") }));
    // One run of the script per case, so each reason is asserted for its own call.
    for (command, reason) in [
        ("powershell -File C:/gone/fusion-script.ps1", "not on the disk"),
        ("powershell -File fusion-script.ps1", "folder cannot be told"),
    ] {
        let calls = vec![write.clone(), call("p1", 200, "PowerShell", json!({ "command": command }))];
        let needles = needles_of(&rules_of(&store).unwrap());
        let disk = disk_scripts(&calls, &needles, None);
        let (gaps, _) = probe_with(&store, &calls, None, &disk).unwrap();
        assert_eq!(gaps.len(), 1, "{command}: {gaps:?}");
        match gaps[0].reach {
            Reach::Cannot(why) => assert!(why.contains(reason), "{command}: {why}"),
            other => panic!("{command}: {other:?}"),
        }
        assert!(lines(&gaps)[0].contains("cannot reach this"), "{}", lines(&gaps)[0]);
    }
}

/// The tool-name route: a script that holds the last part of a bound MCP
/// tool is reported next to the host route.
#[test]
fn a_script_that_names_the_bound_tool_is_a_route() {
    let tool_rule = rule(
        "no-new-bodies",
        "Make no new bodies through the fusion tool.",
        vec![Binding::Target { kind: TargetKind::Command, value: "mcp__Autodesk_Fusion__fusion_mcp_execute".to_string() }],
    );
    let store = store_with(&tool_rule);
    let calls = vec![
        call("w1", 100, "Write", json!({ "file_path": "C:/work/fusion-script.ps1", "content": "name = \"fusion_mcp_execute\"" })),
        call("p1", 200, "PowerShell", json!({ "command": "powershell -File C:/work/fusion-script.ps1" })),
    ];
    let gaps = probe(&store, &calls);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(gaps[0].host, "fusion_mcp_execute");
    assert!(gaps[0].bound_to.contains("mcp__Autodesk_Fusion__fusion_mcp_execute"), "{}", gaps[0].bound_to);
    assert!(gaps[0].example.contains("which names the tool"), "{}", gaps[0].example);
}

/// The printed `revise` is checked against the write gate: a script place
/// that already holds a block's worth of facts would refuse a Path binding,
/// so the call binds the script's folder instead and says so.
#[test]
fn a_revise_the_gate_would_refuse_is_replaced_by_the_scripts_folder() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..model::item::MAX_ITEMS {
        let busy = rule(
            &format!("busy-{n}"),
            &format!("busy fact number {n} about the script"),
            vec![Binding::Target { kind: TargetKind::Path, value: "C:/work/fusion-script.ps1".to_string() }],
        );
        model::store::declare(&mut store, "s", "s", "owner", &busy).unwrap();
    }
    model::store::declare(&mut store, "s", "s", "owner", &fusion_rule()).unwrap();
    let calls = vec![
        call("w1", 100, "Write", json!({ "file_path": "C:/work/fusion-script.ps1", "content": format!("curl http://{HOST}/x") })),
        call("p1", 200, "PowerShell", json!({ "command": "powershell -File C:/work/fusion-script.ps1" })),
    ];
    let gaps = probe(&store, &calls);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert!(gaps[0].revise.contains("binds its folder C:/work instead"), "{}", gaps[0].revise);
    assert!(gaps[0].revise.contains("dir"), "{}", gaps[0].revise);
}
