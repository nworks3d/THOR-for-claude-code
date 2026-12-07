//! Proof, against the REAL compiled `serve` binary, that a session start in a git repo names a
//! file of the repo root that differs from the shared tool it is a copy of.

mod common;
#[path = "common/hook.rs"]
mod hook;

use std::path::Path;

fn start(db: &Path, cwd: &Path) -> String {
    let payload = serde_json::json!({"session_id": "s1", "hook_event_name": "SessionStart", "source": "startup", "cwd": cwd.to_string_lossy()});
    hook::hook(db).run(payload.to_string()).context_ok()
}

#[test]
fn a_differing_copy_is_named_at_the_start_and_an_identical_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let tools = dir.path().join("tools");
    let tool = tools.join("structure-kit");
    std::fs::create_dir_all(&tool).unwrap();
    std::fs::write(tool.join("README.txt"), "Checks a project's folder structure.\nCopied into repos: structure-check.mjs\n").unwrap();
    std::fs::write(tool.join("structure-check.mjs"), "shared version\n").unwrap();
    std::fs::write(thor_core::sidecar::beside(&db, "work-folders.json"), serde_json::json!({ "tools": tools.display().to_string() }).to_string()).unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("structure-check.mjs"), "old copy\n").unwrap();

    let said = start(&db, &repo);
    assert!(said.contains("structure-check.mjs in this repo differs from the shared tool 'structure-kit'"), "{said}");

    std::fs::write(repo.join("structure-check.mjs"), "shared version\n").unwrap();
    let quiet = start(&db, &repo);
    assert!(!quiet.contains("differs from the shared tool"), "{quiet}");
}
