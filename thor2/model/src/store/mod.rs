//! The write port into `core`: an item is stored as canonical JSON in the
//! body of an event, and nothing here ever composes or parses a prose
//! footer (see `FINDINGS-1.0.md` F1; `model/tests/no_footer_calls.rs`
//! enforces this by grepping this crate's own source).
//!
//! Two failure policies, as the workspace design note requires. This module is the "write and
//! declare" side: a refusal or an error reaches the caller, and a gate that cannot read the log
//! refuses (`all_live_items` returns the error). The few read-only listings that decide no write
//! (`live_items_for_listing`) show nothing for a log they cannot read.

use crate::gate::{self, Refusal};
use crate::item::{Binding, Check, Item, Kind, Severity};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use thor_core::cas::compute_head_sets;
use thor_core::event_store::{Event, EventKind, EventStore};

mod actors;
mod attest;
mod capacity;
mod declare;
mod disputes;
mod duplicates;
mod evaluation;
mod false_blocks;
mod filing;
mod filing_report;
mod frozen;
mod frozen_writes;
mod judgement;
mod machine_facts;
mod machine_section;
mod open_points;
mod order;
mod pins;
mod places;
mod retract;
mod revise;
mod roots;
mod settlement;
mod tags;
mod teeth_batch;
mod trial;
mod validation;
#[cfg(test)]
mod tests;

pub use actors::*;
pub use attest::*;
pub use capacity::*;
pub use declare::*;
pub use disputes::*;
pub use duplicates::*;
pub use evaluation::*;
pub use false_blocks::*;
pub use filing::*;
pub use filing_report::*;
pub use frozen::*;
pub use frozen_writes::*;
pub use judgement::*;
pub use machine_facts::*;
pub use machine_section::*;
pub use open_points::*;
pub use order::*;
pub use pins::*;
pub use places::*;
pub use retract::*;
pub use revise::*;
pub use roots::*;
pub use settlement::*;
pub use tags::*;
pub use teeth_batch::*;
pub use trial::*;
pub use validation::*;
