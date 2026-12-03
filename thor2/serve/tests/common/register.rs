//! A project's working copy registered the way the installer writes it, as a
//! raw event: THOR's own token is not for tests. Every test program that declares
//! this file uses one of its two functions.
#![allow(dead_code)]

use model::item::{Item, Kind};
use std::path::Path;
use thor_core::event_store::{EventKind, EventStore};

/// The moment `register_project` records.
const REGISTERED_AT: &str = "2026-09-29T00:00:00Z";

/// Register `root` as the working copy of `key`.
pub fn register_project(store: &mut EventStore, key: &str, root: &Path) {
    register_project_at(store, key, &root.to_string_lossy(), REGISTERED_AT);
}

/// Register `root`, spelled exactly as given, as the working copy of `key` as of `at`
/// (an ISO 8601 moment). A second registration of the same project revises the first.
pub fn register_project_at(store: &mut EventStore, key: &str, root: &str, at: &str) {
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
        "{},\"root\":{},\"root_at\":{}}}",
        &body[..body.len() - 1],
        serde_json::to_string(root).unwrap(),
        serde_json::to_string(at).unwrap()
    );
    let installer = model::store::INSTALLER_ACTOR;
    if store.get_events_by_entity(&record.id).unwrap().is_empty() {
        store.append_event("install", "install", installer, EventKind::FactCreated, &record.id, None, &body).unwrap();
    } else {
        store.append_mutate_checked("install", "install", installer, EventKind::FactRevised, &record.id, None, &body).unwrap();
    }
}
