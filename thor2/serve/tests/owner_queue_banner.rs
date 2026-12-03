//! The owner queue at session start, end to end through the real `serve hook`
//! binary.
//!
//! A subject THOR's own open point holds - here a file whose registered
//! working tree lost a line the default branch still has - that a VALID
//! evaluation was already filed past is the owner's to decide: no agent can
//! lift it. Up to `OPEN_POINTS_OWNER_BUDGET` such points are listed in the
//! owner's session start like any open point; more than that, and the block
//! opens with a banner saying how many wait on him. A subagent's session
//! start shows neither: the open points are for the owner.

mod common;
#[path = "common/register.rs"]
mod register;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/git.rs"]
mod git;
use git::git;

use std::path::PathBuf;
use std::time::Duration;

use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

use model::store::OPEN_POINTS_OWNER_BUDGET;

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";
const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";
const S3: &str = "5e1f0c3a-0000-4000-8000-000000000003";

struct Fx {
    dir: tempfile::TempDir,
    db: PathBuf,
    checkout: PathBuf,
}

/// `n` files of project fxp, each holding a line an old contains rule guards,
/// in a registered checkout; THOR's machine pass decides them (S1's start);
/// then an uncommitted edit removes every guarded line, so the next start
/// (S2's) holds each rule by its own open point about that file; and S2 files
/// a valid evaluation while all `n` points hold - each subject is carried
/// once, and every point is in the owner queue.
fn owner_queue_of(n: usize) -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let root = dir.path().join("fxp");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join(serve::project::MARKER_FILE_NAME), "fxp\n").unwrap();
    for i in 0..n {
        std::fs::write(root.join(format!("notes-{i}.md")), format!("keep line {i}\nplain line\n")).unwrap();
    }
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "fixture"]);
    let root = serve::project::checkout_top(&root);

    let mut store = EventStore::new(&db).unwrap();
    // The working-copy registration, raw, the way the installer writes it (a
    // test holds no installer token).
    register::register_project_at(&mut store, "fxp", &root.to_string_lossy(), "2026-09-28T10:00:00Z");
    for i in 0..n {
        let file = format!("notes-{i}.md");
        let rule = Item {
            id: format!("fx-notes-{i}"),
            kind: Kind::Rule,
            text: format!("{file} keeps `keep line {i}`."),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: file.clone() }],
            severity: Some(Severity::Irreversible),
            project: Some("fxp".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("It turns out to be harmless.".to_string()),
            check: Some(Check::Contains { path: file, literal: format!("keep line {i}") }),
        };
        let body = model::store::canonical_body(&rule).unwrap();
        store.append_event("legacy", &rule.id, "migration", EventKind::FactCreated, &rule.id, None, &body).unwrap();
    }
    let decide = |store: &mut EventStore, session: &str| {
        // One project runs one evaluation at a time: the earlier
        // session's evaluation is closed as superseded first, the way a start
        // finds one whose session went quiet.
        serve::attest::fixture::supersede_others(store, session, "fxp");
        let began = serve::eval_session::begin(&db, store, session, "fxp", "command").unwrap();
        serve::eval_session::decide(store, began.start, Duration::from_secs(120))
    };
    decide(&mut store, S1);
    for i in 0..n {
        std::fs::write(root.join(format!("notes-{i}.md")), "mid-edit\nplain line\n").unwrap();
    }
    let held = decide(&mut store, S2);
    assert_eq!(held.frozen.machine.as_ref().unwrap().points.len(), n, "fixture sanity: one point per file");
    let transcripts = dir.path().join("transcripts");
    let report = serve::eval_filing::fixture::report("eval-fxp-2026-09-29", "fxp", "TLDR: the checkout is mid-change.");
    let record = serve::eval_filing::fixture::valid_filing(&mut store, &transcripts, S2, &report, "toolu_filing");
    assert_eq!(record.carry.len(), n, "every held subject carried once: {record:?}");
    assert_eq!(model::store::owner_queue(&store, "fxp").unwrap().len(), n, "fixture sanity: all of them wait on the owner");
    Fx { dir, db, checkout: root }
}

/// The additional context `serve hook` gives a SessionStart in the fixture's
/// checkout - of a subagent when `agent` names one.
fn session_start(fx: &Fx, agent: Option<&str>) -> String {
    let mut payload = serde_json::json!({
        "hook_event_name": "SessionStart",
        "session_id": S3,
        "source": "startup",
        "cwd": fx.checkout.to_string_lossy(),
    });
    if let Some(agent) = agent {
        payload["agent_id"] = serde_json::Value::String(agent.to_string());
        payload["agent_type"] = serde_json::Value::String("general-purpose".to_string());
    }
    let home = fx.dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    hook::hook(&fx.db).home(&home).run(payload).context_ok()
}

/// More points in fxp's owner queue than the budget open the owner's
/// session-start open-points block with the banner, at every start; the
/// count line is shown once a day. A subagent's session start shows neither:
/// the open points are the owner's.
#[test]
fn an_owner_queue_over_budget_opens_the_owner_start_with_a_banner() {
    let points = OPEN_POINTS_OWNER_BUDGET + 1;
    let over = owner_queue_of(points);

    let context = session_start(&over, Some("a1dca2c0feb7f44fb"));
    assert!(!context.contains("wait on YOU"), "{context}");
    assert!(!context.contains("open point(s) in this project"), "{context}");

    let first = session_start(&over, None);
    let banner = format!("[THOR] {points} open points wait on YOU");
    let block = &first[first.find(&banner).unwrap_or_else(|| panic!("no banner: {first}"))..];
    assert!(
        block.starts_with(&format!(
            "{banner} in fxp (budget {OPEN_POINTS_OWNER_BUDGET}) - each one says what to do, step by step\n[THOR] {points} open point(s) in this project"
        )),
        "the banner opens the open-points block: {block}"
    );
    assert!(block.contains("are the owner's to read, not a task for this session"), "{block}");
    assert!(!block.contains("(THOR's own, the owner decides)"), "the points themselves are not listed: {block}");

    let second = session_start(&over, None);
    assert!(second.contains(&banner), "the banner stays at every start: {second}");
    assert!(!second.contains("open point(s) in this project"), "the count line stays quiet for a day: {second}");
}

/// Within the budget there is no banner: the points are counted once a day,
/// and no point text is injected.
#[test]
fn an_owner_queue_within_budget_has_no_banner() {
    let within = owner_queue_of(3);
    let first = session_start(&within, None);
    assert!(!first.contains("wait on YOU"), "within the budget: no banner: {first}");
    assert!(first.contains("[THOR] 3 open point(s) in this project"), "{first}");
    assert_eq!(first.matches("(THOR's own, the owner decides)").count(), 0, "no point text is injected: {first}");
    assert!(first.contains("3 open point(s) in this project are the owner's"), "{first}");

    let again = session_start(&within, None);
    assert!(!again.contains("open point(s) in this project"), "the count line stays quiet for a day: {again}");
}
