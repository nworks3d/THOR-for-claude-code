//! A `requires` check looks for its required literals in the SAME command
//! segment as the call that triggers it, not anywhere in the line.
//!
//! `git log... -- x.test.js && cd server && node --test 2>&1 | tail -25` is
//! refused by the rule that wants `node --test` to carry a reporter, a timeout
//! or a `.test.js` file, because the `.test.js` in the `git log` part is a
//! different command and so is not an answer.

mod common;
#[path = "common/bash_payload.rs"]
mod bash_payload;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/rules.rs"]
mod rules;

use bash_payload::bash_payload;
use model::item::{Binding, Item, TargetKind};
use std::path::{Path, PathBuf};

fn fixture(dir: &Path) -> PathBuf {
    let db = dir.join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
    let item = Item {
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "node --test".to_string() }],
        check: Some(rules::requires("node --test", &["--test-reporter", "--test-timeout", ".test.js"])),
        ..rules::rule_item("node-test-needs-a-timeout", "node --test must carry --test-reporter, --test-timeout or a .test.js file")
    };
    model::store::declare(&mut store, "s", "l", "a", &item).expect("the write gate must accept the rule");
    db
}

fn run_bash(db: &Path, cwd: &Path, command: &str) -> String {
    hook::hook(db).run(bash_payload("s1", cwd, command)).stdout_ok()
}

fn blocked(out: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(out.trim()).ok().and_then(|v| v.get("decision").cloned())
        == Some(serde_json::json!("block"))
}

#[test]
fn a_required_literal_in_another_command_of_the_line_does_not_answer() {
    let dir = tempfile::tempdir().unwrap();
    let db = fixture(dir.path());
    for command in [
        "git log --oneline -- server/test/a.test.js && cd server && node --test 2>&1 | tail -25",
        "echo --test-timeout=5 && node --test | tail",
        "node --test && node --test b.test.js",
    ] {
        let out = run_bash(&db, dir.path(), command);
        assert!(blocked(&out), "{command} must be refused: {out}");
        assert!(out.contains("node-test-needs-a-timeout"), "{out}");
    }
}

#[test]
fn a_required_literal_in_the_triggering_command_still_answers() {
    let dir = tempfile::tempdir().unwrap();
    let db = fixture(dir.path());
    for command in [
        "node --test --test-timeout=120000 2>&1 | tail -25",
        "cd server && node --test test/a.test.js",
        "git log -- x.test.js && node --test --test-reporter=spec",
        "node --test --test-timeout=1000 && node --test b.test.js",
    ] {
        let out = run_bash(&db, dir.path(), command);
        assert!(!blocked(&out), "{command} must pass: {out}");
    }
}
