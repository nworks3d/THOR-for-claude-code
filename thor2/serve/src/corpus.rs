//! THE REAL-CALL CORPUS: the tool calls and the replies THOR has seen in the
//! last 30 days, kept in two sidecars beside the store so that a rule can be
//! tried against what really happened (`sweep`) instead of against the few
//! forms its writer thought of.
//!
//! WHY IT EXISTS. Two one-off sweeps replayed 146,000 real calls
//! through the guard and 6,600 real replies through the Response Guard. They
//! found 12 rules that refused calls which were fine and 21 answer-guard
//! triggers that were false - none of which a review of reports had shown. A
//! check that has to be run by hand is a check that is not run. This module
//! is the half that keeps the material by itself; `sweep` is the half that
//! tries the rules against it.
//!
//! WHAT IS KEPT. `real-calls.jsonl`, one line per tool call: the tool, its
//! input (every text redacted the way the log redacts a command,
//! `deliver::redact_secrets`, and cut at `STRING_CLIP` characters), the folder
//! and project it ran in, whether THOR's hook refused it and under which
//! rules, whether another hook did, and whether the call ran and succeeded.
//! `real-replies.jsonl`, one line per reply the Response Guard judged: the
//! reply, the owner's prompt, the turn's tool-call list (`respond::
//! turn_commands`) and what the guard said at the time.
//!
//! WHEN IT IS WRITTEN. At every Stop (`record_session`), from the session's
//! own transcript files - the ones THOR already reads there (`attest::
//! session_transcripts`) - and only what is new since the last Stop: a cursor
//! per transcript file (`real-calls-cursor.json`) remembers how far it was
//! read, so a long session is never read twice. The first read of a file is
//! bounded to its last `FIRST_READ_BYTES`, and one Stop spends at most
//! `STOP_BUDGET_MS` on it; what it did not reach is read at the next Stop.
//! `backfill` is the same reader over every transcript of the last 30 days,
//! for a machine that starts with an empty corpus.
//!
//! HOW IT STAYS SMALL. A line older than `KEEP_DAYS` days goes, and when a file
//! is over its cap the oldest lines go until it is under (`prune`). A write
//! that races another Stop's can leave one call twice; a reader keeps the first
//! (`load_calls`). A call whose result arrives after the line that holds it
//! was written is a second, short line (`k:"r"`) that patches the first.
//!
//! THE OWNER'S OFF SWITCH. `install --set-recording off` (`plan::recording_on`)
//! stops every write to both sidecars - the Stop, the reply record and the
//! back-fill - and the sweep then says it has no data instead of reporting that
//! no rule would refuse anything. What is already kept ages out in 30 days.
//!
//! BEST EFFORT, LIKE EVERY SIDECAR: a line that cannot be written is lost,
//! never an error for the hook, and a held store directory (`--no-record`)
//! is left exactly as it was (`store_dir::is_held`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod rows;
mod store;
mod slice;
mod record;
pub use rows::*;
pub use store::*;
pub use slice::*;
pub use record::*;

#[cfg(test)]
mod tests;
