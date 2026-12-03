use super::*;

// ------------------------------------ a project's registered working copy
//
// Where a project's checkout lives on this machine, written by the installer
// only: as the trailing `"root"`/`"root_at"` keys of the project's own record
// (`project_opened_id`, or `project_root_id` when that record was retracted
// before this build). `fence` refuses every other actor on those ids, so an
// ordinary revise or retract can never move or remove a registration, and
// `root_registrations` reads installer events only, so an event some other
// actor wrote before this build can never be mistaken for one.

/// One registration of a project's working copy, as the installer wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRegistration {
    /// The record it was written on.
    pub id: String,
    pub seq: i64,
    /// The top of the checkout, with forward slashes, exactly as registered.
    pub root: String,
    /// When, as `YYYY-MM-DDTHH:MM:SSZ`; `None` when the body carries none.
    pub at: Option<String>,
    /// The machine it was registered for (`model::machine`); `None` for an
    /// ordinary registration, which counts as the main machine's.
    pub machine: Option<String>,
}

/// Every registration of project `key`'s working copy, oldest first: every
/// event by `INSTALLER_ACTOR` whose body carries a `"root"` key, on
/// `project_opened_id(key)` - or, when that record was retracted before this
/// build, on `project_root_id(key)` instead. The last one is the current
/// registration; an earlier one is where the project lived before a move.
pub fn root_registrations(store: &EventStore, key: &str) -> Vec<RootRegistration> {
    let opened = project_opened_id(key);
    let id = if matches!(show(store, &opened), Err(ReadError::Retracted(_))) { project_root_id(key) } else { opened };
    let Ok(events) = store.get_events_by_entity(&id) else { return Vec::new() };
    let mut out: Vec<RootRegistration> = events
        .iter()
        .filter(|e| e.actor == INSTALLER_ACTOR)
        .filter_map(|e| {
            let body: serde_json::Value = serde_json::from_str(&e.body).ok()?;
            let root = body.get("root")?.as_str()?.to_string();
            let at = body.get("root_at").and_then(|v| v.as_str()).map(str::to_string);
            let machine = body.get("machine").and_then(|v| v.as_str()).map(str::to_string);
            Some(RootRegistration { id: id.clone(), seq: e.seq, root, at, machine })
        })
        .collect();
    out.sort_by_key(|r| r.seq);
    out
}

/// The working copy project `key` is registered at, and the seq of the event
/// that registered it - the newest of `root_registrations`. Raw: nothing here
/// checks that the path still exists or is still that project's checkout;
/// `serve::project::registered_checkout` does, every time it is read.
pub fn registered_root_raw(store: &EventStore, key: &str) -> Option<(PathBuf, i64)> {
    registrations_for_machine(store, key, &crate::machine::current_machine_id())
        .pop()
        .map(|r| (PathBuf::from(r.root), r.seq))
}

/// The registrations of `key` that belong to `machine`, oldest first: the ones
/// written for that machine; else the ordinary ones (no machine id - the main
/// machine's); else, when only other machines' registrations exist, all of
/// them, so a reader behaves exactly as it did before there were machines.
/// With no machine-tagged registration at all this is `root_registrations`.
pub fn registrations_for_machine(store: &EventStore, key: &str, machine: &str) -> Vec<RootRegistration> {
    let all = root_registrations(store, key);
    let own: Vec<RootRegistration> = all.iter().filter(|r| r.machine.as_deref() == Some(machine)).cloned().collect();
    if !own.is_empty() {
        return own;
    }
    let plain: Vec<RootRegistration> = all.iter().filter(|r| r.machine.is_none()).cloned().collect();
    if !plain.is_empty() {
        return plain;
    }
    all
}

/// Refused unless `id` is a project record - the only kind of item that
/// carries a working copy.
pub(super) fn refuse_unless_project_record(id: &str) -> Result<(), WriteError> {
    if reserved_id_owner(id) == Some(INSTALLER_ACTOR) {
        return Ok(());
    }
    Err(WriteError::Refused(Refusal {
        kind: Default::default(),
        problem: format!("'{id}' is not a project record, and only a project record carries a working copy"),
        fix: "register a working copy through install.exe, run from inside the checkout".to_string(),
    }))
}

/// Create a project record that carries its registered working copy from its
/// first event: everything `declare` checks, then the body with `root` and
/// `root_at` spliced on. `id` must be a project record id, and `actor` must be
/// the installer (`fence`).
pub fn declare_project_record(
    store: &mut EventStore,
    item: &Item,
    root: &str,
    at: &str,
    actor: SystemActor,
) -> Result<Event, WriteError> {
    declare_project_record_for(store, item, root, at, None, actor)
}

/// `declare_project_record` for one machine's working copy (`machine` is a
/// `model::machine` id); `None` is the ordinary registration.
pub fn declare_project_record_for(
    store: &mut EventStore,
    item: &Item,
    root: &str,
    at: &str,
    machine: Option<&str>,
    actor: SystemActor,
) -> Result<Event, WriteError> {
    fence(store, actor.into(), &item.id)?;
    refuse_unless_project_record(&item.id)?;
    declare_gated(store, "install", "install", actor.into(), item, None, None, None, Some((root, at, machine)), None, None)
}

/// Register (or move) the working copy on an existing project record: one
/// `fact_revised` event whose body is the record exactly as it stands, with
/// `root` and `root_at` spliced on. The one revise entry point that ever
/// writes a `"root"` key. Nothing about the item itself changes, so the
/// write gate has nothing new to judge; the fence decides who may write.
pub fn revise_project_root(
    store: &mut EventStore,
    id: &str,
    root: &str,
    at: &str,
    actor: SystemActor,
) -> Result<Event, WriteError> {
    revise_project_root_for(store, id, root, at, None, actor)
}

/// `revise_project_root` for one machine's working copy; `None` is the
/// ordinary registration.
pub fn revise_project_root_for(
    store: &mut EventStore,
    id: &str,
    root: &str,
    at: &str,
    machine: Option<&str>,
    actor: SystemActor,
) -> Result<Event, WriteError> {
    let name = fence(store, actor.into(), id)?;
    refuse_unless_project_record(id)?;
    let existing = show(store, id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    let body = canonical_body(&existing).map_err(WriteError::Serialize)?;
    let body = body_with_root_machine(&body, root, at, machine).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked("install", "install", name, EventKind::FactRevised, id, None, &body)
        .map_err(WriteError::Store)
}
