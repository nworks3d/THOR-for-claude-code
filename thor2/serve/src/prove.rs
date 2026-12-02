//! Does this rule's check actually refuse anything? Answered by trying it,
//! not by reading it.
//!
//! Why: named by the owner "the gate must
//! not just store something as important - it has to be PROVEN working."
//!
//! Until now a rule counted as armed the moment somebody wrote a check on it.
//! Nothing ever ran that check against a write it claimed to stop, so a check
//! could be shaped wrong - a forbidden literal on a binding the guard's
//! command arm never reads, a literal with a typo in it - and the rule would
//! sit in the store looking like protection, be counted as protection by
//! `doctor`, and refuse nothing for the rest of its life. That is worse than
//! no check at all: it is cover you believe in.
//!
//! So a claim now has to survive being tried: the forbidden fragment goes
//! literally into a command or into file content and is handed to the same
//! guard arms the hook uses.
//!
//! WHAT THAT DOES AND DOES NOT SHOW, because the first version of this file
//! overclaimed and a test caught it. The attempt is BUILT from the literal, so
//! the literal is always present in it by construction. That makes this a
//! proof of REACH - the check is wired so that a real command carrying this
//! fragment would be refused - and never a proof that the fragment is the
//! right one. A literal with a typo in it is wired perfectly and guards
//! nothing, and no machine here can tell: only the person who knows the real
//! command can. Reach is still worth proving, because the shape that fails it
//! is the one that looks strongest and can never fire.
//!
//! SCOPE, WIDENED (the second half of this file's own defect: a
//! heavy fact, or one carrying a check that COULD refuse, being stored with
//! nobody ever having tried it, and the write receipt saying only that it was
//! stored). Four check kinds are now genuinely tried: `Forbidden` (as
//! before), plus `Absent`/`AbsentAll`
//! `test_anchored`) and `Requires` (its own reach is always a `Command`
//! binding - `model::gate`'s own ground 23 forces this at write time, so
//! there is no "neither reach exists" shape for this kind the way there is
//! for `Forbidden`). `PathExists`/`Contains` stay unproven here on purpose:
//! neither is a REFUSING check in this project's own vocabulary (see
//! `teeth_box` below) - `Contains` only ever protects a line already there
//! from disappearing, and `PathExists` blocks nothing on its own at all (see
//! `absent_guard::location_anchor`'s own doc comment for what actually turns
//! IT into a block).
//!
//! `teeth_box` (below `prove`/`Proof`) is the write-time POLICY this file now
//! also carries: whether a fact even OWES a proof, and which of the two
//! boxes, "proven guard" or "informing", it falls into once tried.
//! `prove`/`Proof` stay the mechanism; `teeth_box`/`TeethBox` are the
//! decision built on top of it. See `TeethBox`'s own doc comment for the
//! boxes themselves, and `model::store::TEETH_TAG_PREFIX` for how the
//! decision becomes a label nothing but this tool ever writes - the caller
//! (`mcp::remember`/`mcp::revise`) is what actually appends it; this module
//! only ever decides which one.
//!
//! TWO SIDES, NOT ONE (the same day, continued). Everything
//! above this paragraph proves REACH, and reach alone was measured to be
//! almost free: the synthesised payload is BUILT from the literal, so it
//! always carries it, and once any reach exists at all the guard cannot help
//! but refuse it. A one-sided test built this way can never tell a working
//! guard apart from a rule that refuses EVERYTHING reaching its own anchor,
//! forbidden literal or not - and a rule that refuses legitimate work is the
//! most expensive failure this system has: it teaches people to work around
//! the tool, and that does not come back.
//!
//! So `ProvenGuard` now needs BOTH sides to hold. The FORBIDDEN form is what
//! this file already built: the anchor carrying one of its own literals - see
//! `prove`. The CLEAN form is new: the identical anchor, with NONE of the
//! check's own literals anywhere in it - see `prove_clean`, built from the
//! anchor ALONE, never by editing a literal into something that happens to
//! dodge the match (editing the literal would prove the edit, not the rule).
//! The guard must refuse the forbidden form and let the clean one through;
//! only then is the fact a proven guard. When it refuses BOTH,
//! `TeethBox::RefusesLegitimateUse` says so plainly - never filed as proven,
//! and never filed quietly as informing either, because silence there is
//! exactly the failure this paragraph opened with. The write still goes
//! through either way: only the label changes, exactly as before.
//!
//! THE COLLAPSED CASE. A fact carrying a refusing-kind check can have an
//! anchor that already CONTAINS one of that same check's own literals - an
//! anchor "git push --force" whose own literal is "--force", for example,
//! or an anchor that simply IS the literal. For those there is no
//! literal-free form of the anchor left to build at all, so the two-sided
//! test cannot run -
//! `collapsed_literal` catches this BEFORE any payload is built or any guard
//! is called, and the fact is filed as `TeethBox::AnchorCollapsed`, never
//! dressed up as proven. This is a structural fact about the anchor, not a
//! probe result: it is exactly as indistinguishable from an over-blocking
//! rule as `RefusesLegitimateUse` is, it just gets there without running
//! anything.
//!
//! WHAT STAYS ONE-SIDED, AND WHY NEITHER IS A GAP. `Requires` INVERTS which
//! side is the bad one: the forbidden form is the trigger with NONE of
//! `required` present (the thing forgotten), the clean form is the trigger
//! WITH one of `required` present (the thing satisfied) - see
//! `prove_requires_clean`. Its own trigger/anchor text is never scanned for
//! `required` literals (only the call's own flattened INPUT is - see
//! `absent_guard::find_requires_violation`'s own doc comment on the
//! requirement side), so the two sides are always built from independent
//! text and `Requires` can never collapse. An `Always`-bound `Forbidden`
//! check has no anchor at all to collapse either - see `absent_guard`'s own
//! doc comment ("a rule forbidding a character names nothing outside
//! itself"); its clean form is simply empty content, which cannot carry a
//! non-empty literal by construction.

use crate::teeth;
use model::item::{Binding, Check, Item, Severity, TargetKind};
use serde_json::json;
use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};

// ------------------------------------------------------------- against reality
//
// Why: Everything below this section proves
// REACH: an attempt is built out of the rule's own anchor and its own
// literal, and handed to the guard. That can never tell a real tooth from an
// invented one. Measured on a copy of a real store: a rule about
// repartitioning a disk was given the forbidden literal "zqxj-never-typed"
// - a string no command will ever carry - and came back a proven guard,
// because the attempt built from that literal carried it by construction.
// The doctor's count of proven guards rose by four that way without a single
// real tooth being added.
//
// So a guard is PROVEN only against something the rule's author did not
// write for the purpose: a REAL REFUSAL - the real hook refused a real call
// under this check, in a Claude Code session whose own transcript holds that
// very call and the block it left (`serve::attest::is_field_refusal`, the
// one predicate, K6). For a check that reads a command, the recorded call is
// tried again against the check as it stands now, so a refusal earned by an
// older literal never vouches for a newer one. For a check on a file, whose
// written content the log does not keep, the refusal only counts when it
// came after the current check was set.
//
// A SERVED CALL NEVER PROVES ANYTHING. A call a rule was
// served on does not count, even when the current check would refuse it. A
// hand-fed payload makes served events as easily as a real session does, so
// that door is closed: only an attested refusal is evidence.
//
// A check that reaches correctly both ways but has never met a real refusal
// is `TeethBox::Wired`: honest about being wired, and never counted as
// proven.

mod reality;
mod proof;
mod teeth_box;
pub use reality::*;
pub use proof::*;
pub use teeth_box::*;

#[cfg(test)]
mod tests;
