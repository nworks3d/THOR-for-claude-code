//! WHAT THE HOOK KEEPS BETWEEN CALLS FOLLOWS THE MEMORY.
//!
//! Every tool call starts the hook program, and three things it needs were read from the whole
//! memory each time: the project names, the rules that can refuse a call, and the verdicts
//! (on a memory of 400 MB that is most of the time of a call with nothing to judge). Each is kept beside the memory under the state of the notes
//! it was read from. A kept list that outlived a change would let a new rule sleep or keep a
//! retracted one refusing, so this runs the real `serve hook` around every kind of change.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::Stdio;

use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use thor_core::event_store::EventStore;

const SESSION: &str = "0c0c0c0c-1111-4222-8333-666666666666";

fn ban(id: &str, tool: &str, flag: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("probe rule {id}: {tool} never runs with `{flag}`, it takes the data along"),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: tool.to_string() }],
        severity: Some(Severity::Costly),
        project: None,
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some(format!("{tool} turns out to keep the data")),
        check: Some(Check::Forbidden { literals: vec![flag.to_string()] }),
    }
}

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn db(&self) -> PathBuf {
        self.dir.path().join("thor.db")
    }
    fn kept(&self, what: &str) -> PathBuf {
        self.dir.path().join(format!("thor.db.{what}.json"))
    }
    fn refused(&self, command: &str) -> bool {
        let payload = serde_json::json!({
            "hook_event_name": "PreToolUse", "session_id": SESSION, "cwd": self.dir.path().to_string_lossy(),
            "tool_name": "Bash", "tool_use_id": "toolu_kept", "tool_input": {"command": command},
        });
        let mut cmd = serve_command();
        cmd.arg("--db").arg(self.db()).arg("hook").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn serve");
        let _ = child.stdin.take().unwrap().write_all(payload.to_string().as_bytes());
        let out = child.wait_with_output().expect("wait serve");
        assert!(out.status.success(), "the hook must always exit 0");
        let text = String::from_utf8(out.stdout).unwrap();
        serde_json::from_str::<serde_json::Value>(text.trim()).ok().and_then(|v| v.get("decision").cloned()) == Some(serde_json::json!("block"))
    }
}

#[test]
fn a_rule_written_changed_or_retracted_after_the_list_was_kept_counts_at_the_next_call() {
    let fx = Fx { dir: tempfile::tempdir().unwrap() };
    let mut store = EventStore::new(&fx.db()).unwrap();
    let wipe = ban("acme-wipe-ban", "acme-tool", "--wipe");
    model::store::declare(&mut store, "s", "l", "a", &wipe).unwrap();
    drop(store);

    assert!(fx.refused("acme-tool --wipe cache"));
    assert!(!fx.refused("acme-clean --purge cache"));
    for what in ["scope-names", "checked-rules", "verdict-folds"] {
        assert!(fx.kept(what).exists(), "{what} is kept beside the memory");
    }
    assert!(fx.refused("acme-tool --wipe cache"), "the kept list refuses what the store refuses");

    // A NEW rule, written after the list was kept, refuses at the very next call.
    let mut store = EventStore::new(&fx.db()).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &ban("acme-purge-ban", "acme-clean", "--purge")).unwrap();
    drop(store);
    assert!(fx.refused("acme-clean --purge cache"), "a rule written since the list was kept is not asleep");

    // A rule that was CHANGED refuses what it says now, not what it said.
    let mut store = EventStore::new(&fx.db()).unwrap();
    let mut erase = wipe.clone();
    erase.text = "probe rule acme-wipe-ban: acme-tool never runs with `--erase`, it takes the data along".to_string();
    erase.check = Some(Check::Forbidden { literals: vec!["--erase".to_string()] });
    model::store::revise_because(&mut store, "s", "l", "a", &wipe, &erase, &wipe, Some("the acme-tool flag was renamed from --wipe to --erase")).unwrap();
    drop(store);
    assert!(fx.refused("acme-tool --erase cache"));
    assert!(!fx.refused("acme-tool --wipe cache"), "the old wording is gone with the change");

    // A RETRACTED rule stops refusing at the very next call.
    let mut store = EventStore::new(&fx.db()).unwrap();
    model::store::retract(&mut store, "s", "l", "a", "acme-purge-ban", "acme-clean --purge now keeps the data, the rule is wrong", None).unwrap();
    drop(store);
    assert!(!fx.refused("acme-clean --purge cache"), "a retracted rule does not live on in a kept list");
}

/// A kept file that is damaged, or that belongs to another state of the memory, is not used.
#[test]
fn a_kept_file_that_is_damaged_or_out_of_date_is_worked_out_again() {
    let fx = Fx { dir: tempfile::tempdir().unwrap() };
    let mut store = EventStore::new(&fx.db()).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &ban("acme-wipe-ban", "acme-tool", "--wipe")).unwrap();
    drop(store);
    assert!(fx.refused("acme-tool --wipe cache"));
    // An empty list under the right name but an older state, and plain rubbish.
    std::fs::write(fx.kept("checked-rules"), r#"{"fingerprint":[0,0],"items":[]}"#).unwrap();
    assert!(fx.refused("acme-tool --wipe cache"), "a list of another state is not believed");
    for what in ["scope-names", "checked-rules", "verdict-folds"] {
        std::fs::write(fx.kept(what), "{ not json").unwrap();
    }
    assert!(fx.refused("acme-tool --wipe cache"), "a damaged file is worked out again");
}
