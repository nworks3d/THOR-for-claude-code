//! Lane C - the capture guard (SPEC-ENFORCEMENT.md section 2): a durable
//! decision stated by the owner cannot end the turn unrecorded.
//!
//! NEVER for a subagent (correction, `serve/src/bin/serve/payload.rs`'s
//! `payload_is_from_a_subagent`): C1/C2/C3 all sit on hook surfaces
//! (`UserPromptSubmit`/`Stop`/`PreToolUse`) that DO fire inside a Task-tool
//! subagent. A subagent's own task prompt is written by an orchestrating
//! agent, not the owner, and is routinely full of the very words ("always",
//! "never", "from now on") this guard watches for - flagging it would
//! deadlock the subagent's own Stop on a "decision" the owner never made.
//! The gate lives in `serve.rs`, not here: this module's pure functions have
//! no notion of "subagent" at all, by design (they are payload-shape-free).
//!
//! Three moments, one mechanism:
//!
//! - C1 (UserPromptSubmit) - cheap and dumb about BLOCKING, deliberately:
//!   `flag_marker_text` records the raw prompt text and the store's current
//!   max event seq (`seq_at_flag`) for this session, unconditionally, for
//!   every non-empty prompt. No judge call happens here - a model call takes
//!   seconds, and paying that in front of every single prompt, before the
//!   model has even started answering, is far worse than paying it once at
//!   the end while the owner reads the reply (see `judge`'s own doc comment
//!   and `JUDGE-TRANSPORT.md`). C1 DOES still run the cheap, free,
//!   deterministic rulebook match (`decide_capture`) and stores its result
//!   as `Marker::provisional_tier` - available immediately, before Stop has
//!   judged anything, for C3 to warn on (never to block on - see C3 below
//!   and `sink_verdict`'s own doc comment for exactly why).
//! - C2 (Stop) - the AUTHORITATIVE classification happens HERE, once, at
//!   turn end. The caller (`serve/src/bin/serve/capture_hooks.rs`'s `capture_stop_check`)
//!   reads the marker, checks whether the debt is already paid (`debt_paid`,
//!   unchanged from before - a later `fact_created`/`fact_revised` event
//!   proves it), and ONLY if unpaid asks the judge (`judge::run_judge`) what
//!   this prompt was. `decide_stop` below is the pure decision: a paid debt
//!   is always Allow, whatever the judge said; otherwise a `Block` verdict
//!   blocks turn end exactly once (`block_reason`, naming the judge's own
//!   citation), and a `Warn` verdict (or no verdict at all) never blocks.
//!   The judge is measured (`AB-JUDGE-VS-RULEBOOK.md`) at
//!   100%/0% (catch/false-block) against the rulebook's 55%/11.4% on the
//!   SAME frozen hold-out - so the judge decides here, not the rulebook.
//! - The rulebook (`decide_capture`, `parse_rulebook`, unchanged matching
//!   logic) feeds TWO places, and may BLOCK turn end in NEITHER of them: as
//!   C1's `provisional_tier` above, and as C2's FALLBACK
//!   (`fallback_decision`), used exclusively when the judge is unreachable
//!   (no config, the command fails to spawn, it times out, or its answer
//!   does not parse). Both are capped to `Tier::Warn` NO MATTER WHAT TIER THE
//!   RULEBOOK RULE ITSELF CARRIES: the measured 11.4% false-block rate rules
//!   out ever blocking turn end - or a tool call - on the rulebook alone.
//!   This is the fail-open doctrine already in force for every other error
//!   path here, made explicit for the rulebook specifically.
//! - C3 (PreToolUse) - `sink_verdict` decides what happens to a Write/Edit
//!   at a known mirror sink (CLAUDE.md, BRAND.md, AGENTS.md, or a
//!   `decisions/` path segment), to fire WITHIN the same
//!   turn the decision was stated, not only after that turn's Stop: a
//!   `Some(Tier::Block)` `provisional_tier` (C1's cheap rulebook match, often
//!   available before Stop has even run) may only ever WARN - a visible,
//!   non-blocking nudge - never block, since the rulebook's own 11.4%
//!   false-block rate must never reach a real block through this path
//!   either. A REAL block requires the Stop-decided `tier` to be
//!   `Some(Tier::Block)` AND to have come from an actual judge verdict
//!   (`rule_id == JUDGE_RULE_ID`) - which, by construction, is the only way
//!   `tier` can ever BE `Some(Block)` at all (the Stop-time fallback can only
//!   ever produce `Warn`), so the `rule_id` check is a second line of
//!   defense, not the only one.
//!
//! A THIRD mode, added because the judge transport's own measured cost (9-16s
//! and roughly 3 cents per call on this machine, JUDGE-TRANSPORT.md's own
//! successor note - see OPTION4-IMPLEMENTATION.md) rules it out as an
//! always-on default: `CaptureMode::SelfAdjudicate`. No judge, no fallback
//! ladder - the assistant already in the loop judges itself, once, at Stop
//! (`decide_self_adjudicate`, `SELF_ADJUDICATE_MESSAGE`). Which of the three
//! modes (`Judge`/`SelfAdjudicate`/`Off`) is live is resolved by
//! `resolve_capture_mode` below, pure and explicit - never inferred silently
//! deep in a call chain. See OPTION4-IMPLEMENTATION.md for the full design
//! and how to switch modes.
//!
//! REUSES `respond::evaluate`/`respond::haystack` for the fallback matcher's
//! actual AND/OR/NOT/min_chars matching (SPEC-ENFORCEMENT.md section 0: "the
//! capture guard REUSES this matcher... it does not get a matcher of its
//! own") - see `rule_fires` below for how a `CaptureRule` is fed through it
//! without a second copy of that logic.
//!
//! Failure policy, identical to `respond`, `judge`, and B3
//! (SPEC-ENFORCEMENT.md 1.1): every error - unreadable/malformed rulebook,
//! unreadable/malformed marker file, a store that will not open or will not
//! read, an unreachable judge - is ALLOW or, at most, WARN, never BLOCK on
//! anything but a genuine, unpaid, judge-decided `Tier::Block`. Every
//! function below that can fail returns `None`/`false`/an unchanged
//! value on any such error, never panics, and the hook wiring
//! (`serve/src/bin/serve.rs`) never lets a write here block or slow a
//! prompt beyond the one configured judge timeout, enforced by `judge`
//! itself, never by this module.

use crate::judge::JudgeVerdict;
use crate::respond;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use thor_core::event_store::EventKind;

mod mode;
mod rulebook;
mod marker;
mod stop;
pub use mode::*;
pub use rulebook::*;
pub use marker::*;
pub use stop::*;

#[cfg(test)]
mod tests;
