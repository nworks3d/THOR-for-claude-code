//! The judge reentrancy guard (`serve::reentry`; `JUDGE-TRANSPORT.md`'s "Judge
//! reentrancy" section describes the hazard), proven end to end against the
//! real compiled `serve` binary and the `fake_judge` fixture's `respawn` mode:
//! a real nested process tree, marked the way a headless `claude` CLI child
//! session would be.
//!
//! `serve/src/reentry.rs` has the unit tests of the depth parsing, and
//! `serve/src/judge.rs` covers the judge transport's own refusal in isolation.
//! Every test here sets `THOR_JUDGE_DEPTH` only on a spawned `Command`, never
//! on the test process, so parallel tests never race on it.

mod common;
#[path = "common/bash_payload.rs"]
mod bash_payload;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/prompt_payload.rs"]
mod prompt_payload;
#[path = "common/stop_payload.rs"]
mod stop_payload;
use bash_payload::bash_payload;
use prompt_payload::prompt_payload;
use stop_payload::stop_payload;

use model::item::{Binding, Item, Kind, Severity, TargetKind};
use model::store;
use std::path::Path;
use thor_core::event_store::EventStore;

const JUDGE_DEPTH_ENV: &str = "THOR_JUDGE_DEPTH";

fn always_rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "a standing rule that must always be injected at session start".to_string(),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this rule turns out to be wrong for this synthetic fixture".to_string()),
        check: None,
    }
}

/// The command the orientation of the fixture is bound to.
const NOTED_COMMAND: &str = "pdftool";
const DECISION_PROMPT: &str = "from now on always run the linter first";

fn session_start_payload(session_id: &str) -> String {
    serde_json::json!({
        "hook_event_name": "SessionStart",
        "session_id": session_id,
    })
    .to_string()
}

fn prompt(cwd: &Path, session_id: &str) -> String {
    prompt_payload(session_id, cwd, DECISION_PROMPT)
}

/// A Bash call to the command the fixture's orientation is bound to.
fn pretool_payload(cwd: &Path, session_id: &str) -> String {
    bash_payload(session_id, cwd, &format!("{NOTED_COMMAND} --version"))
}

/// An orientation bound to [`NOTED_COMMAND`]: an ordinary PreToolUse call to it prints it.
fn command_note() -> Item {
    Item {
        id: "command-note".to_string(),
        kind: Kind::Orientation,
        text: "COMMANDNOTE pdftool embeds its fonts".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: NOTED_COMMAND.to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("command-note turns out to be wrong".to_string()),
        check: None,
    }
}

/// Runs `serve --db <db> hook`, optionally marking the CHILD process (never
/// this test process) with `THOR_JUDGE_DEPTH`, the same way `judge::
/// run_judge_command` marks the real judge command it spawns.
fn run_hook(db: &Path, payload: &str, marked_depth: Option<&str>) -> hook::Ran {
    // An inherited mark would turn every unmarked call into a marked one.
    let mut call = hook::hook(db).current_dir(db.parent().unwrap()).env_remove(JUDGE_DEPTH_ENV);
    if let Some(depth) = marked_depth {
        call = call.env(JUDGE_DEPTH_ENV, depth);
    }
    // The write may fail with a broken pipe, and that is not an error here: a
    // marked (re-entrant) invocation exits at once WITHOUT reading stdin, so on
    // Linux the child is gone before the payload is written. What the hook
    // actually did is judged by the output, never by whether every byte
    // reached a process that had already left.
    call.run(payload)
}

fn fixture_with_always_rule() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        store::declare(&mut store, "setup", "setup", "setup", &always_rule("standing-rule")).unwrap();
        store::declare(&mut store, "setup", "setup", "setup", &command_note()).unwrap();
    }
    (dir, db)
}

fn times_served(db: &Path, id: &str) -> usize {
    let store = EventStore::new(db).unwrap();
    serve::audit::audit_rows(&store).unwrap().into_iter().find(|r| r.id == id).map(|r| r.stats.times_served).unwrap_or(0)
}

