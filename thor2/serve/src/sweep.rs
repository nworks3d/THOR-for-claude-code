//! THE STANDING SWEEP: every rule that can refuse a call, and every entry of
//! the answer rulebook, tried against the real calls and replies of the last
//! 30 days (`corpus`), through the very functions the hook uses
//! (`guard_verdict::pre_tool_in`, `respond::guard_verdict_in_turn`).
//!
//! WHY. The owner's standard: THOR must work whatever kind of
//! work is done, without him hunting for defects. Two one-off sweeps that day
//! replayed 146,000 real calls and 6,600 real replies and found twelve rules
//! with false blocks and 21 false answer-guard triggers that no review had
//! shown. This module makes that sweep a check THOR runs itself: at every
//! evaluation start, in `doctor`, at write time and as `serve sweep`.
//!
//! WHAT IT REPORTS, per rule: it would refuse K of N real calls; R of those
//! ran fine. "Ran fine" is evidence, never a verdict - two heuristics, both
//! read from the corpus:
//! - LET THROUGH: THOR's hook did not refuse the call, it ran and succeeded,
//!   it was made after the rule last changed (plus `GRACE_SECS`), and in a
//!   session in which a hook was alive. A rule that would refuse it NOW, though
//!   it stood when the call ran, is wrong about it or about the hook.
//! - RAN UNCHANGED: THOR's hook refused the call under this rule, and the very
//!   same call (tool, folder, input) was later made again, was not refused, and
//!   ran. Something got past the rule: it was weakened, approved or walked
//!   around.
//!   A rule bound to the owner's go (`owner-approval`) is never flagged by
//!   either: it is meant to let a call through once he said so.
//!   The rest of the K are calls the rule really refused (or would refuse) and
//!   nobody has said were fine; they are in `serve sweep`, not in the nag.
//!
//! WHAT IT KEEPS (`sweep-state.json`, beside the store): per distinct call
//! that some rule would refuse, the rules and its latest occurrences; per rule
//! the fingerprint it was last swept as; how far into the corpus it got.
//! INCREMENTAL: a run replays only the corpus rows written since the last run
//! (against the whole store, exactly as the hook sees it); a rule that is new
//! or whose text, check, bindings, scope or severity changed is replayed over
//! the rows it can reach (`needles`, a necessary condition read off the raw
//! line) and the calls it had refused. A new build of THOR (`BUILD_ID`) or
//! seven days since the last full run starts over, because the engine or a
//! project's registration may have changed what a rule refuses.
//! TIME-BOXED: a run stops at its budget and the state says where it stopped;
//! the next run - an evaluation, doctor, `serve sweep` - carries on from there.
//!
//! KNOWN LIMIT: the command arm of the hook names the FIRST rule that refuses
//! a call, so a rule hidden behind another on the same call shows up when the
//! first is fixed (a `requires` arm names them all).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thor_core::event_store::{EventKind, EventStore};

use crate::corpus::{self, CallRow, ReplyRow};
use crate::guard_verdict::{self, Live};
use model::item::{Binding, Check, Item, TargetKind};

mod state;
mod rows;
mod calls;
mod replies;
mod report;
pub use state::*;
pub use rows::*;
pub use calls::*;
pub use replies::*;
pub use report::*;
