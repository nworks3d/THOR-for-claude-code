//! The Response Guard: the one surface that watches the ASSISTANT, not the
//! store. It reads a rulebook of the owner's standing rules about how a reply
//! should look ("open with a TLDR when the answer is technical", "do not ask
//! me to do what you can do yourself", "no reflexive AI disclaimers") and, on
//! the Stop hook, blocks a reply that breaks one so the model reconsiders
//! before yielding.
//!
//! Why this exists, and the sharpest reason of the whole
//! rebuild (found by the owner). 1.0 ran this guard on a Stop
//! hook. 2.0 was built with three of 1.0's four hook surfaces and this one -
//! the only one that watches the assistant's own behaviour - was left out
//! entirely. So for a full session of building 2.0, replies full of commit
//! hashes and "PASS" went out with no TLDR and nothing corrected them,
//! because the thing that would have was the thing not built. That is exactly
//! the failure class the whole project set out to make impossible - a surface
//! silently doing less than 1.0 - introduced by my own hand, on the surface
//! that guards my hand. It is restored here, byte-for-byte in behaviour: the
//! rulebook is the owner's own, ported unchanged.
//!
//! Matching is dependency-free, case-insensitive substring logic, identical to
//! 1.0's `guard::evaluate` so the same rulebook behaves the same. A rule fires
//! when: the haystack is LONGER than `min_chars`, counted as its reader sees it
//! (`visible_chars`: the address of a markdown link is not read; a floor so a
//! rule about the SHAPE of a long report does not fire on a two-line status note
//! that happens to contain one technical word), AND every `all_of` term is present, AND
//! (`any_of` is empty OR at least one is present), AND no `none_of` term is
//! present (the escape hatch that lets a false-positive twin through).
//!
//! Failure policy: this is the ONE surface allowed to emit a block, but ONLY on
//! a genuine match. Every ERROR is hard fail-open - a missing or malformed
//! rulebook, unreadable stdin, anything - prints nothing and blocks nothing.
//! A guard that watches replies must never itself become the reason a reply
//! cannot be given.

use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod rulebook;
mod turn;
mod matching;
mod opt_in;
mod evidence;
mod reported_speech;
mod language;
mod lists;
mod verdict;

pub use rulebook::*;
pub use turn::*;
pub use matching::*;
pub use opt_in::*;
pub use evidence::*;
pub(crate) use reported_speech::*;
pub use language::*;
pub use lists::*;
pub use verdict::*;

#[cfg(test)]
mod tests;
