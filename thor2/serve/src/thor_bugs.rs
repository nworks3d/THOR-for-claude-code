//! THOR finds THOR's own bugs from its own signals, and hands them upstream.
//!
//! Why: Everything below must not depend on a person reading
//! evaluation reports and noticing a defect: a report that was refused as
//! version skew, a hook that never started, a start note that had to leave
//! an item out. THOR already records each of those. This module turns the ones
//! that point at THOR (and not at a user's rule or work) into CANDIDATES with a
//! stable fingerprint, keeps them in a sidecar beside the store, and once per
//! session offers ONE to the agent as a soft nudge (`bug_report::nudge`): draft
//! an issue for the public THOR repository from THOR's evidence, and publish
//! it only with the user's own go.
//!
//! WHICH SIGNALS COUNT. Only ones a user cannot cause by writing rules:
//! - a report refused as version skew, as a machine-section mismatch with the
//!   same format on both sides, or by the filing gate re-run at the Stop;
//! - a hook launch failure that is not host-wide (the machine going to sleep);
//! - several unrelated rules loosened after refusing the same kind of call (a
//!   pattern of false blocks, not one rule's wording) - and a sweep hit, for
//!   the sweep that replays real calls (`sweep_finding`, called by its owner);
//! - a panic inside a hook (`record_panic`);
//! - the write gate refusing one of THOR's own starting notes (`add`, called by
//!   the installer);
//! - a start note that had to cut an item that needs action;
//! - a doctor line the installed evaluation routine never mentions (`routine_gaps`,
//!   called by doctor).
//!
//! WHAT A CANDIDATE IS NOT. It carries no rule id, no project name, no path:
//! the evidence is built from counts, formats, exit codes and THOR's own
//! source locations. `bug_report::scrub` still runs over the whole write-up,
//! as a second line.
//!
//! STATUS. `new` (found), `presented` (offered to an agent), `reported` (a live
//! Report tagged `thor-bug:<fingerprint>` records the outcome - the agent's
//! `remember` call is the only way to say so, no new tool), `resolved` (that
//! report, or any note, is also tagged `thor-bug-resolved:<fingerprint>`, or the
//! signal stopped after an upgrade). A presented candidate nobody reported is
//! offered once more after a day, then left alone.
//!
//! MODE. `thor-mode.json` beside the store says `release` or `test`
//! (`install --set-mode`; a plain install writes `release`). With no file, nothing is offered at all: THOR never
//! guesses that it may talk about publishing.
//!
//! Best effort like every sidecar here: a file that cannot be read or written
//! loses a nudge, never a turn.

