//! A CHANGED PINNED NOTE REACHES A RUNNING SESSION.
//!
//! The pinned notes are handed over at a session's start. A note pinned, revised, unpinned or
//! retracted while the session runs would otherwise reach it only at its next start or compaction.
//! So the start records, per session, a short fingerprint (a hash of the text) of every pinned
//! note it was handed, and each typed prompt compares the pinned notes that apply now with that
//! record: a note that is new or whose text changed is handed over once, in full, and a note that
//! no longer applies is named in one line. The record is then brought up to date, so the prompt
//! after says nothing.
//!
//! One small sidecar beside the store, one entry per session, bounded like `reply_breach`: past
//! `SESSIONS_KEPT` sessions the one that was active longest ago goes. Best effort like every
//! sidecar: a record that cannot be read or written loses a hand-over, never a turn. A session
//! with no record (its entry was dropped) is only recorded: it is never handed every pinned note
//! again.

use crate::live::LiveItem;
use crate::rank::RankedItem;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The sidecar beside the store.
pub const FILE: &str = "pins-handed.json";

/// How many sessions the sidecar keeps an entry for (the most recently active ones).
pub(crate) const SESSIONS_KEPT: usize = 50;

/// An entry untouched for this long is stamped again, so an active session is never the oldest.
pub(crate) const STAMP_AGE_SECS: i64 = 3600;

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

/// What one session was handed: the fingerprint of each pinned note by id, and when it was last active.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Entry {
    t: i64,
    pins: BTreeMap<String, String>,
}

type Sessions = BTreeMap<String, Entry>;

/// A short stable fingerprint of a text: the first 8 bytes of its SHA-256, as hex.
pub(crate) fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn fingerprints(items: &[RankedItem]) -> BTreeMap<String, String> {
    items.iter().map(|r| (r.id.clone(), fingerprint(&r.item.text))).collect()
}

/// Every pinned note that applies in `project`, in the session start block or delivered as an
/// overflow pin, filtered for the kind of session as the start block is.
pub fn current(candidates: &[LiveItem], project: Option<&str>, headless: bool) -> Vec<RankedItem> {
    let mut all = crate::session_start::select(candidates, project);
    all.extend(crate::session_start::select_overflow(candidates, project));
    crate::session_start::split_for_session_start(all, headless).0
}

/// Record what the session start handed over.
pub fn record_start(db: &Path, session: &str, handed: &[RankedItem]) {
    record_start_at(db, session, handed, thor_core::time::now_unix());
}

fn record_start_at(db: &Path, session: &str, handed: &[RankedItem], now: i64) {
    let pins = fingerprints(handed);
    let _ = crate::store_dir::update_json(&path(db), |all: &mut Sessions| {
        all.insert(session.to_string(), Entry { t: now, pins });
        drop_oldest(all, session);
    });
}

fn drop_oldest(all: &mut Sessions, keep: &str) {
    drop_oldest_by(all, keep, |entry| entry.t);
}

/// Past `SESSIONS_KEPT` entries, drops the one whose `active` time is oldest, never `keep`.
/// Shared by every per-session sidecar of this kind.
pub(crate) fn drop_oldest_by<E>(all: &mut BTreeMap<String, E>, keep: &str, active: impl Fn(&E) -> i64) {
    while all.len() > SESSIONS_KEPT {
        let oldest = all.iter().filter(|(k, _)| k.as_str() != keep).min_by_key(|(_, e)| active(e)).map(|(k, _)| k.clone());
        match oldest {
            Some(oldest) => all.remove(&oldest),
            None => break,
        };
    }
}

/// What the prompt hands over: the text, and the ids of the notes whose text is in it.
pub struct Handover {
    pub text: String,
    pub shown: Vec<String>,
}

/// The pinned notes of `current` that changed since `session` was last handed them, rendered
/// within the hook output limit, and one line per note that no longer applies. `already` are
/// notes this same prompt handed over by another door; they count as handed and are not repeated.
/// The record is brought up to date either way. `None` when nothing changed.
pub fn at_prompt(db: &Path, session: &str, current: &[RankedItem], already: &[String]) -> Option<Handover> {
    at_prompt_at(db, session, current, already, thor_core::time::now_unix())
}

fn at_prompt_at(db: &Path, session: &str, current: &[RankedItem], already: &[String], now: i64) -> Option<Handover> {
    let now_pins = fingerprints(current);
    let (changed, gone) = crate::store_dir::update_json(&path(db), |all: &mut Sessions| {
        let Some(entry) = all.get_mut(session) else {
            all.insert(session.to_string(), Entry { t: now, pins: now_pins.clone() });
            drop_oldest(all, session);
            return (Vec::new(), Vec::new());
        };
        let changed: Vec<String> = now_pins
            .iter()
            .filter(|(id, print)| entry.pins.get(*id) != Some(*print) && !already.contains(id))
            .map(|(id, _)| id.clone())
            .collect();
        let gone: Vec<String> = entry.pins.keys().filter(|id| !now_pins.contains_key(*id)).cloned().collect();
        if entry.pins != now_pins {
            entry.pins = now_pins.clone();
            entry.t = now;
        } else if now - entry.t > STAMP_AGE_SECS {
            entry.t = now;
        }
        (changed, gone)
    })
    .ok()?;
    if changed.is_empty() && gone.is_empty() {
        return None;
    }
    let items: Vec<RankedItem> = current.iter().filter(|r| changed.contains(&r.id)).cloned().collect();
    let gone_lines: Vec<String> = gone.iter().map(|id| format!("[THOR] Standing rule no longer applies: {id}")).collect();
    let head = (!items.is_empty()).then(|| "[THOR] Standing rules changed while this session ran. Follow these from now on:".to_string());
    let room = model::item::HOOK_OUTPUT_LIMIT_BYTES
        .saturating_sub(head.as_ref().map_or(0, |h| h.len() + 2))
        .saturating_sub(gone_lines.iter().map(|l| l.len() + 1).sum::<usize>());
    let rendered = crate::session_start::render_within(&items, room);
    let shown = rendered.as_ref().map(|r| r.shown.clone()).unwrap_or_default();
    let parts: Vec<String> = head.into_iter().chain(rendered.map(|r| r.text)).chain(gone_lines).collect();
    Some(Handover { text: parts.join("\n"), shown })
}

#[cfg(test)]
mod tests;