/// A `serve hook` process descended from a judge invocation (marked via
/// `THOR_JUDGE_DEPTH`, inherited the way a child Claude Code session's hook
/// process inherits it) injects no standing rule at SessionStart, prints no
/// note at PreToolUse, writes no capture debt at UserPromptSubmit and says
/// nothing at Stop. The unmarked contrasts are in the tests below.
#[test]
fn a_marked_hook_invocation_injects_nothing_and_writes_nothing() {
    let (dir, db) = fixture_with_always_rule();

    // SessionStart: marked, it produces nothing at all.
    let out = run_hook(&db, &session_start_payload("s1"), Some("1"));
    assert!(out.stdout.is_empty(), "a marked SessionStart must inject nothing, got: {:?}", out.stdout);
    assert_eq!(times_served(&db, "standing-rule"), 0, "a marked SessionStart must never record a delivery");

    // UserPromptSubmit, with a plainly decision-shaped prompt: marked, it
    // writes no marker file at all.
    let out = run_hook(&db, &prompt(dir.path(), "s1"), Some("1"));
    assert!(out.stdout.is_empty(), "a marked UserPromptSubmit must inject nothing, got: {:?}", out.stdout);
    let marker_path = dir.path().join(serve::capture::MARKER_FILE_NAME);
    assert!(!marker_path.exists(), "a marked UserPromptSubmit must never write a capture marker at all");

    // PreToolUse: a call to the command the note is bound to prints nothing.
    let out = run_hook(&db, &pretool_payload(dir.path(), "s1"), Some("1"));
    assert!(out.stdout.is_empty(), "a marked PreToolUse must print nothing, got: {:?}", out.stdout);
    assert_eq!(times_served(&db, "command-note"), 0, "a marked PreToolUse must never record a delivery");
}

/// A capture debt an ordinary prompt flagged is left alone by a marked Stop,
/// and the same Stop unmarked holds the turn for it.
#[test]
fn a_marked_stop_leaves_an_owed_capture_debt_alone() {
    let (dir, db) = fixture_with_always_rule();
    run_hook(&db, &prompt(dir.path(), "s1"), None);
    assert!(dir.path().join(serve::capture::MARKER_FILE_NAME).exists(), "fixture sanity: the debt is owed");

    let marked = run_hook(&db, &stop_payload("s1"), Some("1"));
    assert!(marked.stdout.is_empty(), "a marked Stop must say nothing, got: {:?}", marked.stdout);

    let unmarked = run_hook(&db, &stop_payload("s1"), None);
    assert!(unmarked.stdout.contains("NEW durable decision"), "an ordinary Stop holds the turn for the debt: {:?}", unmarked.stdout);
}

/// A marked hook invocation reads as "a hook that had nothing to say", the
/// one shape every Claude Code hook may take: exit 0 and an empty stderr, never
/// a crash or a refusal.
#[test]
fn a_marked_hook_invocation_exits_successfully_not_as_an_error() {
    let (dir, db) = fixture_with_always_rule();

    for payload in [
        session_start_payload("s1"),
        prompt(dir.path(), "s1"),
        pretool_payload(dir.path(), "s1"),
        stop_payload("s1"),
    ] {
        let out = run_hook(&db, &payload, Some("1"));
        assert!(out.status.success(), "a marked hook call must exit 0, not error, for payload {payload}: {out:?}");
        assert!(
            out.stderr.is_empty(),
            "a marked hook call must never write to stderr, for payload {payload}: {:?}",
            out.stderr
        );
    }

    // A deeper mark (as if this were somehow a second level of nesting) must
    // refuse exactly the same way - the guard is "depth > 0", not "depth ==
    // exactly 1".
    let out = run_hook(&db, &session_start_payload("s1"), Some("2"));
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
}

