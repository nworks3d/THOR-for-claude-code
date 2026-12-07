//! Proof, against the REAL compiled `serve` binary, that an instruction file (CLAUDE.md and the
//! like) changed while a session runs reaches that session at its next typed prompt, once, and
//! that a probe run (`--no-record`) writes nothing.

mod common;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/prompt_payload.rs"]
mod prompt_payload;

use std::path::Path;

fn run(db: &Path, config: &Path, payload: String, no_record: bool) -> String {
    let serve = hook::hook(db).env("CLAUDE_CONFIG_DIR", config);
    let serve = if no_record { serve.arg("--no-record") } else { serve };
    serve.run(payload).context_ok()
}

fn start(db: &Path, config: &Path, cwd: &Path, session: &str) {
    let payload = serde_json::json!({"session_id": session, "hook_event_name": "SessionStart", "source": "startup", "cwd": cwd.to_string_lossy()});
    run(db, config, payload.to_string(), false);
}

fn prompt(db: &Path, config: &Path, cwd: &Path, session: &str, no_record: bool) -> String {
    run(db, config, prompt_payload::prompt_payload(session, cwd, "please carry on with the work"), no_record)
}

#[test]
fn a_changed_instruction_file_is_handed_over_once() {
    let dir = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let user_file = config.path().join("CLAUDE.md");
    let project_file = work.path().join("AGENTS.md");
    std::fs::write(&user_file, "never push\nalways test\n").unwrap();
    std::fs::write(&project_file, "project rule\n").unwrap();

    start(&db, config.path(), work.path(), "s1");
    assert!(prompt(&db, config.path(), work.path(), "s1", false).is_empty(), "nothing changed, nothing is said");

    std::fs::write(&user_file, "never push\nalways test and build\n").unwrap();
    std::fs::remove_file(&project_file).unwrap();

    let probe = prompt(&db, config.path(), work.path(), "s1", true);
    assert!(probe.is_empty(), "a probe run hands nothing over: {probe}");
    let handed = prompt(&db, config.path(), work.path(), "s1", false);
    assert!(handed.contains("An instruction file changed while this session ran"), "{handed}");
    assert!(handed.contains("- always test\n+ always test and build"), "{handed}");
    assert!(!handed.contains("never push"), "an unchanged line is not repeated: {handed}");
    assert!(handed.contains("was removed while this session ran"), "{handed}");
    assert!(prompt(&db, config.path(), work.path(), "s1", false).is_empty(), "the prompt after says nothing");

    let other = prompt(&db, config.path(), work.path(), "s2", false);
    assert!(!other.contains("instruction file"), "a session never recorded is only recorded: {other}");
}
