//! What the unit tests of this crate share: a project registered the way the
//! installer registers one, and a real git checkout in the git sandbox.

#![cfg(test)]

use model::item::{Item, Kind};
use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};
use thor_core::test_support::git;

pub(crate) use crate::FAR_FUTURE_EXPIRY;

/// A registration written the way the installer writes one, straight into the
/// log: THOR's own token is not for tests (see `model::store`'s
/// `system_actor_is_built_only_in_the_named_modules`). A second call for the
/// same project revises the first.
pub(crate) fn register_raw(store: &mut EventStore, key: &str, actor: &str, root: &str, at: &str) {
    let item = Item {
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
    let body = model::store::canonical_body(&item).unwrap();
    let body = format!(
        "{},\"root\":{},\"root_at\":{}}}",
        &body[..body.len() - 1],
        serde_json::to_string(root).unwrap(),
        serde_json::to_string(at).unwrap()
    );
    if store.get_events_by_entity(&item.id).unwrap().is_empty() {
        store.append_event(actor, actor, actor, EventKind::FactCreated, &item.id, None, &body).unwrap();
    } else {
        store.append_mutate_checked(actor, actor, actor, EventKind::FactRevised, &item.id, None, &body).unwrap();
    }
}

/// A git checkout of project `key` at `root`, in the git sandbox: its marker
/// names `key`, it holds `files`, and it has one commit when `commit`. The
/// folder it resolves to is returned.
pub(crate) fn committed_checkout(root: &Path, key: &str, files: &[(&str, &str)], commit: bool) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    git::init(root);
    git::isolate(root);
    std::fs::write(root.join(crate::project::MARKER_FILE_NAME), format!("{key}\n")).unwrap();
    for (name, content) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    if commit {
        git::run(root, &["add", "-A"]);
        git::run(root, &["commit", "-q", "-m", "fixture"]);
    }
    crate::project::checkout_top(root)
}
