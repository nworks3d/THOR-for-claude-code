//! THOR's trial of a rule: is it a rule with a tooth, or a note?
//!
//! THE TWO TRACKS (the owner's decision this serves): a rule whose tooth
//! provably works goes on the RULE track and carries its check; a rule that
//! provably cannot have one becomes a NOTE and carries none; and anything in
//! between is refused with the one fix the writer can run. Nothing here
//! guesses: every answer comes from trying the hook's own pipeline
//! (`guard_verdict::pre_tool`) on a store that holds only the rule
//! (`model::store::one_item_store`), with calls THOR builds itself, and from
//! the real calls in the log (`legit`).
//!
//! WHAT IS TRIED (`trial`, in `decide`'s order):
//! 1. UNTRYABLE - a file check with no registered working copy: refused
//!    when the session stands in that project (the one fix, registering it,
//!    can run right there), else stored as a note that keeps the check
//!    PENDING in its record, for the machine to try once the project is
//!    registered. A global rule's file check, an unreadable file and a
//!    malformed dispute are refused naming their fix.
//! 2. A4 - a check whose literal the rule's own text does not name is refused
//!    when this write attaches or changes it; a write that leaves an old
//!    failure untouched (pin, unpin, tags) lands, undecided. At a
//!    retest only, OLD contains stock (`model::store::old_contains_stock`,
//!    old stock) is tried on as if named: when it bites in the registered working
//!    copy it is a rule, and its record carries the fragment it guards;
//!    otherwise A4 answers exactly as before.
//! 3. FALSE NOW - a file check that does not hold in the registered checkout:
//!    a note with the check pending when it holds in the session's own
//!    checkout (a worktree or another branch), else refused.
//! 4. A COLLAPSED CHECK (its anchor carries its own literal) is a
//!    whole-command ban and is tried as one.
//! 5. THE WRITER'S CHECK BITES - its forbidden form is refused and every
//!    clean form THOR builds is let through - so it is a rule, unless it
//!    would refuse more than half of at least 5 real calls it reaches:
//!    then the writer narrows it, or names one listed call in
//!    `accept_refusing`.
//! 6. It does not bite (no reach, or it refuses a clean form): it is not
//!    stored, and a tooth THOR builds from the rule's own text (`derive`)
//!    that bites FORCES the write to be refused naming it (8); else a note.
//! 7. No check and nothing to build one from: a note.
//!
//! A DERIVED TOOTH FORCES (`forces`) only when it bites, refuses no real call
//! of another session made before the rule's first refused write,
//! and the rule with it (and any binding it proposes) passes the gate and
//! has room. The writer can dispute one: `legitimate_calls` for a
//! command tooth, `may_change` for a derived contains - a note by dispute,
//! listed for the owner. An earlier check on the rule's own log forces only
//! when no revise with a because removed it and the current text still names
//! its literal.
//!
//! AT A RETEST (`retest`, no write) the same trial runs with no session, and
//! a refusal becomes "needs the agent", a missing working copy "blocked"
//! (`Blocker`). `apply` writes a rule or a note with its record, only while
//! the head is still the one tried.
//!
//! NEVER WRITES a file, never appends to a real store, except `apply`.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use thor_core::event_store::{Event, EventKind, EventStore};

use crate::guard_verdict;
use crate::legit::{self, Corpus, RealCall};
use crate::project::{self, RootProblem};
use model::gate::{NEGATING, WARNING};
use crate::shell;
use model::gate;
use model::item::{Binding, Check, Item, TargetKind};
use model::store::{
    AttemptOutcome, OldContainsStock, PendingCheck, PendingWhy, RecordedVerdict, StoppedForcing, SystemActor, TrialAttempt,
    TrialCorpus, TrialDisputes, TrialEvidence, TrialFields, TrialHistory, TrialRecord, WriteError,
};

mod pipeline;
mod forms;
mod replay;
mod derivation;
mod outcome;
mod work;
mod work_forcing;
mod work_decide;
mod work_steps;
mod matcher;
mod retest;
mod at_write;
#[cfg(any(test, feature = "test-support"))]
pub mod fixture;

pub use pipeline::*;
pub(crate) use forms::*;
pub(crate) use replay::*;
pub(crate) use derivation::*;
pub use outcome::*;
pub use work::*;
pub use matcher::*;
pub use retest::*;
pub use at_write::*;

/// Why a retest cannot decide right now, on the machine's side - the same
/// type `model::store::settlement` holds a rule settled by while it lasts.
pub use model::store::Blocker;

/// Whether a check reads a file (and so needs a working copy to be tried).
use model::checkout::is_file_check;

use model::checkout::{default_branch, git, git_path, head_commit, in_blob};

/// The actor the unit tests apply a retest as: THOR's own token is built in
/// this module only (`model::store`'s `system_actor_is_built_only_in_the_
/// named_modules`), never in a test file.
#[cfg(test)]
fn retest_actor() -> SystemActor {
    SystemActor::new("retest")
}

#[cfg(test)]
mod tests;
