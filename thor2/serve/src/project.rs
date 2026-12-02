//! "Which project is this session in", resolved from a filesystem location -
//! the ONE door the serving crates use for this resolution. Before this
//! module existed, `serve session-start` and the `hook` channel's SessionStart
//! branch both required the caller to name the project explicitly (see
//! `bin/serve.rs`'s old doc comment: "there is no cwd-to-project resolver in
//! this workspace"); CONTRACT.md's "session start hands back this project's
//! standing rules" cannot hold without one, so this closes that gap.
//!
//! Resolution order, cheapest and most explicit first:
//! 1. A marker file (see [`MARKER_FILE_NAMES`]) directly in the starting
//!    directory - its first non-blank line, trimmed, IS the project key.
//! 2. Otherwise the repository this directory belongs to, found by walking up
//!    to the nearest `.git`. A linked worktree carries a `.git` FILE pointing
//!    at its main repository, and resolution follows it: a worktree is a
//!    place you work, never a project of its own (see [`git_root`]).
//! 3. That repository's own marker file, if it has one.
//! 4. Otherwise that repository directory's basename.
//! 5. Otherwise, no project: the caller falls back to the global layer only.
//!
//! Where a command has told the module which project scopes the memory holds
//! ([`load_known_scopes`]), the name from steps 1 to 4 is spelled the way an
//! existing scope spells it when the two differ only in case, spaces and
//! hyphens, and a plain folder whose own name matches a scope belongs
//! to it - so a folder never opens a second spelling of a project.
//!
//! Steps 2 to 4 exist because both of this module's measured defects had one
//! shape: an item named a project that resolution could never produce. See
//! [`MARKER_FILE_NAMES`] and [`git_root`] for the two cases, and
//! [`orphaned_project_keys`] for the inventory that makes the next one
//! visible instead of silent.
//!
//! Every step degrades to `None` on anything unreadable (a missing directory,
//! a permission error) rather than erroring - this is a READ used by an
//! injection surface (session start), so it must never block and never speak
//! on failure (R5), exactly like `live::live_items`.
//!
//! The resolution itself, and the check of a project's registered working
//! copy, live in `model::checkout` of the two-tracks build (a
//! rule's settlement, read by the filing gate inside `model::store`, needs the
//! same judgement the retest makes) and are re-exported here unchanged, so
//! every caller keeps this path. `serve/tests/single_project_resolution.rs`
//! greps the whole workspace for a second definition and fails if one appears.

use std::path::Path;

pub use model::checkout::{
    checkout_for, checkout_top, existing_scope_for, folder_own_name, git_root, linked_worktree_root, plain_root, project_match_key, registered_checkout,
    resolve_project, same_project_name, split_scopes, use_known_scopes, validate_checkout,
    RootProblem, MARKER_FILE_NAME, MARKER_FILE_NAMES,
};

/// Tell `resolve_project` (on this thread) which project scopes the memory at
/// `db` holds, so a folder is resolved to the spelling an existing project
/// already has (case, spaces and hyphens do not make a second project). One
/// grouped read of the heads projection, read-only; a memory that cannot be
/// read tells it none, and the folder's own name stands. Called once at the
/// start of a command that resolves folders (a hook, doctor, install, the
/// tool server).
pub fn load_known_scopes(db: &Path) {
    load_known_scopes_kept(db, true);
}

/// The scopes as they were last worked out, with the state of the memory's notes they were
/// worked out from (`EventStore::projected_heads_fingerprint`).
#[derive(serde::Serialize, serde::Deserialize)]
struct KeptScopes {
    fingerprint: (i64, i64),
    scopes: Vec<(String, i64)>,
}

/// Where the scopes are kept: `<memory file>.scope-names.json`, one of the memory's own files.
fn kept_scopes_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::named_after(db, ".scope-names.json")
}

