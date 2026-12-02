//! What the owner said: the part of an evaluation that reads the messages the
//! owner typed since the project's previous evaluation, so the evaluating
//! assistant can store the wishes among them that should still hold later.
//!
//! WHY. A beginner never says "this is a rule". They just talk: "always ask me
//! before you delete anything", "keep the answers short". The assistant has to
//! find such a wish itself, in whatever language it is written, and THOR has no
//! word list to find it with. So THOR hands the evaluation the owner's own
//! messages and holds the report until the assistant has printed them.
//!
//! WHAT THIS MODULE DOES, in the order the evaluation uses it:
//! 1. `freeze` - at the evaluation start, collects the owner-typed prompts of
//!    the project's main sessions in a window (after the project's cursor, or
//!    the last 7 days when it has none) and keeps only the window and the
//!    counts (`model::store::SaidFrozen`). The words themselves are never
//!    written to the log.
//! 2. `render` and `plan` - what `serve said --project <name>` prints: the same
//!    window read again from the transcripts, oldest first, one line each with
//!    its date, capped at `PRINT_CAP_CHARS`; the last line says how many newer
//!    messages wait for the next evaluation.
//! 3. `record_print_evidence` - when the filing is made, THOR reads this
//!    session's own transcript and, if the print command ran after the start,
//!    writes `model::store::SAID_PRINTED_KIND` on the log. The filing gate and
//!    the machine section read that record, never a live transcript.
//! 4. `advance_cursor` - only when a report that counts is filed, the cursor
//!    moves to the last message that was printed, so nothing is dropped.
//!
//! WHAT THIS CANNOT PROVE. THOR can show that the list existed and was printed.
//! It cannot tell whether the assistant read it well or stored the right
//! wishes: that judgement is the assistant's own and is only written down in
//! its own text.
//!
//! A transcript is somebody else's file: one that cannot be read is skipped
//! and counted, never an error.

use model::store::{EvaluationStart, SaidFrozen};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thor_core::event_store::EventStore;

mod collect;
mod resume;
mod cursor;
mod evidence;
pub(crate) use collect::*;
pub use resume::*;
pub use cursor::*;
pub use evidence::*;

/// A message shorter than this many characters (after white space is folded
/// to single spaces) is left out: "yes", "go", "ok".
pub const MIN_CHARS: usize = 20;

/// The window of a project that has no cursor yet, in days.
pub const FIRST_WINDOW_DAYS: i64 = 7;

/// `serve said` prints at most about this many characters.
pub const PRINT_CAP_CHARS: usize = 20_000;

/// One message is cut at this many characters.
pub const MESSAGE_CLIP_CHARS: usize = 2_000;

/// Room kept below the cap for the heading and the last line.
const PRINT_RESERVE_CHARS: usize = 400;

/// One message the owner typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub at_ms: i64,
    pub text: String,
}

/// What `collect_in` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collected {
    /// Oldest first; short and repeated messages left out; secrets blanked.
    pub list: Vec<Said>,
    /// Transcript files in the window that could not be read.
    pub unreadable: usize,
}

// ---------------------------------------------------------------- time

/// The time of a transcript timestamp in milliseconds (`2026-03-02T10:00:30.123Z`).
pub fn ms_of_timestamp(at: &str) -> Option<i64> {
    let seconds = crate::eval_filing::unix_of_timestamp(at)?;
    let fraction = at.split_once('.').map(|(_, rest)| rest.chars().take_while(|c| c.is_ascii_digit()).take(3).collect::<String>()).unwrap_or_default();
    let ms = format!("{fraction:0<3}").parse::<i64>().unwrap_or(0);
    Some(seconds * 1000 + ms)
}

pub fn date_of_ms(ms: i64) -> String {
    crate::time::iso8601_from_unix(ms / 1000).chars().take(16).collect::<String>().replace('T', " ")
}

// ------------------------------------------------------------- reading

#[cfg(test)]
mod tests;
