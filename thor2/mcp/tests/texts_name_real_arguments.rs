//! EVERY TOOL CALL A TEXT SPELLS OUT USES ARGUMENTS THE TOOL REALLY HAS.
//!
//! THOR's refusals, holds and notes tell the assistant the exact call to make
//! next, written out as `mcp__thor__revise(id: "...", targets: [...])`. Two of
//! those texts named an argument that does not exist (`bindings:`), so the
//! assistant that followed them was refused a second time (audit of
//! 2026-11-29). The tools refuse an unknown argument, so a text that names one
//! is a dead end. This test walks the source of the three crates that hold
//! such texts and checks every argument name of every spelled-out call
//! against the tool's own argument list.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn fields_of(schema: schemars::Schema) -> BTreeSet<String> {
    let value = serde_json::to_value(schema).unwrap();
    value["properties"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default()
}

/// The argument names of one spelled-out call: the words that stand right
/// after the opening bracket or after a comma, outside quotes, and end in a
/// colon. `inside` is the text between the brackets as it stands in the
/// source (quotes are written `\"` there).
fn argument_names(inside: &str) -> Vec<String> {
    let plain = inside.replace("\\\"", "\"").replace("\\\n", " ");
    let mut names = Vec::new();
    let mut quoted = false;
    let mut depth = 0i32;
    let mut at_start = true;
    let mut word = String::new();
    for c in plain.chars() {
        if c == '"' {
            quoted = !quoted;
            at_start = false;
            word.clear();
            continue;
        }
        if quoted {
            continue;
        }
        match c {
            '[' | '{' | '<' => depth += 1,
            ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
        if depth > 0 {
            word.clear();
            continue;
        }
        if c == ',' {
            at_start = true;
            word.clear();
        } else if c.is_ascii_lowercase() || c == '_' {
            if at_start {
                word.push(c);
            }
        } else if c == ':' {
            if at_start && !word.is_empty() {
                names.push(word.clone());
            }
            at_start = false;
            word.clear();
        } else if !c.is_whitespace() {
            at_start = false;
            word.clear();
        }
    }
    names
}

#[test]
fn every_spelled_out_tool_call_names_arguments_the_tool_has() {
    let tools: Vec<(&str, BTreeSet<String>)> = vec![
        ("remember", fields_of(schemars::schema_for!(mcp::RememberArgs))),
        ("revise", fields_of(schemars::schema_for!(mcp::ReviseArgs))),
        ("retract", fields_of(schemars::schema_for!(mcp::RetractArgs))),
        ("mark", fields_of(schemars::schema_for!(mcp::MarkArgs))),
        ("get", fields_of(schemars::schema_for!(mcp::GetArgs))),
        ("history", fields_of(schemars::schema_for!(mcp::HistoryArgs))),
        ("pin", fields_of(schemars::schema_for!(mcp::PinArgs))),
        ("unpin", fields_of(schemars::schema_for!(mcp::UnpinArgs))),
        ("lookup", fields_of(schemars::schema_for!(mcp::LookupArgs))),
    ];
    for (tool, fields) in &tools {
        assert!(fields.contains("id") || *tool == "lookup", "the argument list of {tool} was read: {fields:?}");
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "../serve/src", "../model/src", "../ops/src"] {
        sources(&here.join(folder), &mut files);
    }
    let mut calls = 0;
    let mut wrong: Vec<String> = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        for (tool, fields) in &tools {
            let opening = format!("mcp__thor__{tool}(");
            for (at, _) in text.match_indices(&opening) {
                let rest = &text[at + opening.len()..];
                let Some(end) = rest.find(')') else { continue };
                let inside = &rest[..end.min(600)];
                calls += 1;
                for name in argument_names(inside) {
                    if !fields.contains(&name) {
                        let line = text[..at].matches('\n').count() + 1;
                        wrong.push(format!("{}:{line}: mcp__thor__{tool} has no argument '{name}'", file.display()));
                    }
                }
            }
        }
    }
    assert!(calls > 40, "the walk found the spelled-out calls: {calls}");
    assert!(wrong.is_empty(), "texts that name an argument the tool does not have:\n{}", wrong.join("\n"));
}

#[test]
fn the_reader_finds_the_names_and_nothing_else() {
    let names = argument_names(r#"id: \"{id}\", targets: [<every target it has now>, {{\"kind\": \"path\", \"value\": \"x\"}}], because: \"why: it moved\""#);
    assert_eq!(names, vec!["id", "targets", "because"]);
    assert_eq!(argument_names(r#"id: \"<id>\", noise: true"#), vec!["id", "noise"]);
    assert_eq!(argument_names(r#"id: \"x\", bindings: <its bindings>"#), vec!["id", "bindings"]);
}
