//! The write gate: refuses a declaration that cannot be honoured, with a
//! reason and with what to do instead. Never silent (R5 of the workspace
//! design note: write and declare is the failure policy that must never be
//! quiet). Every refusal ground below has a test named after the defect it
//! prevents; a refusal ground with no test does not exist.
//!
//! Alongside the refusal grounds, this module also produces `Warning`s - a
//! smell worth a second look, never a reason to stop a write. See
//! `Warning`'s own doc comment for the line it draws between the two, and the
//! section banner above `Warning` in `gate/warnings.rs` for both classes it
//! currently covers.
//!
//! The grounds live in one file each, by responsibility: `refusal` (the
//! `Refusal` type), `target_binding` and `check_shape` (the shape of a
//! binding and of a check), `source_refs` and `teeth_text` (what a text says
//! about files, lines and its own teeth), `shape`, `declare` (the grounds of a
//! new item), `revise`, `weakening` and `opposition` (the grounds of a
//! correction), `machine_section` (the evaluation report's own block),
//! `build_check` (the flat arguments of a check), `warnings`, `naming` (a
//! check names its literals) and `candidates` (the literals a text offers).

use crate::anchor_shape::{self, UnmatchableAnchor};
use crate::item::{severity_rank, Binding, Check, Item, Kind, Severity, TargetKind, MAX_ITEMS};
use crate::normalize::{last_segment, normalize_target};
use intent::Action;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::path::Path;

mod build_check;
mod candidates;
mod check_shape;
mod declare;
mod machine_section;
mod naming;
mod opposition;
mod refusal;
mod revise;
mod shape;
mod source_refs;
mod target_binding;
mod teeth_text;
mod warnings;
mod weakening;

#[cfg(test)]
mod tests;

pub use build_check::*;
pub use candidates::*;
pub use check_shape::*;
pub use declare::*;
pub use machine_section::*;
pub use naming::*;
pub use opposition::*;
pub use refusal::*;
pub use revise::*;
use shape::*;
pub use source_refs::*;
pub use target_binding::*;
pub use teeth_text::*;
pub use warnings::*;
pub use weakening::*;
