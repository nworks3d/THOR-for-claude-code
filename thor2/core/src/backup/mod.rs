//! GitHub backup + restore for THOR's event log.
//!
//! The backup IS the event log, exported as canonical append-only JSONL. Because
//! the log only ever grows, each day's export is a near-pure git append -
//! delta-compresses to almost nothing, diffs are human-readable, retention is
//! just git history. Restore replays the log into a fresh store and REQUIRES
//! every replayed `this_hash` to equal the recorded one, so a restore that does
//! not faithfully reconstruct the store fails loudly instead of silently
//! producing a different memory. (Replay-determinism is THOR's own proven M0
//! property; this makes it the backup's integrity guarantee.)

use crate::event_store::{EventKind, EventStore};

use crate::file_write::write_in_one_piece;
use serde_json::Value;
use std::ffi::OsStr;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Do not push more than once per this many hours (debounce for the SessionStart hook).
const DEBOUNCE_HOURS: u64 = 20;

/// One export segment never grows past this many bytes. GitHub refuses any
/// file over 100 MiB (104,857,600 bytes) and warns above 50 MB, so a segment
/// is cut well under both: the single `events.jsonl` crossed the limit on
/// And every backup since then failed at the push.
pub const SEGMENT_MAX_BYTES: usize = 50_000_000;

/// A local, never-pushed commit holding an object bigger than this can never
/// be pushed to GitHub, so it is replaced rather than retried forever.
pub const PUSH_LIMIT_BYTES: u64 = 90_000_000;

/// The two sizes `backup_to_repo_sized` works with - a seam so tests can use
/// kilobytes instead of megabytes.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub segment_bytes: usize,
    pub push_limit_bytes: u64,
}

impl Sizes {
    pub const DEFAULT: Sizes = Sizes { segment_bytes: SEGMENT_MAX_BYTES, push_limit_bytes: PUSH_LIMIT_BYTES };
}

mod export;
mod git;
mod lock;
mod restore;
mod run;
mod target;

pub use export::*;
pub use git::*;
pub use restore::*;
pub use run::*;
pub use target::*;
use lock::*;

#[cfg(test)]
mod tests;