/// The guard fires only for a process descended from a judge call: an ordinary
/// hook invocation, with no `THOR_JUDGE_DEPTH` in its environment, injects the
/// standing rule, records its delivery, prints the command's note and flags a
/// capture debt.
#[test]
fn an_unmarked_ordinary_hook_invocation_is_completely_unaffected() {
    let (dir, db) = fixture_with_always_rule();

    let out = run_hook(&db, &session_start_payload("s1"), None);
    let stdout = out.stdout;
    assert!(
        stdout.contains("standing rule that must always be injected"),
        "an unmarked SessionStart must still inject: {stdout}"
    );
    assert_eq!(times_served(&db, "standing-rule"), 1, "an unmarked SessionStart must still record its delivery");

    let out = run_hook(&db, &pretool_payload(dir.path(), "s1"), None);
    assert!(out.stdout.contains("COMMANDNOTE"), "an unmarked PreToolUse must still print the note: {:?}", out.stdout);

    let out = run_hook(&db, &prompt(dir.path(), "s1"), None);
    assert!(out.status.success());
    let marker_path = dir.path().join(serve::capture::MARKER_FILE_NAME);
    assert!(marker_path.exists(), "an unmarked UserPromptSubmit must still flag a capture debt as before");
}

/// THOR's Stop hook spawns the judge, whose child session's own Stop hook
/// (simulated by `fake_judge`'s `respawn` mode, see `serve/src/bin/fake_judge.rs`)
/// would fire another judge call without end. Here the configured "judge"
/// command re-invokes the real compiled `serve hook` the way a nested Claude
/// Code session's Stop hook would, with an owed capture marker for the same
/// session, so without the guard the inner call would spawn the judge again.
/// The guard stops it at depth 1.
#[test]
fn a_judge_child_that_re_invokes_serve_terminates_instead_of_recursing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    EventStore::new(&db).unwrap();

    let counter_file = dir.path().join("judge-invoked.count");
    let inner_stdout_file = dir.path().join("inner-stdout.bin");
    let inner_exit_file = dir.path().join("inner-exit.txt");

    let judge_args = vec![
        "respawn".to_string(),
        env!("CARGO_BIN_EXE_serve").to_string(),
        db.to_string_lossy().to_string(),
        "s1".to_string(),
        counter_file.to_string_lossy().to_string(),
        inner_stdout_file.to_string_lossy().to_string(),
        inner_exit_file.to_string_lossy().to_string(),
        "allow".to_string(),
    ];
    let config = serde_json::json!({
        "command": env!("CARGO_BIN_EXE_fake_judge"),
        "args": judge_args,
        "timeout_ms": 10_000,
    });
    std::fs::write(dir.path().join("guard-judge-config.json"), config.to_string()).unwrap();

    // Flag a real, unpaid capture debt for session s1 first - the
    // precondition for the OUTER Stop call below to reach `classify_capture`
    // (and hence the judge) at all.
    let out = run_hook(&db, &prompt(dir.path(), "s1"), None);
    assert!(out.status.success());

    let start = std::time::Instant::now();
    let stop_out = run_hook(&db, &stop_payload("s1"), None);
    let elapsed = start.elapsed();

    assert!(stop_out.status.success(), "the outer Stop call must still exit 0: {stop_out:?}");
    assert!(
        elapsed < std::time::Duration::from_secs(120),
        "the whole call must terminate, not hang or recurse (a generous bound, the count below proves no recursion): took {elapsed:?}"
    );

    let invocations = std::fs::read_to_string(&counter_file).unwrap_or_default();
    let invocation_count = invocations.lines().filter(|l| !l.trim().is_empty()).count();
    assert_eq!(
        invocation_count, 1,
        "the judge command must be invoked EXACTLY ONCE - a second line here would mean the inner, \
         marked serve process reached the judge again instead of the guard stopping it: {invocations:?}"
    );

    let inner_stdout = std::fs::read(&inner_stdout_file).unwrap_or_default();
    assert!(inner_stdout.is_empty(), "the inner, marked serve invocation must print nothing: {inner_stdout:?}");
    let inner_exit = std::fs::read_to_string(&inner_exit_file).unwrap_or_default();
    assert_eq!(inner_exit.trim(), "0", "the inner, marked serve invocation must exit 0, not as an error");
}
