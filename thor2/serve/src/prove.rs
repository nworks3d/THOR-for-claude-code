//! Does this rule's check actually refuse anything? Answered by trying it, not by reading it.
//!
//! A rule counts as armed only when its check has been tried against a write it claims to stop.
//! A check shaped wrong (a forbidden literal on a binding the guard's command arm never reads, a
//! literal with a typo in it) would otherwise sit in the store looking like protection, be counted
//! as protection by `doctor`, and refuse nothing for the rest of its life: cover you believe in.
//! So a claim has to survive being tried: the forbidden fragment goes literally into a command or
//! into file content and is handed to the same guard arms the hook uses.
//!
//! WHAT THAT DOES AND DOES NOT SHOW. The attempt is BUILT from the literal, so the literal is
//! always present in it by construction. That makes this a proof of REACH - the check is wired so
//! that a real command carrying this fragment would be refused - and never a proof that the
//! fragment is the right one. A literal with a typo in it is wired perfectly and guards nothing,
//! and no machine here can tell: only the person who knows the real command can.
//!
//! WHICH CHECK KINDS ARE TRIED: `Forbidden`, `Absent` and `AbsentAll` (`test_anchored`), and
//! `Requires` (its reach is always a `Command` binding: `model::gate` forces this at write time).
//! `PathExists` and `Contains` stay unproven here on purpose: neither is a REFUSING check in this
//! project's vocabulary (see `teeth_box` below). `Contains` only protects a line already there
//! from disappearing, and `PathExists` blocks nothing on its own (see
//! `absent_guard::location_anchor` for what turns it into a block).
//!
//! `teeth_box` (below `prove`/`Proof`) is the write-time POLICY: whether a fact even OWES a proof,
//! and which of the two boxes, "proven guard" or "informing", it falls into once tried.
//! `prove`/`Proof` are the mechanism; `teeth_box`/`TeethBox` are the decision built on top of it.
//! See `TeethBox` for the boxes and `model::store::TEETH_TAG_PREFIX` for how the decision becomes a
//! label nothing but this tool writes (the caller, `mcp::remember`/`mcp::revise`, appends it).
//!
//! TWO SIDES. Reach alone is almost free: the synthesised payload carries the literal, so once any
//! reach exists the guard cannot help but refuse it. A one-sided test can never tell a working
//! guard from a rule that refuses EVERYTHING reaching its anchor, and a rule that refuses
//! legitimate work is the most expensive failure this system has: it teaches people to work around
//! the tool. So `ProvenGuard` needs BOTH sides. The FORBIDDEN form is the anchor carrying one of
//! its own literals (`prove`). The CLEAN form is the identical anchor with NONE of the check's own
//! literals (`prove_clean`), built from the anchor ALONE, never by editing a literal into something
//! that dodges the match. The guard must refuse the forbidden form and let the clean one through.
//! When it refuses BOTH, `TeethBox::RefusesLegitimateUse` says so plainly: never filed as proven,
//! and never filed quietly as informing. The write goes through either way; only the label changes.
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
//! `absent_guard::find_requires_violation`'s doc comment on the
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
// Everything below this section proves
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
// one predicate). For a check that reads a command, the recorded call is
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
