use super::*;

/// What happened to the store itself on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreOutcome {
    Created,
    AlreadyThere,
}

/// Make sure a store exists at `db`, creating an empty one if it does not.
///
/// WHY THE INSTALLER HAS TO DO THIS. `EventStore::open_existing` refuses a
/// missing file on purpose, and `doctor` uses it - so on a brand new machine
/// the documented "check it works before you install anything" step failed
/// with "no THOR store at...", which reads like a broken program rather than
/// like a first run. Everything that WRITES creates the store as a side
/// effect, so the store would appear halfway through the first session,
/// after the health check had already said no. Creating it here puts the
/// steps back in an order a person can follow.
///
/// An existing store is opened by nobody and touched by nothing: this returns
/// early, so a re-run can never disturb a real memory.
pub fn ensure_store(db: &Path) -> anyhow::Result<StoreOutcome> {
    if db.exists() {
        return Ok(StoreOutcome::AlreadyThere);
    }
    if let Some(parent) = db.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    // `new` is the constructor that creates the file and lays down the
    // schema; `open_existing` is the one that never creates. See both doc
    // comments in `core::event_store`.
    EventStore::new(db)?;
    Ok(StoreOutcome::Created)
}

/// What happened to the response-guard rulebook on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulebookOutcome {
    Written,
    AlreadyThere,
}

#[derive(Debug, Clone)]
pub struct RulebookReport {
    pub outcome: RulebookOutcome,
    /// Resolved once here, via `serve::respond::default_rulebook_path`, so a
    /// caller never has to know that function exists just to print where the
    /// file went.
    pub path: PathBuf,
}

/// The rulebook this installer seeds when none exists yet: byte-identical to
/// the rules shipped at the repository root as
/// `guard-response-rulebook.example.json` (a plain-language TLDR rule, a
/// no-disclaimers rule, an ask-before-checking rule, a length rule, an
/// evidence rule, and an absolute-verification-claim rule) - baked in at compile time so a copied-out binary carries
/// it too, with no example file it has to find sitting next to it.
pub(crate) const RESPONSE_RULEBOOK_TEMPLATE: &str = include_str!("../../../guard-response-rulebook.example.json");

/// How many reply rules the seeded rulebook carries, read from the file
/// itself so no text has to repeat the number.
pub fn response_rulebook_rule_count() -> usize {
    serde_json::from_str::<Value>(RESPONSE_RULEBOOK_TEMPLATE).ok().and_then(|v| v.as_array().map(Vec::len)).unwrap_or(0)
}

/// Give a store a working Response Guard from its first session, without
/// ever touching a rulebook that is already there.
///
/// Why: `respond::default_rulebook_path` always resolves to
/// one fixed place beside the store, and `install` is the one place that
/// already knows `db` before anything else runs - so where to put this is
/// never in question here. Without this function, the `Stop` hook
/// `standard_hooks` wires in is live from the very first run, but reads a
/// file that is not there: `respond::block_reason` and `respond::guard_verdict`
/// both fail open on a missing rulebook BY DESIGN (a guard that watches
/// replies must never itself become the reason a reply cannot be given - see
/// respond.rs's own doc comment), so it runs on every reply and blocks
/// nothing, silently, until someone finds the example file in the
/// repository and copies it over by hand. Measured gap: that is exactly what
/// a new install did, with nothing anywhere saying so.
///
/// Checked on EVERY run, the same as `ensure_store` - never only on a store
/// this run just created. A store from before this function existed has
/// exactly the same missing file and deserves the same fix the next time
/// `install` runs against it, not only on a brand new one.
///
/// An existing file - the owner's own tuned rulebook, or one an earlier
/// install already seeded - is never opened, merged or backed up: there is
/// nothing to back up FROM when nothing is being overwritten. Same stance as
/// `ensure_store` toward an existing store: only ever write into an absence.
/// This is also deliberately a NEUTRAL default, not the owner's own live
/// rulebook: a new user is meant to end up with working rules, never with
/// somebody else's wording imposed without being asked - see the seeded note
/// `walk-through-the-answer-guard-once` in `working_contract` for the other
/// half of that.
pub fn seed_response_rulebook(db: &Path) -> anyhow::Result<RulebookReport> {
    let path = respond::default_rulebook_path(db);
    if path.exists() {
        return Ok(RulebookReport { outcome: RulebookOutcome::AlreadyThere, path });
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    serve::store_dir::write_always(&path, RESPONSE_RULEBOOK_TEMPLATE)?;
    Ok(RulebookReport { outcome: RulebookOutcome::Written, path })
}
