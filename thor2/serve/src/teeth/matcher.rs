//! The matcher revision a verdict is recorded under, the matcher-tried file, and comparing two verdicts.

use super::*;

// ------------------------------------------------------ matcher revision

/// The sources that decide whether a call is refused: how a command is read
/// (`model::shell`), which rules reach a call (`rank`), and how the guard
/// answers (`guard_verdict`). A trial verdict is only as good as the matcher
/// that made it, so the verdict records a hash of these.
const MATCHER_SOURCES: [&str; 25] = [
    include_str!("../../../model/src/shell.rs"),
    include_str!("../../../model/src/shell/anchors.rs"),
    include_str!("../../../model/src/shell/calls.rs"),
    include_str!("../../../model/src/shell/cd_effect.rs"),
    include_str!("../../../model/src/shell/collect.rs"),
    include_str!("../../../model/src/shell/entry.rs"),
    include_str!("../../../model/src/shell/env.rs"),
    include_str!("../../../model/src/shell/groups.rs"),
    include_str!("../../../model/src/shell/head.rs"),
    include_str!("../../../model/src/shell/input_fields.rs"),
    include_str!("../../../model/src/shell/literals.rs"),
    include_str!("../../../model/src/shell/scan_constructs.rs"),
    include_str!("../../../model/src/shell/scan_ends.rs"),
    include_str!("../../../model/src/shell/scan_loop.rs"),
    include_str!("../../../model/src/shell/scanner.rs"),
    include_str!("../../../model/src/shell/search_patterns.rs"),
    include_str!("../../../model/src/shell/segment.rs"),
    include_str!("../../../model/src/shell/sites.rs"),
    include_str!("../../../model/src/shell/wrapped.rs"),
    include_str!("../rank.rs"),
    include_str!("../guard_verdict.rs"),
    include_str!("../guard_verdict/entry.rs"),
    include_str!("../guard_verdict/live_pool.rs"),
    include_str!("../guard_verdict/paths.rs"),
    include_str!("../guard_verdict/projects.rs"),
];

/// `source` without its blank lines, full-line comments and the indentation
/// and line endings around the rest: a comment or a reformat is no change of
/// behaviour, and must not make every verdict look old.
fn without_comments(source: &str) -> String {
    source.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// The revision (12 hex characters) of a set of matcher sources.
pub fn matcher_rev_of(sources: &[&str]) -> String {
    let text = sources.iter().map(|s| without_comments(s)).collect::<Vec<_>>().join("\n--\n");
    thor_core::event_store::hash_event("matcher-rev", &text)[..12].to_string()
}

#[cfg(test)]
thread_local! {
    /// A test's own matcher revision, to stand in for an older build.
    pub(crate) static MATCHER_REV_OVERRIDE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The matcher revision of THIS build: what every verdict it writes records.
pub fn matcher_rev() -> String {
    #[cfg(test)]
    if let Some(rev) = MATCHER_REV_OVERRIDE.with(|r| r.borrow().clone()) {
        return rev;
    }
    static REV: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    REV.get_or_init(|| matcher_rev_of(&MATCHER_SOURCES)).clone()
}

/// The matcher revision that decided `id`'s current verdict: `Some(None)`
/// when that verdict was written by a build that recorded none, `None` when
/// the rule has no current verdict at all.
pub fn decided_by(store: &EventStore, id: &str) -> Option<Option<String>> {
    model::store::current_record(store, id).map(|r| r.fields().matcher_rev.clone())
}

/// Whether `id` holds a verdict that an older matcher decided (or one that
/// recorded no matcher at all): it is due to be tried again by this build.
pub fn decided_by_older_matcher(store: &EventStore, id: &str) -> bool {
    decided_by(store, id).is_some_and(|rev| rev.as_deref() != Some(matcher_rev().as_str()))
}

/// The state file beside the store that remembers which rules this build
/// already compared with their older verdict and found unchanged.
pub const MATCHER_TRIED_FILE: &str = "matcher-tried.json";

fn matcher_tried_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, MATCHER_TRIED_FILE)
}

/// The rules this build's matcher revision already tried again and found the
/// same class of verdict for, so no write was needed. A cache and nothing
/// more: a missing, unreadable or older-revision file reads as empty, and the
/// cost is only that those rules are tried (and written nowhere) once more.
/// The log never carries a record of it - rewriting every unchanged rule to
/// stamp the revision cost one `fact_revised` per rule after every edit to
/// the matcher sources.
pub fn read_matcher_tried(db: &Path) -> std::collections::HashSet<String> {
    let Ok(text) = std::fs::read_to_string(matcher_tried_path(db)) else { return Default::default() };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Default::default() };
    if value.get("rev").and_then(|r| r.as_str()) != Some(matcher_rev().as_str()) {
        return Default::default();
    }
    value
        .get("ids")
        .and_then(|ids| ids.as_array())
        .map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Remember `ids` as tried at this build's matcher revision (`read_matcher_tried`).
pub fn write_matcher_tried(db: &Path, ids: &std::collections::HashSet<String>) {
    let mut sorted: Vec<&String> = ids.iter().collect();
    sorted.sort();
    let body = serde_json::json!({ "rev": matcher_rev(), "ids": sorted });
    let _ = crate::store_dir::write(&matcher_tried_path(db), body.to_string());
}

/// How a rule's verdict from this build compares with the one it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The same class of verdict: a bite stays a bite, a note a note.
    Unchanged,
    /// A note that this build finds bites.
    Promote,
    /// A rule that bit and that this build would make a note.
    Demote,
    /// This build cannot decide it at all (needs the agent, or blocked).
    Unresolved,
}

/// `old` against what a retest decided now. `None` when the rule holds no
/// verdict to compare with.
pub fn change_of(old: &model::store::CurrentVerdict, now: &Maintenance) -> Option<Change> {
    use model::store::CurrentVerdict as Old;
    let bites_before = match old {
        Old::RuleProven | Old::RuleWired => true,
        Old::Note => false,
        Old::Undecided { .. } => return None,
    };
    Some(match now {
        Maintenance::Rule { .. } if bites_before => Change::Unchanged,
        Maintenance::Rule { .. } => Change::Promote,
        Maintenance::Note { .. } if bites_before => Change::Demote,
        Maintenance::Note { .. } => Change::Unchanged,
        Maintenance::Blocked(_) | Maintenance::NeedsAgent(_) => Change::Unresolved,
    })
}

/// One decided rule tried again by this build, with the verdict it holds.
#[derive(Debug, Clone)]
pub struct Comparison {
    pub retest: Retest,
    pub old: model::store::CurrentVerdict,
    /// The matcher revision that decided the old verdict, `None` for a
    /// record that carries none.
    pub old_rev: Option<String>,
    pub change: Change,
}

/// Try `id` again with this build and compare with the verdict it holds,
/// writing nothing. `Ok(None)` for a rule with no current verdict (a plain
/// retest decides those).
pub fn compare(store: &EventStore, db: Option<&Path>, id: &str, corpus: &Corpus) -> Result<Option<Comparison>, String> {
    let old = model::store::current_verdict(store, id);
    let old_rev = decided_by(store, id).flatten();
    let retest = retest(store, db, id, corpus)?;
    Ok(change_of(&old, &retest.outcome).map(|change| Comparison { retest, old, old_rev, change }))
}
