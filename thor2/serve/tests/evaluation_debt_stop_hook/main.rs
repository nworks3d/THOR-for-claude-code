//! THE EVALUATION DEBT (`serve::usefulness::eval_debt_owed` for the pure
//! predicate, `serve::usefulness::update_eval_debt_state` and
//! `record_eval_debt_asked` for the sidecar writes, `evaluation_debt` in
//! `bin/serve/eval_ask.rs` for the Stop-hook wiring), end to end through the
//! real compiled `serve hook` binary. The pure decision logic has its own
//! unit tests (`usefulness/eval_debt_predicate_tests.rs` and
//! `usefulness/eval_debt_state_tests.rs`); this file proves the WIRING: the
//! real event store, the real sidecar file on disk, the real hook JSON shape
//! on stdout, the "this project has been worked in long enough" gate, and the
//! two properties that live in `hook_once`'s payload dispatch rather than in
//! `evaluation_debt` itself: this debt never holds a subagent's own Stop, and
//! it speaks BEFORE the judgement debt when both are due.
//!
//! HOW THE DEBT BEHAVES. The obligation is per project, never for a checkout
//! that resolves to no project (no Report can be filed there to silence it,
//! `model::gate`'s ground 21, `NO_SCOPE_PROBLEM`). It holds when the project
//! accrued at least `usefulness::EVAL_FIRST_WORK_MINUTES` of work and no valid
//! evaluation report covers it: a report covers the project for
//! `usefulness::covers_hours` hours from the moment it was first seen
//! (`usefulness::eval_report_covers`). A project with no report ever seen is
//! not covered. While the debt holds it blocks the FIRST STOP OF EVERY TURN
//! (`blocks_on_the_stop_of_a_new_turn_again_and_again_while_no_report_exists`
//! in `holds.rs`), and relies on Claude Code's own `stop_hook_active` for the
//! "at most once per turn" safety (`does_not_block_twice_in_the_same_turn`).
//! Every ask is counted on the PROJECT's own sidecar entry
//! (`asked_count`/`first_asked_since_report`) and the counter resets the
//! moment a new report is seen
//! (`the_ask_counter_increments_per_turn_and_resets_once_a_report_is_seen`).
//! `seed_valid_report`, `recently_covered` and `no_longer_covered` in
//! `fixtures.rs` give the project a VALID report filed at an exact instant
//! relative to the real wall clock the binary reads (`last_evaluation_seen`
//! comes from the validator's record in the log, and every Stop overwrites the
//! sidecar's copy with it). `seed_tracking_since` calls the real
//! `update_eval_debt_state` write and serves only the no-project tests, which
//! care about whether the sidecar is touched AT ALL, never about which
//! particular field it carries.
//!
//! EVERY PAYLOAD BELOW NAMES AN EXPLICIT `cwd`: the sidecar is keyed by the EXACT project a Stop
//! resolves to (`project::resolve_project`), not by `project::applies_to`'s
//! looser "or global" rule the rest of the debt machinery uses, so a test
//! that seeds the sidecar for `None` (global) must make sure the subprocess
//! actually resolves to `None` too, rather than inheriting whatever
//! directory `cargo test` itself happened to be invoked from (which sits
//! inside this very repository, and so resolves to a REAL project).
//! `Sandbox::global_cwd`/`Sandbox::project_dir` give every test a `cwd` with
//! a known, deliberate resolution instead of an ambient one.
//!
//! Every test below runs the hook with `USERPROFILE`/`HOME` pointed at a
//! throwaway sandbox directory (mirrors `ops/tests/install_eval_command.rs`'s
//! own sandbox), so the message this debt prints - which names a real file
//! path when one exists - never depends on, and never reads, anything under
//! the real user's own `~/.claude`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use model::item::{Binding, Item, Kind, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/hook.rs"]
mod hook;
mod fixtures;
mod holds;
mod silence_and_subagents;
mod after_a_report;
mod no_project;
mod own_work;
mod response_guard_blocks;
mod notices_and_restarts;
mod copies;
mod first_turn_and_skew;
mod reask_after_release;

use fixtures::*;
use own_work::*;
use response_guard_blocks::*;
