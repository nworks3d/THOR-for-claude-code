use super::*;
use std::process::Command;
use model::item::{Binding, Item, Kind};
use thor_core::backup::export_segments;
use thor_core::event_store::EventKind;

mod selective_pull;
mod sources_and_rulebook;
mod whole_pull;

fn rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("rule {id} says something worth keeping"),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    }
}

struct World {
    _dir: tempfile::TempDir,
    main: EventStore,
    repo: PathBuf,
    copy: PathBuf,
}

/// A main store exported as small segments into a fake backup clone, and a
/// path where the copy will live.
fn world(events: usize) -> World {
    let dir = tempfile::tempdir().unwrap();
    let mut main = EventStore::new(&dir.path().join("main.db")).unwrap();
    for i in 0..events {
        model::store::declare(&mut main, "s", "s", "s", &rule(&format!("r{i}"))).unwrap();
    }
    let repo = dir.path().join("clone");
    std::fs::create_dir_all(repo.join("thor2")).unwrap();
    export_segments(&main, &repo.join("thor2"), 2_000).unwrap();
    let copy_dir = dir.path().join("laptop");
    std::fs::create_dir_all(&copy_dir).unwrap();
    World { _dir: dir, main, repo, copy: copy_dir.join("thor.db") }
}

fn opts(w: &World) -> PullOptions {
    PullOptions { repo: Some(w.repo.clone()), no_fetch: true, ..Default::default() }
}

fn tip_of(db: &Path) -> (i64, String) {
    EventStore::open_read_only(db).unwrap().contiguous_tip().unwrap()
}

fn run_git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

// ---------------------------------------------------------------- selective copy

const CANARY_BETA: &str = "CANARYBETAXQZ";

const CANARY_SECRET_CMD: &str = "CANARYSESSIONCOMMANDXQZ";

fn scoped(id: &str, project: Option<&str>, words: &str) -> Item {
    Item { project: project.map(str::to_string), text: format!("{id} {words}"), ..rule(id) }
}

/// A main store with two projects, general rules and telemetry that carries
/// session text, exported as a fake backup folder.
fn mixed_world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let mut main = EventStore::new(&dir.path().join("main.db")).unwrap();
    let items = [
        scoped("alpha-one", Some("alpha"), "keeps the alpha pipeline honest every release"),
        scoped("alpha-two", Some("alpha"), "guards the alpha database migrations carefully"),
        scoped("beta-one", Some("beta"), &format!("{CANARY_BETA} describes the beta customer contract")),
        scoped("general-one", None, "never commit credentials into any repository whatsoever"),
    ];
    for item in &items {
        model::store::declare(&mut main, "s", "s", "s", item).unwrap();
    }
    // Telemetry that holds text from the session it happened in.
    let refusal = serde_json::json!({ "target": CANARY_SECRET_CMD }).to_string();
    main.append_event("s", "s", "hook", EventKind::GateRefused, "alpha-one", None, &refusal).unwrap();
    let served = serde_json::json!({ "served_at": "2026-01-01T00:00:00Z", "trigger": CANARY_SECRET_CMD }).to_string();
    main.append_event("s", "s", "hook", EventKind::ItemServed, "general-one", None, &served).unwrap();
    let repo = dir.path().join("clone");
    std::fs::create_dir_all(repo.join("thor2")).unwrap();
    export_segments(&main, &repo.join("thor2"), 2_000).unwrap();
    let copy_dir = dir.path().join("laptop");
    std::fs::create_dir_all(&copy_dir).unwrap();
    World { _dir: dir, main, repo, copy: copy_dir.join("thor.db") }
}

fn selecting(w: &World, scopes: &[&str], global: bool) -> PullOptions {
    PullOptions {
        repo: Some(w.repo.clone()),
        no_fetch: true,
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        include_global: global,
        ..Default::default()
    }
}

fn remembered(w: &World) -> PullOptions {
    PullOptions { repo: Some(w.repo.clone()), no_fetch: true, ..Default::default() }
}

fn ids_in(db: &Path) -> Vec<String> {
    let store = EventStore::open_read_only(db).unwrap();
    let mut ids: Vec<String> = serve::live::live_items(&store).unwrap().into_iter().map(|i| i.id).collect();
    ids.sort();
    ids
}

/// Every byte the copy has on disk: the store file and its companions.
fn bytes_of_copy(db: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        all.extend(std::fs::read(named_after(db, suffix)).unwrap_or_default());
    }
    all
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}
