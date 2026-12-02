//! "Which project is this folder in", and "can a project's registered working
//! copy be used right now" - resolved from the filesystem alone, in exactly one
//! place. `serve::project` re-exports every name here, so each caller keeps the
//! path it always used.
//!
//! WHY THIS LIVES IN `model`. A rule's
//! settlement (`store::settlement`) is read by the evaluation-filing gate,
//! which runs inside `store`'s own write path, and by the Stop hook and doctor
//! in the crates above it. A file-check rule is settled while its project has
//! no usable working copy (`read_time_blocker`), and that judgement has to be
//! the SAME one the retest makes (`registered_checkout`) - or the filing gate
//! would demand a retest whose answer is "blocked", which nothing the agent
//! runs can settle. One judge, reachable from all of them, means it lives
//! here, below both.
//!
//! Resolution order, cheapest and most explicit first:
//! 1. A marker file (see [`MARKER_FILE_NAMES`]) directly in the starting
//!    directory - its first non-blank line, trimmed, IS the project key.
//! 2. Otherwise the repository this directory belongs to, found by walking up
//!    to the nearest `.git`. A linked worktree carries a `.git` FILE pointing
//!    at its main repository, and resolution follows it: a worktree is a
//!    place you work, never a project of its own (see [`git_root`]).
//! 3. That repository's own marker file, if it has one.
//! 4. Otherwise that repository directory's basename.
//! 5. Otherwise, no project: the caller falls back to the global layer only.
//!
//! Every step degrades to `None` on anything unreadable (a missing directory,
//! a permission error) rather than erroring - this is a READ used by an
//! injection surface (session start), so it must never block and never speak
//! on failure (R5).
//!
//! `serve/tests/single_project_resolution.rs` greps the whole workspace for a
//! second definition of the resolution function and fails if one appears.

use std::path::{Path, PathBuf};
use thor_core::event_store::EventStore;

use crate::item::{Binding, Check, Item};
use crate::store::Blocker;

mod file_places;
mod git_read;
mod project;
mod roots;

#[cfg(test)]
mod tests;

pub use file_places::*;
pub use git_read::*;
pub use project::*;
pub use roots::*;
