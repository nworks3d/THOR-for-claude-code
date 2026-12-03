//! The THOR changes the evaluations of every project ask for, gathered in one list.
//!
//! Why: an evaluation report holds, in its agent part, `THOR-CHANGE: <change> |
//! <what happened, with evidence> | <what it fixes>` lines (or `THOR-CHANGE:
//! none`). The people who maintain THOR read those lines across all projects, so
//! the same wish written by three projects is ONE point with a count, and a point
//! that was already acted on stays out of the way.
//!
//! WHAT A POINT IS. The live evaluation reports of every project, only the part
//! the evaluating session wrote (never the machine section), are read; each
//! well-formed line is an entry. Entries whose `change` fields share at least
//! `SAME_POINT_AT` of their words (`model::store::jaccard_similarity`) are one
//! point. A point's id is `tc-` and a hash of its earliest entry's normalised
//! change, so it stays the same while more entries join it.
//!
//! DONE. `thor-change-done.json` beside the store maps a point id to when it was
//! acted on, the note saying what was done and the change text. A line that
//! matches a done point is hidden; one written on a later day than the done mark
//! is counted in the footer, so a point that comes back is noticed.
//!
//! WHO SEES IT. Only a maintainer project (`is_maintainer`): one whose registered
//! working copy holds THOR's own workspace, or one named by `install
//! --set-maintainer-project`. The surfaces inform and never hold a turn.
//!
//! Best effort like every sidecar here: a file that cannot be read is empty, a
//! write that fails loses a mark, never a turn.

use model::gate;
use model::store::{jaccard_similarity, normalize_for_comparison, word_set, ThorChangeLine};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use thor_core::event_store::EventStore;

/// The done book beside the store.
pub const DONE_FILE: &str = "thor-change-done.json";
/// The points the last listing showed, so a count can say what is new.
pub const LISTED_FILE: &str = "thor-change-listed.json";
/// The maintainer override beside the store: `{"project": "<name>"}`.
pub const MAINTAINER_FILE: &str = "thor-maintainer-project.json";
/// Two changes with at least this share of their words are one point.
pub const SAME_POINT_AT: f64 = 0.6;
/// The longest a listing is, in characters.
pub const LISTING_CAP: usize = 20_000;
/// How many entries of a point a listing quotes in full.
const ENTRIES_SHOWN: usize = 3;
/// The file whose package name marks THOR's own workspace.
const MARKER_FILE: &str = "thor2/core/Cargo.toml";
const MARKER_PACKAGE: &str = "name = \"thor-core\"";

/// One `THOR-CHANGE:` line of one report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub project: String,
    pub report: String,
    /// `YYYY-MM-DD`, from the report id; empty when the id holds none.
    pub date: String,
    pub change: String,
    pub happened: String,
    pub fixes: String,
}

/// One point: the entries that ask for the same change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    pub id: String,
    pub change: String,
    pub entries: Vec<Entry>,
}

impl Point {
    pub fn projects(&self) -> BTreeSet<&str> {
        self.entries.iter().map(|e| e.project.as_str()).collect()
    }

    pub fn reports(&self) -> BTreeSet<&str> {
        self.entries.iter().map(|e| e.report.as_str()).collect()
    }

    fn first_date(&self) -> &str {
        self.entries.iter().map(|e| e.date.as_str()).min().unwrap_or_default()
    }

    fn last_date(&self) -> &str {
        self.entries.iter().map(|e| e.date.as_str()).max().unwrap_or_default()
    }
}

/// What is recorded about a point that was acted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub done_at: String,
    pub note: String,
    pub change: String,
}

/// The done book: point id to what was done.
pub type DoneBook = BTreeMap<String, Done>;

/// Every point of the store, most reports first, and how many later lines
/// matched a done point.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gathered {
    pub open: Vec<Point>,
    /// Points that were marked done (their lines before and on the done day).
    pub done: Vec<(Point, Done)>,
    pub returned: usize,
}

/// The date a report id names: the first `YYYY-MM-DD` in it.
fn date_of(id: &str) -> String {
    (0..id.len().saturating_sub(9))
        .filter(|at| id.is_char_boundary(*at) && id.is_char_boundary(*at + 10))
        .map(|at| &id[at..at + 10])
        .find(|w| {
            w.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
        })
        .unwrap_or_default()
        .to_string()
}

