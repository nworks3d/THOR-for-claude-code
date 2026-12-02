//! The Stop hook validates an evaluation report (the watertight
//! teeth build: Z1 reader, Z10, Z11, D10, D14).
//!
//! WHY A READER. The tool server refuses a filing that is plainly a side
//! door, but while the filing call runs its own lines are not in
//! the transcript yet, so the writer can only refuse on positive evidence.
//! And a report can reach the log without passing the writer at all: an
//! older binary, a repair tool, a store written by hand. Measured on a store
//! copy: a report filed with an older `mcp.exe` was stored, and the next Stop
//! never asked for the evaluation again. So nothing counts as an evaluation
//! until THIS reader has checked it, from the log and Claude Code's own
//! transcript only:
//!
//! 1. the event that filed the report is an attested THOR call of its session
//!    S - the three lines `attest::verify_write` demands, now on disk;
//! 2. an evaluation start record of (S, project) began at the log position
//!    the report's machine section names, is not void, and its start note is
//!    in S's transcript (a Stop ask, the typed command, or the skill call);
//! 3. the filing gate, run again on the log as it stood at the filing
//!    (`EventStore::truncated_copy`), lets it through;
//! 4. the machine block is byte for byte the one THOR derives from that log;
//! 5. the filing call's result carries a transcript timestamp (`filed_at`);
//! 6. no item on the evaluation's frozen lists was written in its window
//!    from outside an attested call of S (D10), judged by every verification
//!    recorded since - this same Stop records them first.
//!
//! THE ANSWER IS RECORDED ONCE: one `gate_stood_aside` by `eval-validator`
//! per filing (`model::store::record_evaluation_validation`). Every later
//! reader - the evaluation debt, doctor, the carry of THOR's own open points
//! - reads that record, never a transcript again.
//!
//! A MISSING TRANSCRIPT IS INVALID, never a way out: deleting a file does not
//! waive anything. A transcript that exists, is larger than 64 KB and holds
//! not one tool call THOR can parse, although a filing call must be in it, or
//! tool calls it fails to read (a `tool_use` structure no known line matches),
//! is FORMAT DRIFT (D14): a Claude Code update changed its shape. A large
//! transcript with no tool call at all is just a chat-only turn. Then no report counts, nothing is asked that
//! cannot be filed, and every turn says so (`DRIFT_LINE`). Rewriting a
//! transcript to look drifted is a forged artifact (N9).

use crate::attest::{self, Found, WriteAttestation};
use model::item::Item;
use model::store::{
    CarryEntry, EvaluationStart, EvaluationValidation, FilingContext, SystemActor, VerdictShares, WriteDoor,
};
use serde_json::Value;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use thor_core::event_store::{Event, EventKind, EventStore};

mod transcript;
mod validate;
mod machine_filed;
mod records;
mod skew;
mod rot;

pub use transcript::*;
pub use validate::*;
use machine_filed::*;
pub use records::*;
pub use skew::*;
pub use rot::*;

/// TEST SUPPORT, shared by every crate whose fixture needs an evaluation
/// that COUNTS: filed the way Claude Code files one, then validated the way
/// the next Stop validates it. Writes only under the folder it is given.
pub mod fixture;

#[cfg(test)]
mod tests;
