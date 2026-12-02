//! Surface 4: OPZOEKEN (explicit lookup). NOT an injection channel: this is
//! never called on a session start, a moment of action, or a prompt - only
//! on an explicit search/key request. Two consequences follow directly from
//! that, per CONTRACT.md:
//!
//! - **No project scope-default.** Every live item, from every project,
//!   participates - unlike `session_start`, which deliberately DOES scope by
//!   project. There is no "current project" concept here at all.
//! - **Archive kinds participate.** `Report` and `Chunk` are "archive exactly
//!   like Report" (see `model::item::Kind`'s own doc comment: "found only by
//!   searching, never served at a gate" / "fully searchable") - `search`
//!   below does NOT filter on `Kind::can_fire()` the way every injection
//!   surface does; that gate belongs to the moment/prompt/session-start
//!   doors, not this one.
//!
//! `Lookup` is the one kind excluded from `search`: per its own doc comment
//! it "is served only on an explicit request for its key" - a different
//! door, `by_key` (in `lookup/by_key.rs`), never found by scanning text.

use crate::live::live_items;
use model::item::{Item, Kind};
use std::str::FromStr;
#[cfg(feature = "semantic")]
use std::collections::{HashMap, HashSet};
use std::path::Path;
use thor_core::event_store::EventStore;

mod search;
mod literal;
mod catalog;
mod filters;
mod by_key;
#[cfg(feature = "semantic")]
mod ranking;
mod meaning;
mod explain;
mod code_lookup;

pub use search::*;
pub use literal::*;
pub use catalog::*;
pub use filters::*;
pub use by_key::*;
#[cfg(feature = "semantic")]
pub use ranking::*;
pub use meaning::*;
pub use explain::*;
pub use code_lookup::*;

#[cfg(test)]
mod repo_relative_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod code_search_tests;

/// The shared ranking core (A1 cosine reorder; BM25 fusion
/// Tested directly against synthetic vectors/texts - no
/// store, no ONNX embedder needed, since `rank_literal_and_extras` takes
/// plain ids, a vector map and a text map. This is the ONE ranking
/// implementation both `search_best_effort_cached` (below) and the
/// `recall_native`/`identifier_battery_eval` eval harnesses call, so a test
/// here covers both.
///
/// Most tests below pass `query = ""` and an empty `texts` map: an empty
/// query tokenizes to zero terms, so `bm_norm` is 0.0 for every candidate
/// regardless of `texts` (see `bm25_raw_scores`/`bm25_min_max_normalize`) -
/// the fused score collapses to `BM25_LAMBDA * max(cos, 0)`, a positive
/// scaling of cosine alone, so these tests still isolate the cosine-only
/// half of the ranking exactly as they did before BM25 fusion shipped. The
/// BM25-specific tests at the end pass a real query and real texts.
#[cfg(all(test, feature = "semantic"))]
mod rank_literal_and_extras_tests;

/// `search_best_effort`'s own fallback/guard paths - deliberately never
/// loading the real ONNX model (both scenarios below return before
/// `embed::Embedder::load` is ever called), so these stay fast and
/// hermetic, unlike the real-data run CONTRACT's own gate calls for.
#[cfg(all(test, feature = "semantic"))]
mod semantic_search_tests;
