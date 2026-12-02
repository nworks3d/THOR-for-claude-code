//! A project called like an everyday word does not send the assistant to its
//! folder every time somebody uses that word, against the REAL compiled
//! `serve` binary. The folder is called `Reizen`, which is also the Dutch for
//! "to travel": "ik wil reizen naar Spanje" is about a holiday, not about the
//! folder. Typed the way the folder is spelled, it still is.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;

use model::item::{Binding, Item, Kind, Severity};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use thor_core::event_store::{EventKind, EventStore};

fn rule_for(project: &str) -> Item {
    Item {
        id: format!("{project}-rule"),
        kind: Kind::Rule,
        text: format!("standing rule for {project}"),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Irreversible),
        project: Some(project.to_string()),
        tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX)],
        expires: None,
        key: None,
        falsifier: Some(format!("the standing rule for {project} turns out to be wrong")),
        check: None,
    }
}

/// The installer's registration of `root` for `key`, as a raw event.
fn register(store: &mut EventStore, key: &str, root: &Path) {
    let record = Item {
        id: model::store::project_opened_id(key),
        kind: Kind::Report,
        text: format!("Project {key}: a fixture record."),
        bindings: Vec::new(),
        severity: None,
        project: Some(key.to_string()),
        tags: vec!["project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&record).unwrap();
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-09-29T00:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(root.to_str().unwrap()).unwrap()
    );
    store.append_event("install", "install", model::store::INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    db: PathBuf,
    travel: PathBuf,
    shed: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let travel = dir.path().join("Reizen");
    let shed = dir.path().join("Tuinhuis");
    for repo in [&travel, &shed] {
        std::fs::create_dir_all(repo.join(".git")).unwrap();
    }
    let db = dir.path().join("store.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        for project in ["Reizen", "Tuinhuis"] {
            model::store::declare(&mut store, "s", "l", "a", &rule_for(project)).unwrap();
        }
        register(&mut store, "Reizen", &travel);
    }
    Fixture { _dir: dir, db, travel, shed }
}

/// What the serve binary printed for one prompt typed in `cwd`.
fn prompt(f: &Fixture, cwd: &Path, text: &str) -> String {
    let payload = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "prompt": text,
        "cwd": cwd.to_str().unwrap(),
        "session_id": "other-project-ordinary-word",
    });
    let mut child = serve_command()
        .arg("--db")
        .arg(&f.db)
        .arg("hook")
        .env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(payload.to_string().as_bytes());
    let out = child.wait_with_output().unwrap();
    serde_json::from_str::<serde_json::Value>(String::from_utf8_lossy(&out.stdout).trim())
        .ok()
        .and_then(|v| v["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string))
        .unwrap_or_default()
}

#[test]
fn an_everyday_word_that_is_also_a_project_name_does_not_send_the_assistant_to_that_folder() {
    let f = fixture();

    let about_a_holiday = prompt(&f, &f.shed, "ik wil volgend jaar reizen naar Spanje");
    assert!(!about_a_holiday.contains("This message is about"), "{about_a_holiday}");

    let about_the_folder = prompt(&f, &f.shed, "wat staat er in Reizen?");
    assert!(about_the_folder.contains("This message is about Reizen"), "{about_the_folder}");
    assert!(about_the_folder.contains(&f.travel.display().to_string()), "the folder is named: {about_the_folder}");
}
