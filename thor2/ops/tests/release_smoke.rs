//! Fresh-install smoke test: run what a NEW USER runs, on the programs that
//! would be shipped, in a throwaway environment, and fail loudly.
//!
//! WHY THIS EXISTS. Every other test in this tree runs the code from a
//! checkout. Nothing ever ran the packaged release the way a stranger does:
//! unpack the programs into a folder, run `install`, restart, expect the
//! memory to speak. A bundle built without `--features semantic` still
//! starts, still answers literal queries, and silently returns nothing for
//! meaning search. A hook pointing at a binary that is missing fails open,
//! with no error anywhere. Those failures are only visible by doing the
//! whole walk from AGENTS.md (steps 1-6) against the finished files.
//!
//! IGNORED BY DEFAULT: it needs the whole set of built programs, so a plain
//! `cargo test` stays fast. Run it explicitly:
//!
//!   cargo build --release --workspace --features semantic
//!   cargo test --release --features semantic -p ops --test release_smoke \
//!       -- --ignored --nocapture
//!
//! and in the release workflow against the packaged archive, unpacked:
//!
//!   THOR_SMOKE_BIN_DIR=<unpacked folder> THOR_SMOKE_SEMANTIC=yes|no cargo test...
//!
//! THOR_SMOKE_BIN_DIR folder holding the programs. Default: the folder this
//!                      test's own `install` was built into (target/release).
//!                      A plain `cargo test` rebuilds some programs there
//!                      without meaning search, and this test then fails on
//!                      purpose: build the workspace again before running it.
//! THOR_SMOKE_SEMANTIC `yes` (default) or `no`: whether the programs under
//!                      test are meant to carry meaning search. The plain
//!                      server asset is `no`, the two client assets `yes`.
//!
//! SAFETY. Everything a new user's `install` writes is redirected into one
//! temp folder: HOME, USERPROFILE, LOCALAPPDATA, APPDATA and the XDG folders
//! point there, GIT_CONFIG_GLOBAL is a file there (install wires a machine
//! wide `core.hooksPath` with `git config --global`), and `--settings`,
//! `--mcp-json` and `--db` are named explicitly. The real settings, the real
//! store and the real git configuration are never opened.
//!
//! OUTPUT: one `PASS`/`FAIL` line per step, then a panic (non-zero exit) if
//! any step failed.

mod common;
use common::InHome;

use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[path = "release_smoke/install_steps.rs"]
mod install_steps;
#[path = "release_smoke/mcp_steps.rs"]
mod mcp_steps;
#[path = "release_smoke/support.rs"]
mod support;
#[path = "release_smoke/topic_steps.rs"]
mod topic_steps;

use support::*;

#[test]
#[ignore = "needs the whole set of built programs; run with --ignored (see the file header)"]
fn a_new_user_can_install_and_use_the_shipped_programs() {
    let bin_dir = std::env::var_os("THOR_SMOKE_BIN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_BIN_EXE_install")).parent().unwrap().to_path_buf());
    let expect_semantic = match std::env::var("THOR_SMOKE_SEMANTIC").as_deref() {
        Ok("yes") | Err(_) => true,
        Ok("no") => false,
        Ok(other) => panic!("THOR_SMOKE_SEMANTIC must be yes or no, not {other:?}"),
    };
    let smoke = Smoke { root: tempfile::tempdir().unwrap(), bin_dir, expect_semantic, first_install: RefCell::default() };
    println!("release smoke: programs from {}, meaning search expected: {}", smoke.bin_dir.display(), expect_semantic);

    let token = "marmalade-quartz-4471";
    let mut failed = Vec::new();
    let mut step = |name: &str, result: StepResult| match result {
        Ok(detail) => println!("PASS  {name}: {detail}"),
        Err(why) => {
            println!("FAIL  {name}: {why}");
            failed.push(name.to_string());
        }
    };

    step("shipped list matches release.yml", smoke.step_shipped_list_matches_release_workflow());
    step("unpack and start every program", smoke.step_unpack_and_start());
    step("meaning search build", smoke.step_semantic_build());
    step("install (AGENTS.md step 2)", smoke.step_install());
    step("hooks written and point at existing programs", smoke.step_hooks_written());
    step("tool server entry written", smoke.step_tool_server_written());
    step("store seeded, rulebook and eval command written", smoke.step_seeded());
    step("doctor reports each part (step 4)", smoke.step_doctor());
    step("second install changes nothing", smoke.step_install_is_idempotent());
    step("install inside a project (step 5)", smoke.step_project_install());
    step("remember through mcp over stdio (step 6)", smoke.step_remember_through_mcp(token));
    step("PreToolUse hook brings the note back", smoke.step_session_start_serves_it(token));
    // A person who wants THOR for a subject, not for code (AGENTS.md 5b).
    step("topic folder: install --topic, no git (5b)", smoke.step_topic_install());
    step("topic folder: doctor opens with a plain summary", smoke.step_topic_doctor());
    step("topic folder: its own memory, served only there", smoke.step_topic_memory_is_its_own("topic-quartz-8812"));
    step("a held turn carries one plain sentence", smoke.step_hold_has_a_plain_line());
    step("serve session-start lists the setup note (Checking it)", smoke.step_session_start_preview());
    step("starter pack reaches a git commit", smoke.step_starter_pack_reaches_the_commit_hook());

    assert!(failed.is_empty(), "release smoke FAILED {} step(s): {}", failed.len(), failed.join("; "));
    println!("release smoke: all steps passed");
}
