//! A CHANGED INSTRUCTION FILE REACHES A RUNNING SESSION.
//!
//! Claude Code reads its instruction files (the user `CLAUDE.md` in its config folder, and for the
//! session's folder and each parent folder `CLAUDE.md`, `CLAUDE.local.md`, `.claude/CLAUDE.md` and
//! `AGENTS.md`) once, when a session starts. A file edited while the session runs would otherwise
//! keep working on the old text. So the start records, per session, a fingerprint of each such file
//! that exists, and keeps a content-addressed snapshot of its text beside the memory; each typed
//! prompt compares the files with that record and hands over, once, the lines that changed (or says
//! the file appeared or vanished). The record is then brought up to date, so the prompt after says
//! nothing.
//!
//! The record is one sidecar beside the memory, one entry per session, bounded like `pin_sync`
//! (`SESSIONS_KEPT`, the one active longest ago goes). Snapshots are files named after the
//! fingerprint of their text in a folder beside the memory; one no kept session refers to is removed
//! (not one written in the last minutes, which a session may be about to record). A file over
//! `SNAPSHOT_MAX_BYTES` is not read or diffed: its size and modified time are its fingerprint and the
//! hand-over only says it changed and must be re-read. Best effort like every sidecar: a record that
//! cannot be read or written loses a hand-over, never a turn. A session with no record is only
//! recorded.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The sidecar beside the store.
pub const FILE: &str = "instruction-files-seen.json";

/// The folder beside the store that holds the snapshots of the text of the files in the record.
pub const SNAPSHOT_DIR: &str = "instruction-files-seen";

/// A file over this many bytes is not read: it is fingerprinted by size and modified time.
pub const SNAPSHOT_MAX_BYTES: u64 = 65_536;

/// The most a hand-over says about one file.
pub const DIFF_MAX_BYTES: usize = 3000;

/// The note that ends a hand-over cut at `DIFF_MAX_BYTES`.
const CUT_NOTE: &str = "... re-read the whole file with the Read tool";

/// A snapshot younger than this is never removed: a session may be about to record it.
const PRUNE_GRACE_SECS: u64 = 600;

/// The most cells the line comparison fills in; a larger difference is listed whole.
const DIFF_CELLS_MAX: usize = 1_000_000;

/// The prefix of the fingerprint of a file too large to be read.
const BIG_PREFIX: &str = "big-";

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

fn snapshot_dir(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, SNAPSHOT_DIR)
}

/// What one session saw: the fingerprint of each instruction file by path, and when it was last active.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Entry {
    t: i64,
    files: BTreeMap<String, String>,
}

type Sessions = BTreeMap<String, Entry>;

/// The instruction files Claude Code loads for a session in `cwd`, whether they exist or not:
/// the user file in `config_dir`, then the four files of `cwd` and of each parent folder.
pub fn instruction_files(cwd: Option<&Path>, config_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = config_dir.map(|dir| dir.join("CLAUDE.md")).into_iter().collect();
    for folder in cwd.into_iter().flat_map(Path::ancestors) {
        files.push(folder.join("CLAUDE.md"));
        files.push(folder.join("CLAUDE.local.md"));
        files.push(folder.join(".claude").join("CLAUDE.md"));
        files.push(folder.join("AGENTS.md"));
    }
    files
}

/// `instruction_files` for this machine: the config folder is where Claude Code keeps it.
fn files_here(cwd: Option<&Path>) -> Vec<PathBuf> {
    instruction_files(cwd, model::claude_dirs::config_dir().as_deref())
}

/// A short stable fingerprint of a file's text.
fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// What the files hold right now: the fingerprint of each one that exists, and the text of each
/// one small enough to be read, by fingerprint.
#[derive(Default)]
struct Observed {
    prints: BTreeMap<String, String>,
    texts: BTreeMap<String, String>,
}

fn observe(files: &[PathBuf]) -> Observed {
    let mut seen = Observed::default();
    for file in files {
        let Ok(meta) = std::fs::metadata(file) else { continue };
        if !meta.is_file() {
            continue;
        }
        let key = file.to_string_lossy().into_owned();
        if meta.len() > SNAPSHOT_MAX_BYTES {
            let modified = meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            seen.prints.insert(key, format!("{BIG_PREFIX}{}-{modified}", meta.len()));
            continue;
        }
        let Ok(bytes) = std::fs::read(file) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let print = fingerprint(&text);
        seen.prints.insert(key, print.clone());
        seen.texts.insert(print, text);
    }
    seen
}

