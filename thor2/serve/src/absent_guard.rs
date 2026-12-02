//! The Absent-check guard: turns a fact's machine-runnable `Check::Absent`
//! (and its set form, `Check::AbsentAll` - see `model::item::Check`,
//! `model::check::run`) from something merely rendered as context into an
//! actual stop, for a `Write` or `Edit` tool call whose target file carries
//! one.
//!
//! This module carries a SECOND, independent prohibition too: a LOCATION
//! guard (`find_location_violation`), for a live Rule/Orientation that names
//! a path or directory as somewhere nothing may ever be written, whatever
//! the content - see this file's own "location" section below for the
//! three-condition rule that makes an item count as one. The two
//! prohibitions never share matching logic (see the "Matching" paragraph
//! below for why), but they DO share one thing on purpose: the marker file
//! (see the "At most one block" paragraph below), and the caller's own
//! ordering, which prefers a location block over a content one whenever
//! both would fire - see `serve::guard_verdict::file_write`.
//!
//! Governing doctrine the CONTENT guard exists to prove:
//! - Only a rule that carries a runnable check may block. Prose alone (a
//!   `falsifier`, an item with no `check` at all) never blocks anything
//!   here, and neither does a check of the `PathExists`/`Contains` form -
//!   see `first_violation`'s, `first_dir_violation`'s and
//!   `first_command_violation`'s own filters, which all go through the
//!   shared `absent_literals` helper and so consider
//!   `Check::Absent` and its set form `Check::AbsentAll` only, ignoring
//!   every other rule entirely (a `PathExists` check is exactly what the
//!   SEPARATE location guard below requires instead - see
//!   `location_anchor`). `AbsentAll` blocks as soon as ANY one of its
//!   literals is present - see `absent_literals`'s own doc comment for how
//!   the two forms share one loop instead of `AbsentAll` getting a second,
//!   parallel implementation.
//! - A rule may only block if its currency is provable AT THAT INSTANT: the
//!   check's own anchored path must resolve on disk right now
//!   (`anchor_is_current`), or there is no block, no warning, nothing. The
//!   location guard, and this guard's own `Dir`-anchored half
//!   (`first_dir_violation`), reuse this SAME helper for their own currency
//!   proof - never a second one.
//! - Any error, anywhere, is silence: an unreadable marker file, a store
//!   read failure, a payload missing the field this guard needs, a check
//!   whose path escapes its root - every one of these allows, never blocks
//!   and never warns. This guard never emits a permission decision of
//!   "allow" either - only a real block, or nothing at all, mirroring every
//!   other guard's own decision shape in this crate (see `capture`'s own
//!   doc comment). The location guard follows the identical stance: no
//!   matching anchor, a stale one, or an unresolvable root all fall through
//!   to "nothing to say", never a block.
//! - The noise-retirement doctrine in `serve/src/decay.rs` never reaches any
//!   of this. An item twice called noise since anyone last called it useful
//!   stops reaching the three INJECTION surfaces only (session start, the
//!   per-prompt/per-action render, their `why`/`check` previews) - see that
//!   file's own doc comment, and the one it carries on
//!   the single function every injection surface calls, for why this guard
//!   is deliberately not a fourth one. Investigated the same day against
//!   another memory server's own rule ("an agent cannot write its own
//!   success story"): `mark::record_noise` is callable by the very agent a
//!   block just refused, so if this file's own candidate pools were ever
//!   taken AFTER that retirement, two such noise verdicts plus the write a
//!   rule exists to stop would have been enough to get it through. They are
//!   not - every pool here comes straight off `live::candidates_for`/
//!   `live::live_items`/`live::always_candidates`, and `serve/tests/
//!   decay_is_decided_in_exactly_one_place.rs`'s own `the_write_guard_
//!   never_applies_decay_to_its_candidate_pool` fails the build the day this
//!   file's source ever names that retirement machinery at all. See
//!   `serve/tests/decay_never_disarms_the_write_guard.rs` for the end-to-end
//!   proof through the real compiled binary.
//!
//! Governing doctrine the LOCATION guard exists to prove (see
//! `location_anchor`'s own doc comment for the full three-condition rule):
//! a `Check::PathExists` is what proves the item is still CURRENT - the
//! protected path really is still there - and `severity: Irreversible` is
//! what turns that into an actual PROHIBITION rather than a mere
//! description. Neither one alone is enough: without the check, severity
//! alone would block on a claim nobody ever re-verified; without the
//! severity requirement, every ordinary rule that happens to describe a
//! file or directory that still exists (a `PathExists` check proves nothing
//! more than that) would block all editing of it, which is absurd - it
//! would make `PathExists` radioactive for every rule not meant to be a
//! hard stop. A third tie, easy to miss: the check's own path must name the
//! EXACT SAME location as the item's own anchor, or a currency proof for
//! one path could stand in for a block on an entirely different one.
//!
//! Matching for the CONTENT guard splits in two, by anchor shape, because
//! `rank::select` structurally cannot serve a `Dir`-bound item at all: its
//! own `target_matches` requires the input's target KIND to equal the
//! item's (`rank::target_matches`), and the file being touched is only ever
//! offered to that path as a `Path` target (`ServeInput::add_file` - the
//! ONLY place `serve/src/bin/serve.rs` adds a `Dir` target at all is the
//! SEPARATE `location_input` built for the location guard below). So a
//! `Dir` binding is filtered out long before `find_violation` ever sees it,
//! regardless of any path logic in this file - this is what
//! `find_dir_content_violation` exists to close.
//!
//! A `Path`-anchored rule (`find_violation`) reuses the EXISTING surface,
//! never a second definition: the caller (`serve/src/bin/serve.rs`) finds
//! the live items anchored to the file being touched exactly the way
//! surface 2 already does (`live::candidates_for` + `rank::select`), and
//! hands the ranked result to `find_violation` here - this half of the
//! module never re-derives which items apply to a file, only what to do
//! once it already knows.
//!
//! A `Dir`-anchored rule (`find_dir_content_violation`) instead takes the
//! SAME approach the location guard already does (see the "Matching for the
//! LOCATION guard" paragraph below): its own `Path`+`Dir`-kind-narrowed
//! candidate pool, fetched via `live::candidates_for` exactly like the
//! location guard's own - in practice the SAME pool a caller already holds
//! as `location_candidates` for that guard, never a second store read - and
//! `path_is_or_contains`, the SAME function `find_location_violation` itself
//! uses, never a second containment implementation, to decide whether the
//! file being touched sits inside the directory a rule names. The two
//! content functions never overlap and neither changes the other: this
//! file's own `dir_binding` only ever extracts a `Dir` binding, so a
//! `Path`-anchored item is invisible to `find_dir_content_violation`
//! exactly as an `Always`- or `Moment`-bound one would be, and
//! `find_violation` itself is untouched by any of this - a `Path`-anchored
//! rule still matches exactly as it did before this half of the module
//! existed.
//!
//! A THIRD shape reaches `find_dir_content_violation` too, never to be
//! confused with the `Dir`-bound rule just above: `Absent`/`AbsentAll`'s own
//! check_path may now itself name a directory (see `model::item::
//! Check::Absent`'s own doc comment on the two shapes one path can carry).
//! `first_check_path_dir_violation` decides that one, and DELIBERATELY the
//! opposite way `first_dir_violation` does: NEVER recursive, only a DIRECT
//! child of the named directory - see `file_is_direct_child_of`'s own doc
//! comment for why a recursive read here would be the exact false block a
//! path-less `Forbidden` check would have caused, one level down instead of
//! sideways. `Check::Contains`'s own "text that must remain" guard
//! (`find_missing_required` below) gets the identical directory shape, with
//! its own identity split spelled out in that function's doc comment.
//!
//! The LOCATION guard (`find_location_violation`) deliberately does NOT
//! reuse `rank::select`: that function's own `target_matches` is an
//! approximate, human-facing comparison (equal once normalised, OR equal by
//! last path segment - built for "did you mean this file/command"), not a
//! filesystem containment test. Reusing it here would let a `Dir` binding
//! named, say, "src" block a write anywhere under ANY directory named "src"
//! in the whole repository - a false positive with real consequences for a
//! guard whose entire job is an irreversible-severity hard stop. So this
//! half of the module gets its own candidate pool instead (the caller fetches
//! it via `live::candidates_for` with a `Path` AND a `Dir` placeholder
//! target - kind-only narrowing, see `live::candidates_for`'s own doc
//! comment for why the placeholder VALUE never matters) and decides
//! containment itself, via `path_is_or_contains`'s own exact, resolved-path
//! comparison.
//!
//! THE COMMAND guard (`find_command_violation`) is a THIRD anchor shape for
//! the same CONTENT prohibition above - nothing here is new doctrine, only a
//! new place the same two rules ("only a runnable Absent/AbsentAll check
//! blocks", "currency proved at that instant") apply: a live Rule/
//! Orientation bound to a `Command` target, carrying a still-current
//! `Check::Absent`/`Check::AbsentAll`, blocks a Bash-style tool call whose
//! own command string carries one of the check's forbidden literals. This is
//! the owner's own worked example: his typography rule cannot reach a commit
//! MESSAGE any other way, because that text travels inside `git commit -m
//! ...`, never through a file write the other two CONTENT arms could already
//! see.
//!
//! Matching is `serve::shell`'s, never `rank::target_matches` - for the SAME
//! underlying reason the LOCATION guard just above already refuses that
//! function, but a different symptom: `target_matches` decides
//! whole-string-or-last-path-segment equality, built to answer "is this the
//! same file or command AS A WHOLE", and a real, argument-bearing invocation
//! is essentially never equal to a short anchor like "git commit". The call
//! is cut into the simple commands it runs (`shell::segments`: every `;`,
//! `&&`, `|`, newline, loop body, `$(...)`, `sh -c`, `ssh host cmd`, heredoc
//! fed to a shell...), and an anchor REACHES a segment when its words are a
//! WORD PREFIX of that segment, case-insensitively, as typed or with shell
//! syntax taken off the front (`sudo`, `NAME=value`, the program's directory
//! and `.exe`, git's global options): "git commit" reaches `git commit -m ...`
//! and `cd repo && git commit --amend`, never `git push` (second word differs)
//! or `git commit-graph verify` (`commit-graph` is one whole word). A PREFIX of
//! a segment, deliberately, never "anywhere": `echo "remember to git commit
//! later"` runs `echo`, and a prefix is what tells RUNNING a subcommand apart
//! from mentioning it (inside an echo, a comment, a search pattern, a heredoc
//! fed to `cat`). The literal is then looked for in the reached segment's UNIT
//! (its pipeline, the heredoc bodies it feeds, the last `cd` before it, or a
//! whole loop), on token boundaries (`shell::literal_in`): a literal that sits
//! in a LATER, unrelated command of the same line is none of this rule's
//! business, and `--force` never matches inside `--force-with-lease`. See
//! `serve::shell`'s own doc comment for all of it and for what it still cannot
//! see.
//!
//! Currency is UNCHANGED: the check's own path resolves through the exact
//! same `anchor_is_current` every other arm already uses, via the SAME
//! `absent_literals` filter `first_violation`/`first_dir_violation` share -
//! completely independent of the `Command` binding's own value, mirroring
//! `dir_binding`'s own currency independence from its `Dir` binding (see its
//! own doc comment).
//!
//! The once-per-session marker for this arm lives in its OWN sidecar file
//! (`default_command_marker_path`), never the shared (session, file) space
//! below: that space is keyed on the TOUCHED FILE, a stable identity the
//! caller already holds before any matching ever runs. A raw command string
//! has no such identity - two commands that trip the SAME rule rarely share
//! the same text at all (a commit message differs on every retry by design).
//!
//! That observation is not the reason to key this arm on the matched ANCHOR
//! ("git commit") ALONE, and stood aside once per session per anchor. Both
//! halves are gone as. Nothing is suppressed any more: a repeat
//! is refused too, and the key decides only whether the wording says so. Which
//! is exactly why the key can now carry the command's own fingerprint beside
//! the anchor - the objection above was about suppression, and there is none
//! left to get wrong. The anchor is still read off the WINNING candidate after
//! matching, because this guard cannot know its key up front the way the file
//! arm can, which is handed the file path by the caller before any matching
//! runs. The
//! staleness ledger needs no new sidecar, by contrast: `StaleRecord`/
//! `StaleFinding` are already keyed by item id regardless of what "file"
//! happens to name, so `stale_in_command` folds into the SAME
//! `absent-guard-stale.json` sidecar the other two arms already write.
//!
//! At most one block per session per file: the SAME KIND of marker-file
//! mechanism Lane C's capture guard already uses for its own once-per-session
//! bookkeeping (a small JSON sidecar beside the store, session-keyed,
//! read-modify-write, fail-open on any error - see
//! `capture::default_marker_path`/`capture::read_markers`/
//! `capture::flag_marker_text`), reused here for THIS guard's own (session,
//! file) key space rather than C1's (session -> single flagged prompt) one:
//! the two mechanisms track different things, so they get their own sidecar
//! file, exactly like the Response Guard's rulebook and the capture guard's
//! rulebook already sit in two separate files beside the store rather than
//! sharing one. The content and location prohibitions share THIS ONE space
//! (never two): whichever of them blocks first marks the file for the
//! session, and the other must never fire on it afterward either.
//!
//! A SECOND, independent sidecar (`default_stale_path`/`StaleRecord`, see
//! this file's own "staleness sidecar" section near the bottom) records the
//! OTHER half of this module's own opening doctrine above: a rule that
//! matched the file being written, carried the one check kind its guard
//! would use to block, and could not prove its own currency right now is
//! never just silently allowed to pass - that silence is itself recorded.
//! This shares NOTHING with the once-per-session block marker above: it is
//! keyed by item id, never by session, grows every time the condition is met
//! rather than firing once per session, and - critically - is never read by
//! anything that decides whether to block. `stale_in_content`/
//! `stale_in_dir_content`/`stale_in_location` do the finding (one scan per
//! guard-and-anchor-shape, run independently of whatever `find_violation`/
//! `find_dir_content_violation`/`find_location_violation` themselves decide,
//! and never influencing it); `record_stale_text` does the folding.

use crate::live::LiveItem;
use crate::rank::RankedItem;
use model::item::{Binding, Check, Item, Severity, TargetKind};
use model::normalize::{normalize_target, path_is_or_contains};
pub use model::normalize::scoped_target_matches;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};


mod block_marker;
mod classify;
mod command_guard;
mod content_guard;
mod dir_guard;
mod forbidden;
mod location_guard;
mod proposal;
mod requires;
mod staleness;

pub use block_marker::*;
pub use classify::*;
pub use command_guard::*;
pub use content_guard::*;
pub use dir_guard::*;
pub use forbidden::*;
pub use location_guard::*;
pub use proposal::*;
pub use requires::*;
pub use staleness::*;

#[cfg(test)]
mod tests;
