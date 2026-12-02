use super::*;

/// Write the starting notes into a store that has just been created.
///
/// Only ever called for a store this run created. Seeding an existing memory
/// would push the whole contract into someone's real notes on an upgrade, which is
/// exactly the kind of uninvited write this whole project argues against.
///
/// Every note goes through `model::store::declare` - the same gate the agent's
/// own writes go through, refusals included. A refusal here is reported rather
/// than worked around: if the gate will not accept its own starting notes, that
/// is worth seeing, not hiding.
pub fn seed_working_contract(db: &Path) -> anyhow::Result<Vec<SeededItem>> {
    let claude_json = default_user_mcp_path();
    seed_working_contract_with(db, claude_json.as_deref())
}

/// `seed_working_contract` with Claude Code's state file named, so a test can
/// say what the first-session list shows for the plan.
pub fn seed_working_contract_with(db: &Path, claude_json: Option<&Path>) -> anyhow::Result<Vec<SeededItem>> {
    let paths = crate::questionnaire::Paths { db: Some(db.to_path_buf()), ..Default::default() };
    seed_working_contract_at(db, claude_json, &paths)
}

/// `seed_working_contract_with` and the real paths of this install (the
/// installer program, the store, Claude Code's settings file and the file of
/// the tool server), which the first-session lookup carries so an assistant
/// that never saw AGENTS.md has every path it needs.
pub fn seed_working_contract_at(
    db: &Path,
    claude_json: Option<&Path>,
    paths: &crate::questionnaire::Paths,
) -> anyhow::Result<Vec<SeededItem>> {
    seed_items(db, claude_json, paths, None)
}

/// Every starting note, in the order they are stored.
pub(crate) fn starting_notes(claude_json: Option<&Path>, paths: &crate::questionnaire::Paths) -> Vec<model::item::Item> {
    // The numbered first-session list the setup note points at: a lookup item,
    // rendered from the same catalogue as the page in AGENTS.md.
    let detected = claude_json.map(serve::plan::detect_in);
    let questions = crate::questionnaire::lookup_item_with(detected, paths);
    working_contract()
        .into_iter()
        .chain(workflow_starter_pack())
        .chain(changelog_flow_notes())
        .chain(helper_mode_notes())
        .chain(std::iter::once(order_earlier_note()))
        .chain(std::iter::once(questions))
        .collect()
}

/// The file beside the store that lists the starting notes that did not get in
/// It exists only while some are owed. It is named after the memory file
/// (`<memory file>.seed-pending.json`), like the other files that belong to one
/// memory, so that the uninstall removes it together with the memory and needs no
/// list of its own (`ops/tests/uninstall_removes_the_seeding_list.rs`).
pub(crate) const SEED_PENDING_SUFFIX: &str = ".seed-pending.json";

pub(crate) fn seed_pending_path(db: &Path) -> PathBuf {
    thor_core::sidecar::named_after(db, SEED_PENDING_SUFFIX)
}

/// The ids of the starting notes still owed to this memory: the ones an earlier
/// run could not store. Empty when nothing is owed; an `Err` when the list is
/// there but cannot be read, because then nobody knows what is owed.
pub fn seeding_owed(db: &Path) -> anyhow::Result<Vec<String>> {
    let path = seed_pending_path(db);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(anyhow::anyhow!("the list of starting notes still owed ({}) could not be read: {e}", path.display())),
    };
    serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("the list of starting notes still owed ({}) is damaged: {e}", path.display()))
}

/// Write down which starting notes are still owed, or remove the file when none is.
pub(crate) fn note_what_is_owed(db: &Path, owed: &[String]) -> anyhow::Result<()> {
    let path = seed_pending_path(db);
    if owed.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    serve::store_dir::write(&path, serde_json::to_string(owed)?)?;
    Ok(())
}

