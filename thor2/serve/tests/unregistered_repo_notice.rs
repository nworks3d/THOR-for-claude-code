//! A git folder THOR has no memory for yet says so at session start, through the real compiled
//! `serve hook`, with the one command that registers it. A registered repository, a plain subject
//! folder and a folder that is no repository say nothing of the kind.

mod common;
#[path = "common/register.rs"]
mod register;
#[path = "common/hook.rs"]
mod hook;

use std::path::{Path, PathBuf};
use thor_core::event_store::EventStore;

/// The home folder of one test: beside the store folder, so no test shares it with another.
fn home_of(db: &Path) -> PathBuf {
    let home = db.parent().and_then(Path::parent).expect("the store sits in a folder of the test").join("home");
    std::fs::create_dir_all(&home).unwrap();
    home
}

fn start(db: &Path, cwd: &Path, session: &str) -> String {
    let payload = serde_json::json!({ "hook_event_name": "SessionStart", "source": "startup", "session_id": session, "cwd": cwd.to_string_lossy() });
    hook::hook(db).home(&home_of(db)).current_dir(cwd).env_remove("CLAUDE_CODE_ENTRYPOINT").run(payload).context_ok()
}

fn register(db: &Path, key: &str, root: &Path) {
    register::register_project(&mut EventStore::new(db).unwrap(), key, root);
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("store")).unwrap();
    let db = dir.path().join("store").join("store.db");
    EventStore::new(&db).unwrap();
    (dir, db)
}

fn repo(dir: &Path, name: &str) -> PathBuf {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    root
}

#[test]
fn an_unregistered_git_folder_is_told_how_to_get_a_memory_and_nothing_else_is() {
    let (dir, db) = fixture();
    let fresh = repo(dir.path(), "calculator");
    let said = start(&db, &fresh, "s1");
    assert!(said.contains("is a git project that THOR has no memory for yet"), "{said}");
    assert!(said.contains("install") && said.contains("--db"), "it names the one command: {said}");
    assert!(said.contains("yes or no"), "a beginner is only asked yes or no: {said}");

    // Registered: the line is gone.
    let registered = repo(dir.path(), "shop");
    register(&db, "shop", &registered);
    assert!(!start(&db, &registered, "s2").contains("no memory for yet"));

    // A plain subject folder with its own marker, and a folder that is no repository.
    let topic = dir.path().join("garden");
    std::fs::create_dir_all(&topic).unwrap();
    std::fs::write(topic.join(".thor-project"), "garden\n").unwrap();
    assert!(!start(&db, &topic, "s3").contains("no memory for yet"));
    let plain = dir.path().join("loose");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(!start(&db, &plain, "s4").contains("no memory for yet"));
}
