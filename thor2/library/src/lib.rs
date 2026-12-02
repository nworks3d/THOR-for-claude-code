//! THE SECOND LANE: a library of everyday knowledge - recipes, books read, a
//! training log, expenses - kept fully apart from the code lane.
//!
//! Not a scope, not a project, not an item kind, not a field on an item. Every
//! one of those puts the everyday facts and the code facts in one list, and a
//! shared list is a list they compete in. This crate cannot reach the event
//! store at all (see Cargo.toml: it depends on nothing from that side), so the
//! guard, the four slots and the global rules are not merely unaffected - they
//! are unreachable from here.
//!
//! See `PLAN-BIBLIOTHEEK.md` for the measured failures each rule below comes
//! from. In short:
//!
//! - Nothing is optional that must be filled in, because an optional field
//!   nobody fills stays empty (1362 items on the code side prove it).
//! - Nothing is a reminder that could be a refusal, because a reminder was
//!   measured not to change behaviour and a gate was.
//! - Nothing that shows less than everything stays quiet about it, because a
//!   silent cap reads as "that is all there is".
//! - A search that finds nothing answers with a list to read, never with
//!   "nothing" - the words a person asks with are not the words they wrote.

mod time;

use rusqlite::Connection;

/// The ceiling on the number of shelves.
///
/// THE CROWDING THIS PREVENTS. On the code side, more facts than slots meant
/// the best-ranked won and the rest vanished silently; the repair took days.
/// A library sprawls the same way, one reasonable-looking new shelf at a time,
/// and the cheapest moment to stop it is before the first one exists. At the
/// ceiling something must be merged - which is a decision, made once, out
/// loud, instead of a drift nobody notices.
pub const MAX_SHELVES: usize = 20;

/// Past this, a shelf listing stops being something you can read at a glance,
/// so the librarian says the shelf needs labels. It never splits one by
/// itself: more shelves is the failure this design exists to avoid.
pub const FAT_SHELF: usize = 200;

/// How alike two titles on one shelf may be before the second is refused.
/// Token overlap, so word order and punctuation do not matter.
const DUPLICATE_AT: f32 = 0.7;

/// The shortest prefix the third search step will match on. Three would make
/// "rib" reach half the kitchen; four keeps "ribb" reaching "ribben" and
/// "ribbetjes" without dragging in everything that merely starts the same.
const PREFIX_LEN: usize = 4;

/// The longest a title may be. It is the whole index line, and an index you
/// scroll sideways is not an index. Measured on the owner's own library: the
/// longest real title is 97 characters, so this refuses a paragraph without
/// touching anything he already has.
const TITLE_AT_MOST: usize = 160;

mod entries;
mod health;
mod render;
mod search;
mod shelves;
mod transfer;
mod types;

pub use render::*;
use search::*;
pub use types::*;

pub struct Library {
    conn: Connection,
}

#[cfg(test)]
mod tests;