/// Store the starting notes (all of them, or only those in `only`) and remember
/// which could not be stored.
///
/// A SEEDING THAT FAILS IS NOT FINAL. The seeding runs for a store the run has just
/// created, and the next install sees a store that is already there, so whatever
/// did not get in is
/// written to `<memory file>.seed-pending.json` beside the store, and the next run
/// tries those again (`retry_owed_seeding`).
pub(crate) fn seed_items(
    db: &Path,
    claude_json: Option<&Path>,
    paths: &crate::questionnaire::Paths,
    only: Option<&[String]>,
) -> anyhow::Result<Vec<SeededItem>> {
    let notes = starting_notes(claude_json, paths);
    let wanted: Vec<model::item::Item> = notes.into_iter().filter(|item| only.is_none_or(|ids| ids.contains(&item.id))).collect();
    let mut store = match EventStore::new(db) {
        Ok(store) => store,
        Err(e) => {
            // Nothing could be stored: all of it is owed.
            let all = wanted.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
            return Err(match note_what_is_owed(db, &all) {
                Ok(()) => e.into(),
                Err(list) => anyhow::anyhow!("{e}; and the list of starting notes still owed could not be written either: {list}"),
            });
        }
    };
    let mut out = Vec::new();
    for item in wanted {
        let id = item.id.clone();
        // An id that is already live is stored: it needs nothing more.
        if only.is_some() && model::store::show(&store, &id).is_ok() {
            out.push(SeededItem { id, stored: true, refusal: None });
            continue;
        }
        match model::store::declare(&mut store, "install", "install", installer(), &item) {
            Ok(_) => out.push(SeededItem { id, stored: true, refusal: None }),
            Err(e) => out.push(SeededItem { id, stored: false, refusal: Some(e.to_string()) }),
        }
    }
    // What is still not in is what stays owed. (An id this version does not know,
    // on a list a newer one wrote, is not owed by this version and drops off.)
    let owed: Vec<String> = out.iter().filter(|s| !s.stored).map(|s| s.id.clone()).collect();
    note_what_is_owed(db, &owed)?;
    Ok(out)
}

/// Try again the starting notes an earlier run could not store (`seeding_owed`).
/// An empty answer means nothing was owed. Never seeds into a memory that was
/// complete: only the ids on record are looked at.
pub fn retry_owed_seeding(
    db: &Path,
    claude_json: Option<&Path>,
    paths: &crate::questionnaire::Paths,
) -> anyhow::Result<Vec<SeededItem>> {
    let owed = seeding_owed(db)?;
    if owed.is_empty() {
        return Ok(Vec::new());
    }
    seed_items(db, claude_json, paths, Some(&owed))
}

/// The combined outcome of `ensure_and_seed_store`: what happened to the
/// store itself, the starting notes (empty when the store already existed),
/// and the response-guard rulebook beside it.
#[derive(Debug)]
pub struct BootstrapReport {
    pub store: StoreOutcome,
    pub seeded: Vec<SeededItem>,
    pub rulebook: RulebookReport,
}

/// Bring a store from nothing to one that answers - the exact sequence
/// `install`'s own CLI runs by hand (`ensure_store`, then only on a store
/// this call created `seed_working_contract`, then `seed_response_rulebook`
/// on every call regardless) - collapsed into one call for a caller with no
/// settings.json to write into and no business going near one.
///
/// WHY THIS IS SEPARATE FROM `install`. `install`'s CLI always resolves a
/// settings.json (defaulting under HOME/USERPROFILE when none is named) and
/// refuses outright when the `serve` binary it would wire hooks to is not
/// there - both wrong for a container entry point, which ships neither
/// `serve` nor an agent's configuration to touch. This function is the store
/// half alone: no hooks, no tool-server registration, no project marker.
/// See `ops/src/bin/initstore.rs`, the binary built on exactly this.
pub fn ensure_and_seed_store(db: &Path) -> anyhow::Result<BootstrapReport> {
    let store = ensure_store(db)?;
    let seeded = match store {
        StoreOutcome::Created => seed_working_contract(db)?,
        // Only what an earlier run could not store; a complete memory is never seeded again.
        StoreOutcome::AlreadyThere => {
            let claude_json = default_user_mcp_path();
            retry_owed_seeding(db, claude_json.as_deref(), &crate::questionnaire::Paths { db: Some(db.to_path_buf()), ..Default::default() })?
        }
    };
    let rulebook = seed_response_rulebook(db)?;
    Ok(BootstrapReport { store, seeded, rulebook })
}