fn snapshot_file(db: &Path, print: &str) -> PathBuf {
    snapshot_dir(db).join(format!("{print}.txt"))
}

/// Writes the snapshot of each text that has none yet.
fn save_snapshots(db: &Path, texts: &BTreeMap<String, String>) {
    for (print, text) in texts {
        let file = snapshot_file(db, print);
        if file.exists() {
            continue;
        }
        let _ = std::fs::create_dir_all(snapshot_dir(db));
        let _ = crate::store_dir::write(&file, text.as_bytes());
    }
}

/// Removes every snapshot no kept session refers to, except one written less than `grace_secs` ago.
fn prune_snapshots(db: &Path, grace_secs: u64) {
    let Ok(referenced) = crate::store_dir::update_json(&path(db), |all: &mut Sessions| {
        all.values().flat_map(|entry| entry.files.values().cloned()).collect::<BTreeSet<String>>()
    }) else {
        return;
    };
    let Ok(listing) = std::fs::read_dir(snapshot_dir(db)) else { return };
    for entry in listing.flatten() {
        let file = entry.path();
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if referenced.contains(stem) {
            continue;
        }
        let young = entry.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() < grace_secs);
        if !young {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// Record what the session start can see: call it once per session start.
pub fn record_start(db: &Path, session: &str, cwd: Option<&Path>) {
    record_start_with(db, session, &files_here(cwd), thor_core::time::now_unix(), PRUNE_GRACE_SECS);
}

fn record_start_with(db: &Path, session: &str, files: &[PathBuf], now: i64, grace_secs: u64) {
    let seen = observe(files);
    save_snapshots(db, &seen.texts);
    let _ = crate::store_dir::update_json(&path(db), |all: &mut Sessions| {
        all.insert(session.to_string(), Entry { t: now, files: seen.prints });
        crate::pin_sync::drop_oldest_by(all, session, |entry| entry.t);
    });
    prune_snapshots(db, grace_secs);
}

/// What changed in one file: its path, and its fingerprint before and after (`None`: not there).
struct Change {
    path: String,
    before: Option<String>,
    after: Option<String>,
}

/// The text to hand over at a typed prompt: one block per instruction file that changed since this
/// session last saw it, `None` when nothing did. The record is brought up to date either way.
pub fn at_prompt(db: &Path, session: &str, cwd: Option<&Path>) -> Option<String> {
    at_prompt_with(db, session, &files_here(cwd), thor_core::time::now_unix(), PRUNE_GRACE_SECS)
}

fn at_prompt_with(db: &Path, session: &str, files: &[PathBuf], now: i64, grace_secs: u64) -> Option<String> {
    let seen = observe(files);
    save_snapshots(db, &seen.texts);
    let changes = crate::store_dir::update_json(&path(db), |all: &mut Sessions| {
        let Some(entry) = all.get_mut(session) else {
            all.insert(session.to_string(), Entry { t: now, files: seen.prints.clone() });
            crate::pin_sync::drop_oldest_by(all, session, |entry| entry.t);
            return Vec::new();
        };
        let paths: BTreeSet<&String> = entry.files.keys().chain(seen.prints.keys()).collect();
        let changes: Vec<Change> = paths
            .into_iter()
            .filter(|p| entry.files.get(*p) != seen.prints.get(*p))
            .map(|p| Change { path: p.clone(), before: entry.files.get(p).cloned(), after: seen.prints.get(p).cloned() })
            .collect();
        if !changes.is_empty() {
            entry.files = seen.prints.clone();
            entry.t = now;
        } else if now - entry.t > crate::pin_sync::STAMP_AGE_SECS {
            entry.t = now;
        }
        changes
    })
    .ok()?;
    if changes.is_empty() {
        return None;
    }
    let blocks: Vec<String> = changes.iter().filter_map(|change| block(db, change)).collect();
    prune_snapshots(db, grace_secs);
    (!blocks.is_empty()).then(|| blocks.join("\n\n"))
}

/// The text of the snapshot of `print`, when there is one.
fn snapshot_text(db: &Path, print: &str) -> Option<String> {
    std::fs::read_to_string(snapshot_file(db, print)).ok()
}

/// What to say about one changed file; `None` when only its line endings or nothing visible changed.
fn block(db: &Path, change: &Change) -> Option<String> {
    let path = &change.path;
    let (before_print, after_print) = match (change.before.as_deref(), change.after.as_deref()) {
        (Some(_), None) => return Some(format!("[THOR] An instruction file was removed while this session ran: {path}. What you read from it at the start no longer applies.")),
        (None, Some(after)) => return Some(appeared(db, path, after)),
        (Some(before), Some(after)) => (before, after),
        (None, None) => return None,
    };
    let re_read = || Some(format!("[THOR] An instruction file changed while this session ran: {path}. The current text overrides what you read at the start. It could not be compared line by line: re-read the whole file with the Read tool."));
    if before_print.starts_with(BIG_PREFIX) || after_print.starts_with(BIG_PREFIX) {
        return re_read();
    }
    let (Some(before), Some(after)) = (snapshot_text(db, before_print), snapshot_text(db, after_print)) else {
        return re_read();
    };
    let (lines, cut) = capped(&changed_lines(&before, &after), DIFF_MAX_BYTES);
    if lines.is_empty() {
        return None;
    }
    let head = format!("[THOR] An instruction file changed while this session ran: {path}. The current text overrides what you read at the start. Changed lines:");
    Some(join_block(head, &lines, cut))
}

fn appeared(db: &Path, path: &str, print: &str) -> String {
    if print.starts_with(BIG_PREFIX) {
        return format!("[THOR] An instruction file appeared while this session ran: {path}. Its text applies from now on. It is too large to show here: read the whole file with the Read tool.");
    }
    let added: Vec<String> = snapshot_text(db, print).unwrap_or_default().lines().map(|line| format!("+ {line}")).collect();
    let (lines, cut) = capped(&added, DIFF_MAX_BYTES);
    let head = format!("[THOR] An instruction file appeared while this session ran: {path}. Its text applies from now on. Lines:");
    join_block(head, &lines, cut)
}

fn join_block(head: String, lines: &[String], cut: bool) -> String {
    let tail = cut.then(|| CUT_NOTE.to_string());
    std::iter::once(head).chain(lines.iter().cloned()).chain(tail).collect::<Vec<_>>().join("\n")
}

/// The leading lines of `lines` that fit in `max` bytes, and whether some were left out.
fn capped(lines: &[String], max: usize) -> (Vec<String>, bool) {
    let mut used = 0;
    let mut kept = Vec::new();
    for line in lines {
        if used + line.len() + 1 > max {
            return (kept, true);
        }
        used += line.len() + 1;
        kept.push(line.clone());
    }
    (kept, false)
}

/// The lines of `old` that are gone, each as `- <line>`, and the lines of `new` that are added, each
/// as `+ <line>`, in the order of the file: a line comparison on what is left after the common first
/// and last lines are set aside. A difference too large to compare is listed whole.
pub fn changed_lines(old: &str, new: &str) -> Vec<String> {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let old = &old[head..old.len() - tail];
    let new = &new[head..new.len() - tail];
    let mut out = Vec::new();
    if old.len().saturating_mul(new.len()) > DIFF_CELLS_MAX {
        out.extend(old.iter().map(|line| format!("- {line}")));
        out.extend(new.iter().map(|line| format!("+ {line}")));
        return out;
    }
    // longest[i][j]: the longest run of lines shared by old[i..] and new[j..], in one flat table.
    let width = new.len() + 1;
    let mut longest = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            longest[i * width + j] =
                if old[i] == new[j] { longest[(i + 1) * width + j + 1] + 1 } else { longest[(i + 1) * width + j].max(longest[i * width + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            i += 1;
            j += 1;
        } else if longest[(i + 1) * width + j] >= longest[i * width + j + 1] {
            out.push(format!("- {}", old[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", new[j]));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|line| format!("- {line}")));
    out.extend(new[j..].iter().map(|line| format!("+ {line}")));
    out
}

#[cfg(test)]
mod tests;
