//! The query side of "was this item ever marked useful" - a plain fold over
//! `ItemMarkedUseful` events in the log, the same shape `serving::serving_stats`
//! already uses for `ItemServed`. Existence only: decay
//! (`crate::decay::DecayContext`) only ever asks "ever, yes or no", never "how
//! many times" - a mark is a permanent, one-way cancellation of decay for that
//! item, not a score.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};

mod marks;
mod judgement_debt;
mod eval_cadence;
mod eval_clock;
mod session_work;
mod eval_state;

pub use marks::*;
pub use judgement_debt::*;
pub use eval_cadence::*;
pub use eval_clock::*;
pub use session_work::*;
pub use eval_state::*;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod assistant_delivery_actor_tests;

/// D9: only a verdict whose call a Stop verified as an attested
/// THOR call clears judgement debt.
#[cfg(test)]
mod attested_verdict_tests;

#[cfg(test)]
mod judgement_debt_counting_tests;

#[cfg(test)]
mod days_ago_words_tests;

#[cfg(test)]
mod classify_hook_event_tests;

#[cfg(test)]
mod eval_debt_predicate_tests;

/// `accrue_session_work`/`session_work_reset_needed` (the pure gap/pause/
/// reset rule) and `record_hook_event`/`most_recently_active_session` (its
/// I/O wrapper and doctor's own cold read) - see `usefulness`'s own
/// "evaluation debt" section, fifth rewrite, for the whole story.
#[cfg(test)]
mod session_work_tests;

#[cfg(test)]
mod eval_debt_state_tests;

#[cfg(test)]
mod clock_tests;
