//! Where an evaluation starts: in the log, with the lists its report is held
//! to frozen inside the start record,
//! and with THOR deciding the project's old rules itself before anything is
//! asked of the session.
//!
//! WHY THE LOG AND NOT A SIDECAR. the hook handed the start
//! over to the tool server in a small file beside the store
//! (`evaluation-sessions.json`). Any local process could write that file:
//! editing it moved the start, emptied the list, or tied a filing to a
//! session that never ran the evaluation. Now the start is ONE event on the
//! log, written by THOR's own `eval-machine` (a reserved actor, on a reserved
//! id - `model::store::record_evaluation_start`), and every reader - the
//! filing gate in the tool server, the hook's own messages - reads it back
//! from the log (`model::store::open_evaluation_start`). The old sidecar is
//! deleted on the first Stop of this build and never read again.
//!
//! WHAT STARTS ONE. Three signals, all in the hook (`bin/serve.rs`):
//! - the Stop hook asking for the evaluation;
//! - the owner typing the routine's command as the first word of a prompt
//!   (`/t-eval` or `/thor-eval`, or a name listed in `extra_names_path`) -
//!   always, whether or not the evaluation is due yet, and never from a
//!   prompt a subagent receives;
//! - a `Skill` (or `SlashCommand`) call naming the routine, but ONLY while
//!   the evaluation is actually due (the Stop hook would ask for it now).
//!   Otherwise that call starts nothing and gets one of two plain answers
//!   (`not_due_note`, `continue_note`).
//!
//! An evaluation stays open until its own report is on the log (or it grows
//! older than `model::store::EVALUATION_OPEN_HOURS`), so a second signal - an
//! ask on a later turn, the command typed again - never moves the start and
//! never grows the lists: it gets the open one back.
//!
//! THE MACHINE DECIDES THE OLD RULES AT THE START. `start` writes
//! the start record FIRST (the judgement list and the open points), then
//! runs `machine_pass` under a time box, then writes ONE more event on the
//! same record - the batch record - with what is left for the session: the
//! frozen batch (rules that need a fix only the agent can make, at most 8),
//! the A4 list (rules whose check bites and whose text only has to name its
//! literal, at most 16) and the machine's own decisions. Two writes, in that
//! order, because the hook runs under Claude Code's hook timeout: a hook
//! killed in between leaves a start record without a batch, which is the
//! marker `resume` reads at the session's next Stop, and the filing gate
//! refuses until the batch is there.
//!
//! WHAT THE PASS DOES (`machine_pass`): THOR's own retest (`teeth::retest`,
//! the root from the registration only, never `git log -S`) on every old rule
//! of the project with no current verdict, on every note that keeps a
//! pending check, and on every rule-track `contains` check whose literal was
//! uncommitted or whose file changed. A rule or a note it can decide it
//! WRITES, as `teeth-eval` (an old contains check counted under Q24 as
//! `retest`, the only name the store takes that mark from). A rule held by
//! something only the owner can lift
//! - no registered working copy, a working tree that is mid-change - goes to
//!   THOR's own open point for that subject, written and closed by
//!   `eval-machine`. Only what needs the agent is handed to the session.

use crate::legit::Corpus;
use crate::project;
use crate::teeth::{self, ApplyError, Change, Maintenance};
use model::item::{Check, Item, Kind};
use model::store::{
    Blocker, EvaluationStart, Frozen, MachineBlocker, MachineItem, MachineOutcome, MachinePass, MachinePoint, Settled,
    Settlement, SystemActor,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thor_core::event_store::{EventKind, EventStore};

mod commands;
mod start;
mod candidates;
mod points;
mod machine_pass;
mod fired;
mod note_budget;
mod note_sections;
mod ask;

pub use commands::*;
pub use start::*;
pub use candidates::*;
pub use points::*;
pub use machine_pass::*;
pub use fired::*;
pub use note_budget::*;
use note_sections::*;
pub use ask::*;

#[cfg(test)]
mod pass_tests;

#[cfg(test)]
mod tests;