/// `load_known_scopes`, kept between calls. EVERY hook call starts here, and working the
/// scopes out reads every note of the memory, over half of the time of a hook call that has nothing to
/// judge on a large memory. The scopes change only when a note
/// is created, revised, retracted or resolved, which is exactly when the fingerprint of the
/// notes moves, so the answer is kept beside the memory under that fingerprint and worked out
/// again only when it has moved. `keep` false (a run that must leave the folder as it is)
/// still reads a kept answer, and writes none. A memory whose projection is not current, or
/// that cannot be read, is worked out from the store every time.
pub fn load_known_scopes_kept(db: &Path, keep: bool) {
    let scopes = thor_core::event_store::EventStore::open_read_only(db).map(|store| kept_scopes(&store, db, keep)).unwrap_or_default();
    use_known_scopes(scopes);
}

/// The scopes of the memory `store` reads (`model::store::resolvable_scope_counts`), from the
/// kept answer while it is still good. For a reader inside a hook call: the line about another
/// project would otherwise work the scopes out again at every typed prompt, although the
/// start of the same call has just read them.
pub fn scopes_of(store: &thor_core::event_store::EventStore) -> Vec<(String, i64)> {
    match store.path() {
        Some(db) => kept_scopes(store, &db, true),
        None => model::store::resolvable_scope_counts(store),
    }
}

fn kept_scopes(store: &thor_core::event_store::EventStore, db: &Path, keep: bool) -> Vec<(String, i64)> {
    let fingerprint = store.kept_heads_fingerprint();
    let path = kept_scopes_path(db);
    if let Some(fingerprint) = fingerprint {
        let kept: Option<KeptScopes> = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok());
        if let Some(kept) = kept.filter(|k| k.fingerprint == fingerprint) {
            return kept.scopes;
        }
    }
    let scopes = model::store::resolvable_scope_counts(store);
    if let (Some(fingerprint), true) = (fingerprint, keep) {
        if let Ok(text) = serde_json::to_string(&KeptScopes { fingerprint, scopes: scopes.clone() }) {
            let _ = crate::store_dir::write(&path, text);
        }
    }
    scopes
}

/// May an item declared under `item_project` be served to a session sitting in
/// `session_project`? The ONE place that answers this - every injection
/// surface calls it instead of writing the comparison out again.
///
/// - An item with no project of its own is global: it applies everywhere.
/// - An item that names a project applies only inside that project.
/// - A session whose project could not be resolved gets the global layer
///   only. That is deliberately the conservative direction: serving one
///   project's rules inside another is worse than serving fewer, because a
///   rule that does not apply here teaches the reader to skim past the block.
///
/// Why: measured on the live store. Session
/// start already scoped by project; the moment-of-action surface did not, so
/// every moment-bound rule in the store competed for that surface's four
/// slots in every project. The store holds 136 moment-bound rules belonging
/// to one business project against 66 for this one and 74 global, so a coding
/// session here was mostly being shown another project's rules - `deploy`
/// alone had 48 applicable and showed 4. It was caught in the act: writing a
/// Dockerfile for the NAS drew rules about a website's dev directory, an
/// admin HTTP route and a production database wipe. Every one of those rules
/// is correct. Not one of them was about this.
pub fn applies_to(item_project: Option<&str>, session_project: Option<&str>) -> bool {
    match item_project {
        None => true,
        Some(owner) => session_project == Some(owner),
    }
}


/// The project a session is working in: the project its working folder
/// resolves to, else the project this session last did work in
/// (`usefulness::last_project_of_session`). The ONE answer the Stop hook's
/// debts, the work clock and the hard guards all use.
///
/// THE DODGE THIS CLOSES (D4). The guards used the folder's own answer alone,
/// so one `cd` into a folder of no project - a scratch folder, a temp dir -
/// switched off every guard scoped to the project the session was working
/// in, while the Stop hook and the work clock already kept it. A folder that
/// resolves to a project still wins, so a session that moves into ANOTHER
/// project is judged under that project's rules.
///
/// This answer keeps the guards that read only the TEXT of a call (a
/// command, a requires trigger, an always-forbidden literal). The guards
/// anchored at a PATH are kept by the other half, `guard_root`: after a drift
/// they resolve against the project's registered checkout, not the folder.
///
/// The fallback reads a sidecar beside the store, which any local process can
/// write (N3): forging it can drop the fallback or name another project, but
/// never overrides a folder that resolves to one. Serving (what a session is
/// shown) keeps the folder's own answer and does not use this.
pub fn session_project(db: &Path, session_id: &str, cwd: Option<&Path>) -> Option<String> {
    cwd.and_then(resolve_project).or_else(|| crate::usefulness::last_project_of_session(db, session_id))
}

