//! The health check: one plain-language line per component, no jargon, no
//! silent gaps. Every reader here degrades to an honest "not configured" or
//! "unreachable" line instead of an error that stops the other lines from
//! printing - a health check that dies on the first broken thing is worse
//! than no health check.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thor_core::auditor::{verify_chain_integrity, DifferentialAuditor};
use thor_core::event_store::{Event, EventStore};

mod backup_ship;
mod checkouts;
mod crowding;
mod decay;
mod evaluations;
mod gate;
mod hook_failures;
mod ignored_rules;
mod judgement;
mod maintenance_lines;
mod note_hygiene;
mod pinned;
mod program_versions;
mod projects;
mod proof;
mod report;
mod store_read;
mod summary;
mod teeth;

pub use backup_ship::*;
pub use checkouts::*;
pub use crowding::*;
pub use decay::*;
pub use evaluations::*;
pub use gate::*;
pub use hook_failures::*;
pub use ignored_rules::*;
pub use judgement::*;
pub use maintenance_lines::*;
pub use note_hygiene::*;
pub use pinned::*;
pub use program_versions::*;
pub use projects::*;
pub use proof::*;
pub use report::*;
pub use store_read::*;
pub use summary::*;
pub use teeth::*;

#[cfg(test)]
mod tests;