/// The well-formed THOR-CHANGE lines of every live evaluation report.
pub fn entries(store: &EventStore) -> anyhow::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for live in crate::live::live_items(store)? {
        let item = &live.item;
        let Some(project) = item.project.as_deref().filter(|_| gate::is_evaluation_report(item)) else { continue };
        for line in model::store::thor_change_lines(gate::agent_section(&item.text)) {
            if let ThorChangeLine::Ok { change, happened, fixes } = line {
                out.push(Entry { project: project.to_string(), report: live.id.clone(), date: date_of(&live.id), change, happened, fixes });
            }
        }
    }
    out.sort_by(|a, b| (&a.date, &a.report, &a.change).cmp(&(&b.date, &b.report, &b.change)));
    Ok(out)
}

fn matches(a: &str, b: &str) -> bool {
    let (a, b) = (normalize_for_comparison(a), normalize_for_comparison(b));
    jaccard_similarity(&word_set(&a), &word_set(&b)) >= SAME_POINT_AT
}

/// The id of a point whose earliest entry says `change`.
fn point_id(change: &str) -> String {
    let hash = thor_core::event_store::hash_event("thor-change-v1", &normalize_for_comparison(change));
    format!("tc-{}", &hash[..8])
}

/// Group `entries` (oldest first) into points: an entry joins the first point
/// whose earliest entry it matches, or opens a new one.
pub fn cluster(entries: Vec<Entry>) -> Vec<Point> {
    let mut points: Vec<Point> = Vec::new();
    for entry in entries {
        match points.iter_mut().find(|p| matches(&p.change, &entry.change)) {
            Some(point) => point.entries.push(entry),
            None => points.push(Point { id: point_id(&entry.change), change: entry.change.clone(), entries: vec![entry] }),
        }
    }
    points
}