/// The folder every hard guard resolves a check path against: the top of the
/// checkout the session works in.
///
/// - The working folder resolves to a project (`folder_project` is
///   `Some`): the top of the checkout it sits in (`checkout_top`), a linked
///   worktree's own root included.
/// - It resolves to none, but the session kept a project (the answer of
///   `session_project()` came from its fallback): that project's registered
///   checkout (`registered_checkout`), when it is registered and still valid.
/// - Anything else: `checkout_top(cwd)`, which for a folder of no project is
///   the folder itself - exactly as before.
///
/// THE HALF OF D4 THIS CLOSES. The path-anchored guards (contains, absent,
/// absent_all, location) take no project filter: their anchors are resolved
/// against this root. With the folder as the root, a session that worked in
/// a checkout and then stood in a scratch folder could Edit or `rm` that
/// checkout's own files by their absolute path with every one of those
/// guards off - the fallback project kept only the text guards. With the
/// registered checkout as the root, the project's real files keep their
/// guards from anywhere, and a scratch COPY of one of them is no longer
/// judged as if it were the project's file.
///
/// Only the registration is trusted for this (`registered_checkout`, the
/// installer's own events, validated on every read), never the sidecar that
/// supplied the fallback project: that sidecar is writable by any local
/// process (N3), so a root read from it could be pointed at a copy. A project
/// with no valid registration keeps the folder as its root, and so keeps only
/// its text guards after a drift until its checkout is registered
/// (`install.exe --register-root --db "<store>"`, run from the checkout).
pub fn guard_root(
    store: &thor_core::event_store::EventStore,
    cwd: Option<&Path>,
    folder_project: Option<&str>,
    session_project: Option<&str>,
) -> Option<std::path::PathBuf> {
    if folder_project.is_none() {
        if let Ok(registered) = registered_checkout(store, session_project) {
            return Some(registered);
        }
    }
    cwd.map(checkout_top)
}


/// How many days after a working copy was registered or moved the session
/// start still names it.
pub const REGISTRATION_NOTICE_DAYS: i64 = 7;

/// The one line a session start in `project` shows for
/// `REGISTRATION_NOTICE_DAYS` after its working copy was registered or moved
/// (N11: the first registration is first-come, so whoever registered it is
/// named where the owner looks). `None` outside that window, for a project
/// with no registration, or one whose time cannot be read.
pub fn registration_notice(
    store: &thor_core::event_store::EventStore,
    project: Option<&str>,
    now_unix: i64,
) -> Option<String> {
    let project = project?;
    let regs = model::store::registrations_for_machine(store, project, &model::machine::current_machine_id());
    let last = regs.last()?;
    let at_text = last.at.as_deref()?;
    let at = crate::time::unix_from_iso8601(at_text)?;
    if now_unix - at > REGISTRATION_NOTICE_DAYS * 86_400 {
        return None;
    }
    let date: String = at_text.chars().take(10).collect();
    let moved_from = regs.iter().rev().nth(1).map(|r| r.root.as_str()).filter(|old| *old != last.root);
    Some(match moved_from {
        Some(old) => format!(
            "[THOR] the working copy of {project} is registered at {} since {date} (moved from {old}, which no longer exists)",
            last.root
        ),
        None => format!("[THOR] the working copy of {project} is registered at {} since {date}", last.root),
    })
}

/// Every project key held by a live item that NO reachable checkout resolves
/// to. The inventory `doctor` needs, because the two defects this module has
/// now had are both of one shape - an item names a project nothing answers to
/// - and neither was visible from any surface. A rule scoped out is
///   indistinguishable from a rule that simply never matched.
///
/// `resolvable` is what the caller found by resolving every checkout it knows
/// about; anything an item claims that is not in there is orphaned.
pub fn orphaned_project_keys<'a>(
    item_projects: impl IntoIterator<Item = &'a str>,
    resolvable: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeMap<String, usize> {
    let mut out: std::collections::BTreeMap<String, usize> = Default::default();
    for key in item_projects {
        if !resolvable.contains(key) {
            *out.entry(key.to_string()).or_default() += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests;