use crate::bug_report::{self, Known, Mode, WriteUp};
use model::store::{EvaluationStart, ATTESTER_ACTOR, SKEW_WHY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thor_core::event_store::{EventKind, EventStore};

mod findings;
mod book;
pub use findings::*;
pub use book::*;

/// The candidates sidecar beside the store.
pub const FILE: &str = "thor-bug-candidates.json";
/// The mode sidecar beside the store: `{"mode": "release" | "test"}`.
pub const MODE_FILE: &str = "thor-mode.json";
/// Hook panics, newest last.
pub const PANIC_FILE: &str = "hook-panics.json";
/// The tag of the outcome Report: `thor-bug:<fingerprint>`.
pub const REPORT_TAG_PREFIX: &str = model::store::THOR_BUG_TAG_PREFIX;
/// The tag that closes a candidate: `thor-bug-resolved:<fingerprint>`.
pub const RESOLVED_TAG_PREFIX: &str = "thor-bug-resolved:";
/// A presented candidate nobody reported is offered again after this long.
pub const RENUDGE_AFTER_SECONDS: i64 = 24 * 3600;
/// ... and never more often than this in all.
pub const MAX_PRESENTATIONS: u32 = 2;
/// How many sessions the sidecar remembers having nudged.
const SESSIONS_KEPT: usize = 50;
/// How many panics the panic file keeps.
const PANICS_KEPT: usize = 20;
/// The most evidence lines a candidate keeps, and the longest one.
const EVIDENCE_LINES: usize = 5;
const EVIDENCE_LINE_CHARS: usize = 300;
/// A scan is not repeated within this many seconds.
pub const SCAN_EVERY_SECONDS: i64 = 300;
/// How far before the watermark a scan looks again for evaluation starts.
const START_OVERLAP_EVENTS: i64 = 200;
/// The first scan of a store with no watermark reads the log from this far
/// back (events), not from its beginning.
pub const FIRST_SCAN_EVENTS: i64 = 100_000;

// ------------------------------------------------------------------ signals

/// Every finding in the log after `since`, without touching any sidecar.
pub fn detect(store: &EventStore, since: i64) -> Vec<Finding> {
    let mut found = Vec::new();
    for (seq, v) in model::store::evaluation_validations(store) {
        if seq > since && !v.valid && !v.drift {
            found.extend(filing_finding(&v.why));
        }
    }
    if let Ok(events) = store.events_of_kinds(&[EventKind::GateStoodAside], since) {
        for event in events.iter().filter(|e| e.actor == ATTESTER_ACTOR) {
            let Some(body) = serde_json::from_str::<serde_json::Value>(&event.body).ok() else { continue };
            let Some(fault) = body.get("hook_fault").and_then(|f| serde_json::from_value::<model::store::HookFault>(f.clone()).ok())
            else {
                continue;
            };
            if fault.host_wide || (fault.quick_silent && !quick_silent_repeated(store, &fault)) {
                continue;
            }
            found.push(hook_launch_finding(&fault.hook_event, fault.exit_code));
        }
    }
    // A start is judged once its batch record is written, a few events after
    // it: the overlap lets a scan that ran in between look again.
    for start in model::store::evaluation_starts_after(store, since.saturating_sub(START_OVERLAP_EVENTS)) {
        found.extend(start_findings(&start));
    }
    found
}

/// Whether a quick, silent, non-host-wide failure (see
/// `HookFault::quick_silent`) was recorded at least twice in the whole log, as
/// two different tool calls. One alone is most likely the machine stopping.
fn quick_silent_repeated(store: &EventStore, fault: &model::store::HookFault) -> bool {
    let Ok(events) = store.events_of_kinds(&[EventKind::GateStoodAside], 0) else { return true };
    let mut ids: Vec<String> = events
        .iter()
        .filter(|e| e.actor == ATTESTER_ACTOR)
        .filter_map(|e| serde_json::from_str::<serde_json::Value>(&e.body).ok())
        .filter_map(|body| body.get("hook_fault").and_then(|f| serde_json::from_value::<model::store::HookFault>(f.clone()).ok()))
        .filter(|f| f.quick_silent && !f.host_wide && f.hook_event == fault.hook_event && f.exit_code == fault.exit_code)
        .map(|f| f.tool_use_id)
        .collect();
    ids.sort();
    ids.dedup();
    ids.len() >= 2
}

/// What one evaluation start record says about THOR.
pub(crate) fn start_findings(start: &EvaluationStart) -> Vec<Finding> {
    let mut found = Vec::new();
    if start.frozen.decided() {
        // A deliberate cut with the whole note on the record and a pointer to it is not a bug.
        let cut = crate::eval_session::lists_cut_without_a_way_to_the_rest(&start.id, &start.frozen, crate::eval_session::START_NOTE_BUDGET);
        if !cut.is_empty() {
            found.push(start_note_cut_finding(&cut));
        }
    }
    if let Some(signals) = start.frozen.machine.as_ref().and_then(|m| m.signals.as_ref()) {
        found.extend(false_block_patterns(&signals.false_blocks));
    }
    found
}

/// A refused call that is a file path, not a shell command: the target of an
/// Edit or Write refusal is the file. The log keeps no tool name, so the shape
/// decides: one token (no whitespace) holding a path separator, or a bare file
/// name whose extension is a file extension (`DEV-LOOP.md`), unless it is an
/// executable one (`run.cmd` is a program). A command has at least a word and
/// usually arguments, and is never grouped from a path.
fn is_file_path_target(call: &str) -> bool {
    let call = call.trim();
    if call.is_empty() || call.contains(char::is_whitespace) {
        return false;
    }
    if call.contains(['/', '\\']) {
        return true;
    }
    model::normalize::extension_of(call).is_some_and(|ext| !["exe", "cmd", "bat", "ps1", "sh"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// The command word of the call a false-block line says was refused:
/// `'rule': refused 'git push --force' at log seq 12, then weakened ...`.
fn refused_command_word(line: &str) -> Option<String> {
    let call = between(line, ": refused '", "' at log seq")?;
    if is_file_path_target(call) {
        return None;
    }
    let first = call.split_whitespace().next()?;
    let word = first.rsplit(['/', '\\']).next().unwrap_or(first);
    let word: String = word.chars().take(40).collect();
    (!word.is_empty()).then_some(word)
}

/// A pattern: two or more different rules loosened after refusing calls that
/// start with the same word.
pub fn false_block_patterns(blocks: &[model::store::FalseBlock]) -> Vec<Finding> {
    let mut by_word: BTreeMap<String, (std::collections::BTreeSet<&str>, usize)> = BTreeMap::new();
    for block in blocks {
        let Some(word) = refused_command_word(&block.line) else { continue };
        let entry = by_word.entry(word).or_default();
        entry.0.insert(block.rule.as_str());
        entry.1 += 1;
    }
    by_word
        .into_iter()
        .filter(|(_, (rules, _))| rules.len() >= 2)
        .map(|(word, (rules, n))| false_block_pattern_finding(&word, rules.len(), n))
        .collect()
}

/// Mark the candidates the memory already knows an outcome for: a live item
/// tagged `thor-bug:<fingerprint>` is reported, one also (or only) tagged
/// `thor-bug-resolved:<fingerprint>` is resolved.
fn reconcile(book: &mut Book, store: &EventStore) {
    if !book.candidates.iter().any(|c| matches!(c.status, Status::New | Status::Presented | Status::Reported)) {
        return;
    }
    let mut reported = std::collections::HashSet::new();
    let mut resolved = std::collections::HashSet::new();
    // A log that cannot be read settles no candidate; the next scan tries again.
    let Ok(live_items) = crate::live::live_items(store) else { return };
    for live in live_items {
        for tag in &live.item.tags {
            if let Some(fp) = tag.strip_prefix(REPORT_TAG_PREFIX) {
                reported.insert(fp.to_string());
            } else if let Some(fp) = tag.strip_prefix(RESOLVED_TAG_PREFIX) {
                resolved.insert(fp.to_string());
            }
        }
    }
    for c in &mut book.candidates {
        if c.status == Status::Resolved {
            continue;
        }
        if resolved.contains(&c.fingerprint) {
            c.status = Status::Resolved;
        } else if reported.contains(&c.fingerprint) {
            c.status = Status::Reported;
        }
    }
}

/// Read the log since the last scan, note every finding, reconcile with the
/// memory's own reports, and move the watermark.
/// Errors, with the book untouched, when the log's tip cannot be read.
pub fn scan(db: &Path, store: &EventStore, book: &mut Book, now: i64, version: &str) -> anyhow::Result<()> {
    let head = store.log_tip()?;
    let since = if book.scanned_seq > 0 { book.scanned_seq } else { (head - FIRST_SCAN_EVENTS).max(0) };
    if head > since {
        for finding in detect(store, since) {
            upsert(book, finding, now, version);
        }
    }
    // A panic is noted once and then taken off the panic file.
    for panic in take_panics(db) {
        upsert(book, hook_panic_finding(&panic.event, &panic.location), now, version);
    }
    book.scanned_seq = head.max(book.scanned_seq);
    reconcile(book, store);
    Ok(())
}

/// The candidate to offer now: the oldest new one, else a presented one
/// nobody reported for a day (at most `MAX_PRESENTATIONS` times in all).
fn pick(book: &Book, now: i64) -> Option<usize> {
    let new = book.candidates.iter().enumerate().filter(|(_, c)| c.status == Status::New).min_by_key(|(_, c)| c.first_seen);
    if let Some((i, _)) = new {
        return Some(i);
    }
    book.candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.status == Status::Presented
                && c.presentations < MAX_PRESENTATIONS
                && c.presented_unix.is_some_and(|at| now - at >= RENUDGE_AFTER_SECONDS || at > now)
        })
        .min_by_key(|(_, c)| c.first_seen)
        .map(|(i, _)| i)
}

/// The names the scrubber must know: the memory's project names plus this
/// machine's user and host names.
///
/// `None` when the memory cannot be read: a write-up scrubbed without the project names would
/// carry them out, so none is offered then.
fn known_for(store: &EventStore) -> Option<Known> {
    let mut projects: Vec<String> =
        crate::live::live_items(store).ok()?.into_iter().filter_map(|l| l.item.project).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    projects.retain(|p| p.chars().count() >= 3);
    Some(Known::gather(projects))
}

/// THE NUDGE OF A SESSION'S FIRST PROMPT: at most one candidate per session,
/// never holding. `None` when no mode is installed, the session was already
/// nudged, or nothing is waiting. A candidate that is offered is marked
/// presented and the session is remembered, in one write.
pub fn nudge_for_session(db: &Path, session: &str, now: i64) -> Option<String> {
    let mode = read_mode(db)?;
    // Between scans, with nothing waiting, a prompt costs one small file read: no lock, and the
    // store is not even opened.
    let book = load(db);
    if book.nudged.contains_key(session) {
        return None;
    }
    if !scan_due(&book, now) && pick(&book, now).is_none() {
        return None;
    }
    // The decision is made again under the lock: another session may have nudged meanwhile.
    crate::store_dir::update_json(&book_path(db), |book: &mut Book| nudge_in(db, mode, book, session, now)).ok().flatten()
}

fn scan_due(book: &Book, now: i64) -> bool {
    now - book.last_scan_unix >= SCAN_EVERY_SECONDS || book.last_scan_unix > now
}

/// The nudge itself, on the book as it is under the lock.
fn nudge_in(db: &Path, mode: Mode, book: &mut Book, session: &str, now: i64) -> Option<String> {
    if book.nudged.contains_key(session) {
        return None;
    }
    let due = scan_due(book, now);
    if !due && pick(book, now).is_none() {
        return None;
    }
    let store = crate::store_dir::open_existing(db).ok()?;
    let version = version_text();
    if due {
        scan(db, &store, book, now, &version).ok()?;
        book.last_scan_unix = now;
    }
    let chosen = pick(book, now);
    let text = chosen.and_then(|i| {
        let known = known_for(&store)?;
        let c = &book.candidates[i];
        let w = WriteUp {
            fingerprint: &c.fingerprint,
            signal: c.finding.signal.as_str(),
            title: &c.finding.title,
            summary: &c.finding.summary,
            why_thor: &c.finding.why_thor,
            evidence: &c.finding.evidence,
            expected: &c.finding.expected,
            actual: &c.finding.actual,
            fix_area: &c.finding.fix_area,
            version: &c.version,
        };
        Some(bug_report::nudge(&w, mode, &known))
    });
    if let Some(i) = chosen {
        let c = &mut book.candidates[i];
        c.status = Status::Presented;
        c.presented_unix = Some(now);
        c.presentations = c.presentations.saturating_add(1);
        book.nudged.insert(session.to_string(), now);
        while book.nudged.len() > SESSIONS_KEPT {
            let oldest = book.nudged.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => book.nudged.remove(&k),
                None => break,
            };
        }
    }
    text
}

/// `doctor_line`, only while a candidate is waiting (new or presented): the
/// evaluation routine reads it as a THOR health line.
pub fn open_line(db: &Path) -> Option<String> {
    open_line_at(db, crate::time::now_unix())
}

/// A new candidate stays open for a week, a presented one until it was offered `MAX_PRESENTATIONS`
/// times. After that nobody will be asked again, so it must not keep every project on the daily
/// rhythm until the next install.
pub const OPEN_NEW_FOR_SECONDS: i64 = 7 * 24 * 3600;

pub fn open_line_at(db: &Path, now: i64) -> Option<String> {
    let book = load(db);
    let open = |c: &Candidate| match c.status {
        Status::New => now - c.first_seen < OPEN_NEW_FOR_SECONDS,
        Status::Presented => c.presentations < MAX_PRESENTATIONS,
        _ => false,
    };
    book.candidates.iter().any(open).then(|| doctor_line(db)).flatten()
}

/// One line for doctor: the mode and the candidates by status. `None` when
/// there is nothing to say (no mode and no candidates).
pub fn doctor_line(db: &Path) -> Option<String> {
    let mode = read_mode(db);
    let book = load(db);
    if mode.is_none() && book.candidates.is_empty() {
        return None;
    }
    let count = |s: Status| book.candidates.iter().filter(|c| c.status == s).count();
    let mode_words = match mode {
        Some(Mode::Release) => "release (a bug candidate is offered to the agent, and published only with your go)",
        Some(Mode::Test) => "test (a bug candidate is shown to the agent and reported to you, never published)",
        None if bug_reports_off(db) => "off (switched off by the owner: nothing is offered or sent)",
        None => "not set (nothing is offered; run install again to set it)",
    };
    Some(format!(
        "THOR bug candidates: mode {mode_words}; {} new, {} presented, {} reported, {} resolved",
        count(Status::New),
        count(Status::Presented),
        count(Status::Reported),
        count(Status::Resolved)
    ))
}

#[cfg(test)]
mod tests;