/// The done book, read; a file that is missing or damaged is an empty book.
pub fn load_done(db: &Path) -> DoneBook {
    std::fs::read_to_string(thor_core::sidecar::beside(db, DONE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

/// Read, change and write the done book under its lock. `Err` names why
/// nothing was changed.
fn update_done(db: &Path, change: impl FnOnce(&mut DoneBook) -> Result<(), String>) -> Result<(), String> {
    let file = thor_core::sidecar::beside(db, DONE_FILE);
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&file));
    let Some(existing) = crate::store_dir::read_json_for_update::<DoneBook>(&file) else {
        return Err(format!("{} could not be read, so nothing was changed", file.display()));
    };
    let mut book = existing.unwrap_or_default();
    change(&mut book)?;
    let text = serde_json::to_string_pretty(&book).map_err(|e| e.to_string())?;
    crate::store_dir::write_durable(&file, text).map_err(|e| format!("could not write {}: {e}", file.display()))
}

/// Mark the point `id` done, with what was done. The change text is taken from
/// the point as it stands now, so a later line that matches it is recognised.
pub fn mark_done(store: &EventStore, db: &Path, id: &str, note: &str, now: i64) -> Result<(), String> {
    let all = gather_with(store, &DoneBook::new()).map_err(|e| format!("the memory could not be read ({e:#}), so nothing was changed"))?;
    let Some(point) = all.open.iter().find(|p| p.id == id) else {
        return Err(format!("no open point '{id}': list the points with the thor-changes command"));
    };
    let done = Done { done_at: crate::time::iso8601_from_unix(now), note: note.trim().to_string(), change: point.change.clone() };
    update_done(db, |book| {
        book.insert(id.to_string(), done);
        Ok(())
    })
}

/// Take the done mark off the point `id`.
pub fn undo_done(db: &Path, id: &str) -> Result<(), String> {
    update_done(db, |book| book.remove(id).map(|_| ()).ok_or_else(|| format!("'{id}' is not marked done")))
}

/// The points of the store with `book` applied.
pub fn gather_with(store: &EventStore, book: &DoneBook) -> anyhow::Result<Gathered> {
    let mut open_entries = Vec::new();
    let mut done_entries: BTreeMap<&str, Vec<Entry>> = BTreeMap::new();
    let mut returned = 0;
    for entry in entries(store)? {
        match book.iter().find(|(_, d)| matches(&d.change, &entry.change)) {
            Some((id, done)) => {
                if entry.date.as_str() > done.done_at.get(..10).unwrap_or_default() {
                    returned += 1;
                }
                done_entries.entry(id.as_str()).or_default().push(entry);
            }
            None => open_entries.push(entry),
        }
    }
    let mut open = cluster(open_entries);
    open.sort_by(|a, b| b.reports().len().cmp(&a.reports().len()).then_with(|| a.id.cmp(&b.id)));
    let done = book
        .iter()
        .map(|(id, d)| (Point { id: id.clone(), change: d.change.clone(), entries: done_entries.remove(id.as_str()).unwrap_or_default() }, d.clone()))
        .collect();
    Ok(Gathered { open, done, returned })
}

/// The points of the store with the done book beside it applied.
pub fn gather(store: &EventStore, db: &Path) -> anyhow::Result<Gathered> {
    gather_with(store, &load_done(db))
}

// ------------------------------------------------------------ maintainers

/// The project named by `install --set-maintainer-project`, if any.
pub fn maintainer_override(db: &Path) -> Option<String> {
    let text = std::fs::read_to_string(thor_core::sidecar::beside(db, MAINTAINER_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    value.get("project")?.as_str().map(str::to_string)
}

/// Name `project` as a maintainer project, or `None` to remove the override.
pub fn set_maintainer_override(db: &Path, project: Option<&str>) -> std::io::Result<()> {
    let file = thor_core::sidecar::beside(db, MAINTAINER_FILE);
    match project {
        Some(name) => crate::store_dir::write_durable(&file, serde_json::json!({ "project": name }).to_string()),
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Whether `project` maintains THOR: its registered working copy holds THOR's
/// own workspace (so any clone or fork qualifies with no setup), or the owner
/// named it.
pub fn is_maintainer(store: &EventStore, db: &Path, project: &str) -> bool {
    if maintainer_override(db).is_some_and(|name| model::checkout::same_project_name(&name, project)) {
        return true;
    }
    let Some(root) = model::store::project_root_for(store, Some(project)) else { return false };
    std::fs::read_to_string(root.join(MARKER_FILE)).is_ok_and(|text| text.contains(MARKER_PACKAGE))
}

// --------------------------------------------------------------- surfaces

fn listed_ids(db: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(thor_core::sidecar::beside(db, LISTED_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

fn remember_listed(db: &Path, ids: &BTreeSet<String>) {
    if let Ok(text) = serde_json::to_string(ids) {
        let _ = crate::store_dir::write(&thor_core::sidecar::beside(db, LISTED_FILE), text);
    }
}

/// The open points that came from a project other than `project`.
fn from_other_projects<'a>(gathered: &'a Gathered, project: &str) -> Vec<&'a Point> {
    gathered.open.iter().filter(|p| p.entries.iter().any(|e| !model::checkout::same_project_name(&e.project, project))).collect()
}

/// The command that lists the points.
pub fn list_command(db: &Path) -> String {
    model::store::serve_command_for(Some(db), "thor-changes")
}

/// "N open (M new since last listed)" for a maintainer project, or `None` when
/// the project is not one or nothing is open.
fn counts(store: &EventStore, db: &Path, project: &str) -> Option<(usize, usize)> {
    if !is_maintainer(store, db, project) {
        return None;
    }
    // A memory that cannot be read lists no point; the session start says so on its own.
    let gathered = gather(store, db).ok()?;
    let open = from_other_projects(&gathered, project);
    if open.is_empty() {
        return None;
    }
    let listed = listed_ids(db);
    Some((open.len(), open.iter().filter(|p| !listed.contains(&p.id)).count()))
}

/// The one line a session start of a maintainer project carries.
pub fn session_line(store: &EventStore, db: &Path, project: &str) -> Option<String> {
    let (open, new) = counts(store, db, project)?;
    Some(format!(
        "THOR-CHANGE points from other projects: {open} open ({new} new since last listed). List: {}",
        list_command(db)
    ))
}

/// The informational part of an evaluation's start note for a maintainer
/// project; it holds nothing and is not frozen.
pub fn start_note_part(store: &EventStore, db: &Path, project: &str) -> Option<String> {
    let (open, new) = counts(store, db, project)?;
    Some(format!(
        "THOR-CHANGE points from other projects: {open} open ({new} new since last listed). They are for the people who \
         maintain THOR and settle nothing in this evaluation. List them with `{}`.",
        list_command(db)
    ))
}

/// `note` (a start note, or an ask that carries one) with the THOR-CHANGE part
/// below it when `project` maintains THOR and points are open.
pub fn with_start_note_part(note: String, store: &EventStore, db: &Path, project: &str) -> String {
    match start_note_part(store, db, project) {
        Some(part) => format!("{note}\n\n{part}"),
        None => note,
    }
}

/// The line `doctor --eval` prints for a maintainer project. The evaluation
/// routine names its label.
pub const DOCTOR_LABEL: &str = "THOR changes open:";

pub fn doctor_line(store: &EventStore, db: &Path, project: &str) -> Option<String> {
    let (open, new) = counts(store, db, project)?;
    Some(format!("{DOCTOR_LABEL} {open} point(s) from other projects, {new} new since last listed; list them with `{}`", list_command(db)))
}

// ---------------------------------------------------------------- listing

fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_point(point: &Point, done: Option<&Done>, db: &Path) -> String {
    let projects: Vec<&str> = point.projects().into_iter().collect();
    let mut out = format!(
        "{}  {} report(s) in {} project(s): {}; {} to {}\n  change: {}\n",
        point.id,
        point.reports().len(),
        projects.len(),
        projects.join(", "),
        point.first_date(),
        point.last_date(),
        plain(&point.change)
    );
    for entry in point.entries.iter().take(ENTRIES_SHOWN) {
        out.push_str(&format!(
            "  happened ({}, {}): {}\n  fixes: {}\n",
            entry.project,
            entry.report,
            plain(&entry.happened),
            plain(&entry.fixes)
        ));
    }
    if point.entries.len() > ENTRIES_SHOWN {
        out.push_str(&format!("  ... and {} more line(s)\n", point.entries.len() - ENTRIES_SHOWN));
    }
    let reports: Vec<&str> = point.reports().into_iter().collect();
    out.push_str(&format!("  reports: {}\n", reports.join(", ")));
    match done {
        Some(d) => out.push_str(&format!("  DONE {}: {}\n", d.done_at, plain(&d.note))),
        None => out.push_str(&format!(
            "  when done: {}\n",
            model::store::serve_command_for(Some(db), &format!("thor-changes --done {} --note \"<what was done>\"", point.id))
        )),
    }
    out
}

/// What `serve thor-changes` prints: one block per point, most reports first.
/// `project` keeps only points that project wrote; `all` adds the done ones.
/// Records which points were listed.
pub fn listing(store: &EventStore, db: &Path, project: Option<&str>, all: bool) -> String {
    let gathered = match gather(store, db) {
        Ok(gathered) => gathered,
        Err(error) => return format!("The points could not be listed: the memory could not be read ({error:#}).
"),
    };
    let wanted = |p: &Point| project.is_none_or(|name| p.entries.iter().any(|e| model::checkout::same_project_name(&e.project, name)));
    let mut out = String::new();
    let mut shown = BTreeSet::new();
    let mut cut = 0;
    let blocks = gathered
        .open
        .iter()
        .filter(|p| wanted(p))
        .map(|p| (p, None))
        .chain(gathered.done.iter().filter(|(p, _)| all && wanted(p) && !p.entries.is_empty()).map(|(p, d)| (p, Some(d))));
    for (point, done) in blocks {
        let block = render_point(point, done, db);
        if out.len() + block.len() > LISTING_CAP {
            cut += 1;
            continue;
        }
        shown.insert(point.id.clone());
        out.push_str(&block);
        out.push('\n');
    }
    if out.is_empty() {
        out.push_str("No THOR-CHANGE points are open.\n");
    }
    if cut > 0 {
        out.push_str(&format!("{cut} more point(s) do not fit in this listing; narrow it with --project.\n"));
    }
    if gathered.returned > 0 {
        out.push_str(&format!("{} later line(s) matched done points.\n", gathered.returned));
    }
    if project.is_none() {
        let mut listed = listed_ids(db);
        listed.extend(shown);
        remember_listed(db, &listed);
    }
    out
}

#[cfg(test)]
mod tests;
