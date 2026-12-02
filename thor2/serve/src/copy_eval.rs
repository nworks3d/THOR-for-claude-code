//! THE WEEKLY CHECK ON A READ-ONLY COPY (owner "the report
//! is made where the session runs").
//!
//! A copy cannot write the log, so it cannot start an evaluation or file a
//! report the way the main machine does. What it CAN do is what a session on
//! it already does: call the THOR tool server, which on a copy is the replica
//! connector, and the connector QUEUES every write for the main machine.
//! This module is the rest of that road, in two halves. Nothing here needs the
//! connector's address: a session's THOR tools may come from a connector that
//! is added in claude.ai (Claude's own signed-in connection), whose address
//! is stored nowhere on the machine and which only that connection can pass.
//! So the proof travels through the SAME tool as the report.
//!
//! THE COPY'S HALF (`copy_stop`, run by the Stop hook):
//!
//! 1. When the project is due (the same rhythm as the main machine: the cadence
//!    of the plan, ten minutes of the session's own work, never its first Stop,
//!    `usefulness::stop_decision`) and the session is connected (`connected`:
//!    a configured connector, or THOR tools in this session's own transcript),
//!    the Stop holds the turn with a copy-specific ask: judge, correct, and
//!    file the report with `mcp__thor__remember` (kind report, tag
//!    evaluation-report). The connector queues it and answers "queued...
//!    capture <id>".
//! 2. At the next Stop, THOR reads Claude Code's own transcript of the session
//!    (`find_filing`): the filing must be a real tool call of that session with
//!    a non-error result naming its queue capture id. It then builds an
//!    ATTESTATION (`CopyAttestation`: session, project, report id, tool-use id,
//!    capture id, the sha256 of the report text, the transcript time of the
//!    result, the session's other queued writes, and a seal over all of it)
//!    and holds the turn ONCE more, with the exact `remember` call that sends
//!    it (`proof_text`): kind report, id `eval-attest-<capture id>`, tag
//!    `copy-attestation`, the attestation as the text. The connector queues
//!    that call like any write. It is never held a second time for the same
//!    capture.
//!
//! THE MAIN MACHINE'S HALF (`settle`, run by `sync drain`): a queued
//! evaluation report is not replayed as an ordinary `remember` (it would be
//! refused: no evaluation start is open on this log for it). It is HELD until
//! the queued attestation note with its capture id arrives (`is_copy_attestation`;
//! it is read, never stored as a memory item). Then `verify` compares the two:
//! the seal, the capture id, the report id, the project and the sha256 of the
//! queued text. A match files the report with the machine section THOR composes
//! from the attestation (`machine_lines`) and a valid validator record, so the
//! report COUNTS like any other (`model::store::file_copy_evaluation`). Any
//! mismatch files it dead with the reason. No attestation within a day files
//! it dead too. Nothing is ever counted on a text's word.
//!
//! ONE REPORT UNDER AN ID. A session may file the same report id twice (the
//! first never got its proof). The proven filings settle first, newest capture
//! first; any other held filing of an id whose report already counts is closed
//! as SUPERSEDED, not filed, and its capture is remembered so a replay or the
//! late proof of it files nothing.
//!
//! WHAT A COPY'S EVALUATION COVERS, SAID PLAINLY IN THE MACHINE SECTION. A copy
//! keeps no record of which notes fired, and the frozen lists live in the main
//! machine's log. So a copy's evaluation holds only what a copy can do: the
//! verdicts and corrections the session made through the tool (the queued
//! writes, named in the attestation) and its own summary. The verdict list, the
//! batch, the A4 list, the disputes and the false-block sweep stay owed on the
//! main machine, whose own weekly check settles them.
//!
//! WHAT THIS DOES NOT PROVE. The connector carries no auth of its own (the
//! tunnel or Claude's connection is the gate), so the attestation proves that
//! the report is the one the copy's Stop verified in a transcript, not who
//! sent it. A forged one needs a connection to the connector and a report
//! that was really queued, and the seal stops an edited one.

use crate::attest;
use model::item::{Item, Kind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use thor_core::event_store::EventStore;
use thor_core::inbox::InboxOp;

mod attestation;
mod session;
mod stop;
mod settle;
pub use attestation::*;
pub use session::*;
pub use stop::*;
pub use settle::*;

#[cfg(test)]
mod tests;
