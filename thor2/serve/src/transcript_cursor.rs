//! Where the last scan of each transcript file stopped.
//!
//! THE COST THIS CLOSES. The Stop hook looks through the session's transcripts
//! for hook failures and for notes the session read. A main transcript can be
//! over 200 MB, and every Stop read all of it again from byte 0 to find the few
//! new lines at the end.
//!
//! HOW IT HOLDS. One small file beside the store, `transcript-cursors.json`,
//! remembers per scan and file: the length and modified time seen, and the byte
//! offset the scan had reached (always the start of a line). The next scan
//! starts there when the file only grew, and from byte 0 when it shrank or its
//! time went back (a replaced or rewritten file). Both scans record each find
//! once whenever it is found, so reading a few old bytes twice is harmless; the
//! cursor only has to never skip a line that was not handled.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thor_core::event_store::EventStore;

/// The sidecar's name, beside the store.
pub const FILE_NAME: &str = "transcript-cursors.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Cursor {
    len: u64,
    modified_ms: u128,
    offset: u64,
    /// What the hook-fault scan needs from the part already read (`hook_faults::ScanCarry`).
    #[serde(default)]
    carry: crate::hook_faults::ScanCarry,
    /// What the tidy-step timeline needs from the part already read (`order_earlier::TimelineCarry`).
    #[serde(default)]
    order: crate::order_earlier::TimelineCarry,
}

/// The cursors of one store, loaded once per Stop step and saved at its end.
pub struct Cursors {
    path: Option<PathBuf>,
    map: BTreeMap<String, Cursor>,
    changed: bool,
}

/// The size and modified time of a file, as a cursor compares them.
pub fn stamp(file: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(file).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some((meta.len(), modified))
}

impl Cursors {
    /// The cursors saved beside `store`; empty (every scan from byte 0, nothing
    /// saved) when the store has no folder of its own or the file is unreadable.
    pub fn load(store: &EventStore) -> Cursors {
        Self::load_beside(store.path().as_deref())
    }

    /// The cursors saved beside the store file `db`, read without opening the store.
    pub fn load_beside(db: Option<&Path>) -> Cursors {
        let path = db.and_then(|db| db.parent().map(|dir| dir.join(FILE_NAME)));
        let map = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Cursors { path, map, changed: false }
    }

    fn key(kind: &str, file: &Path) -> String {
        format!("{kind}|{}", file.display())
    }

    /// The byte offset a `kind` scan of `file` starts at: where the last one
    /// stopped when the file only grew since, otherwise 0.
    pub fn start(&self, kind: &str, file: &Path) -> u64 {
        let Some(saved) = self.map.get(&Self::key(kind, file)) else { return 0 };
        let Some((len, modified_ms)) = stamp(file) else { return 0 };
        if len < saved.len || modified_ms < saved.modified_ms || saved.offset > len {
            return 0;
        }
        saved.offset
    }

    /// Remember that a `kind` scan of `file` reached `offset`, with the file as
    /// `seen` (taken BEFORE the scan opened it, so it never claims more than was read).
    pub fn set(&mut self, kind: &str, file: &Path, seen: (u64, u128), offset: u64) {
        let saved = self.map.get(&Self::key(kind, file));
        let carry = saved.map(|c| c.carry.clone()).unwrap_or_default();
        let order = saved.map(|c| c.order.clone()).unwrap_or_default();
        let cursor = Cursor { len: seen.0, modified_ms: seen.1, offset, carry, order };
        if self.map.insert(Self::key(kind, file), cursor.clone()) != Some(cursor) {
            self.changed = true;
        }
    }

    /// The files whose last `kind` scan held back a failure that is settled by `now_ms`, with the
    /// session each belongs to: what the sweep of a later hook call records (`attest::record_held_hook_faults`).
    pub fn settled_holds(&self, kind: &str, now_ms: i64) -> Vec<(PathBuf, String)> {
        let prefix = format!("{kind}|");
        self.map
            .iter()
            .filter(|(_, cursor)| cursor.carry.held_until_ms > 0 && cursor.carry.held_until_ms <= now_ms && !cursor.carry.session.is_empty())
            .filter_map(|(key, cursor)| key.strip_prefix(&prefix).map(|file| (PathBuf::from(file), cursor.carry.session.clone())))
            .collect()
    }

    /// What the hook-fault scan that starts at `start` carries over from the one before it:
    /// nothing when it starts at byte 0.
    pub fn carry(&self, kind: &str, file: &Path, start: u64) -> crate::hook_faults::ScanCarry {
        match self.map.get(&Self::key(kind, file)) {
            Some(saved) if start > 0 => saved.carry.clone(),
            _ => Default::default(),
        }
    }

    /// Keep `carry` with the cursor of a `kind` scan of `file` (after `set`).
    pub fn set_carry(&mut self, kind: &str, file: &Path, carry: crate::hook_faults::ScanCarry) {
        if let Some(cursor) = self.map.get_mut(&Self::key(kind, file)) {
            if cursor.carry != carry {
                cursor.carry = carry;
                self.changed = true;
            }
        }
    }

    /// What the timeline scan that starts at `start` carries over from the one before it: nothing
    /// when it starts at byte 0.
    pub fn order_carry(&self, kind: &str, file: &Path, start: u64) -> crate::order_earlier::TimelineCarry {
        match self.map.get(&Self::key(kind, file)) {
            Some(saved) if start > 0 => saved.order.clone(),
            _ => Default::default(),
        }
    }

    /// Keep `order` with the cursor of a `kind` scan of `file` (after `set`).
    pub fn set_order_carry(&mut self, kind: &str, file: &Path, order: crate::order_earlier::TimelineCarry) {
        if let Some(cursor) = self.map.get_mut(&Self::key(kind, file)) {
            if cursor.order != order {
                cursor.order = order;
                self.changed = true;
            }
        }
    }

    /// Write the cursors back when any changed. Entries of files that are gone
    /// are dropped here, so the file never outgrows the transcripts that exist.
    pub fn save(&mut self) {
        let Some(path) = &self.path else { return };
        if !self.changed {
            return;
        }
        self.map.retain(|key, _| key.split_once('|').is_some_and(|(_, file)| Path::new(file).exists()));
        if let Ok(text) = serde_json::to_string(&self.map) {
            let _ = crate::store_dir::write(path, text);
        }
        self.changed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cursors file of the build before the tidy-step timeline had its own carry: no `order`
    /// key in any cursor. It must load as it is, keeping the offset, not read as nothing.
    #[test]
    fn a_cursor_file_without_the_timeline_carry_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let transcript = dir.path().join("session.jsonl");
        std::fs::write(&transcript, "{}
{}
").unwrap();
        let seen = stamp(&transcript).unwrap();

        let mut cursors = Cursors::load_beside(Some(&db));
        cursors.set("hook-faults", &transcript, seen, 3);
        cursors.save();
        let file = dir.path().join(FILE_NAME);
        let mut value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        for cursor in value.as_object_mut().unwrap().values_mut() {
            assert!(cursor.as_object_mut().unwrap().remove("order").is_some(), "the new build writes the field");
        }
        std::fs::write(&file, value.to_string()).unwrap();

        let loaded = Cursors::load_beside(Some(&db));
        assert_eq!(loaded.start("hook-faults", &transcript), 3, "the saved offset is kept");
        assert_eq!(loaded.order_carry("hook-faults", &transcript, 3), Default::default());
    }
}
