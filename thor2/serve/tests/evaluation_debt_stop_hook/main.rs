//! THE EVALUATION DEBT (`serve::usefulness::eval_debt_owed` for the pure
//! predicate, `serve::usefulness::update_eval_debt_state`/`record_eval_
//! debt_asked` for the sidecar writes, `bin/serve.rs`'s own `evaluation_
//! debt` for the Stop-hook wiring), end to end through the real compiled
//! `serve hook` binary - mirrors `setup_debt_stop_hook.rs`'s own shape for
//! the same reason: the pure decision logic already has its own unit tests
//! (`usefulness/eval_debt_predicate_tests.rs` and `usefulness/eval_debt_state_tests.rs`,
//! `bin/serve.rs`'s `evaluation_debt_tests`); this file proves the WIRING -
//! the real event store, the real sidecar file on disk, the real hook JSON
//! shape on stdout, the "this session has actually worked here long enough"
//! gate, and above all the two properties that cannot be proven at the unit
//! level at all, because they live in `hook_once`'s payload dispatch rather
//! than in `evaluation_debt` itself: this debt must NEVER hold a subagent's
//! own Stop, and it must speak BEFORE the judgement debt when both are due.
//!
//! THE TRIGGER WAS REWRITTEN FOUR TIMES, three of them. First,
//! a single global "newest verdict" clock - which any verdict on ANY item
//! applying to a checkout reset, global items included - was replaced with
//! a per-project sidecar (`eval-debt-state.json`, `serve::usefulness::
//! ProjectEvalState`) tracking how long a backlog of ten-or-more items had
//! sat continuously at or over that ceiling, and whether an evaluation
//! report had been seen for it since. Then, the same day, the ceiling
//! itself was dropped entirely in favour of asking daily, per project
//! actually worked in, once the session had put in at least `serve::
//! usefulness::EVAL_MIN_SESSION_MINUTES` there - measured against a rolling
//! 24 hours since the later of `tracking_since`/`last_evaluation_seen`.
//! Then, still the same day, no evaluation was ever asked for a checkout
//! that resolves to no project at all, since no Report can be filed there
//! to silence it (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`).
//!
//! THE FOURTH REWRITE (owner's he does not want to
//! ever have to run an evaluation himself) drops the 24-hour rolling window
//! and `tracking_since` entirely, in favour of a UTC CALENDAR DAY: the
//! obligation holds whenever no evaluation report for this project has been
//! first seen on the current UTC day (`serve::usefulness::eval_done_today`,
//! `crate::time::same_utc_day`), regardless of how long ago THOR started
//! tracking the project - so a project with NO report ever seen fires the
//! very first time enough minutes are worked, with no first-day grace
//! period any more. The once-per-SESSION gate (the old `eval-debt-
//! asked.json`) is retired too: the debt now blocks the FIRST STOP OF EVERY
//! TURN for as long as it holds (`blocks_on_the_stop_of_a_new_turn_again_
//! and_again_while_no_report_exists` below), relying entirely on Claude
//! Code's own `stop_hook_active` (`does_not_block_twice_in_the_same_turn`)
//! for the "at most once per turn" safety - never a second copy of that
//! mechanism. Every ask is now counted on the PROJECT's own sidecar entry
//! (`asked_count`/`first_asked_since_report`) instead of a session's, reset
//! the moment a new report is seen (`the_ask_counter_increments_per_turn_
//! and_resets_once_a_report_is_seen`). `seed_valid_report`/`recently_covered`/
//! `no_longer_covered` below give the project a VALID report filed at an
//! exact instant relative to the real wall clock this binary reads (since
//! `last_evaluation_seen` comes from the validator's record in the
//! log, and every Stop overwrites the sidecar's copy with it);
//! `seed_tracking_since` (still calling the real, unchanged `update_eval_
//! debt_state` write) remains only for the no-project tests, which care
//! about whether the sidecar is touched AT ALL, never about which
//! particular field it carries.
//!
//! A SEVENTH REWRITE (`serve::usefulness`'s own "evaluation
//! debt" section) drops the UTC CALENDAR DAY the fourth rewrite chose, in
//! favour of a rolling `usefulness::EVAL_REPORT_COVERS_HOURS`-hour window
//! from `last_evaluation_seen` (`usefulness::eval_report_covers`, replacing
//! `eval_done_today`/`crate::time::same_utc_day`) - measured (acme-shop
//! eval 2): a report filed about 01:30 local time (23:30 UTC) left `doctor`
//! saying "today's evaluation is not done" 39 minutes later, at 00:09 UTC,
//! naming that very report as the newest thing in the store. `recently_
//! covered`/`no_longer_covered` replace the retired `start_of_today_utc`;
//! `seed_session_work_with_risk`'s own doc comment covers the accrual-side
//! half of this same rewrite.
//!
//! EVERY PAYLOAD BELOW NAMES AN EXPLICIT `cwd`, unlike this file's own
//! earlier shape - the sidecar is keyed by the EXACT project a Stop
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
use std::process::{Command, Stdio};
use model::item::{Binding, Item, Kind, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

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

use fixtures::*;
use own_work::*;
use response_guard_blocks::*;
