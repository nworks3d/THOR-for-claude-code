//! Lines of a Claude Code transcript (`.jsonl`), as the tests write them.
//! Every test program that declares this file uses a part of it.
#![allow(dead_code)]

use serde_json::{json, Value};

/// `line` with the folder `cwd` named in it, when there is one.
fn in_folder(mut line: Value, cwd: Option<&str>) -> String {
    if let Some(cwd) = cwd {
        line["cwd"] = Value::String(cwd.to_string());
    }
    line.to_string()
}

/// What the person typed, at `at`.
pub fn person(at: &str, text: &str, cwd: Option<&str>) -> String {
    in_folder(json!({"type":"user","timestamp":at,"message":{"role":"user","content":text}}), cwd)
}

/// What the assistant said, at `at`.
pub fn assistant(at: &str, text: &str, cwd: Option<&str>) -> String {
    in_folder(json!({"type":"assistant","timestamp":at,"message":{"role":"assistant","content":[{"type":"text","text":text}]}}), cwd)
}

/// A tool call of the assistant, at `at`.
pub fn tool_call(at: &str, cwd: Option<&str>, name: &str, input: Value) -> String {
    in_folder(json!({"type":"assistant","timestamp":at,"message":{"role":"assistant","content":[{"type":"tool_use","name":name,"input":input}]}}), cwd)
}

/// The Bash call that runs `serve inventory`, the one the tidy step shows its proposal after.
pub fn inventory_call(at: &str, cwd: Option<&str>) -> String {
    tool_call(at, cwd, "Bash", json!({"command":"\"C:/thor2/serve.exe\" --db x inventory"}))
}
