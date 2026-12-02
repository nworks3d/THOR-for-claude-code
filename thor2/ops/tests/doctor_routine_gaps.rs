//! THOR checks its own doctor against its own routine: every labelled line
//! `doctor --eval` prints must be named in the evaluation routine THOR ships
//! (`eval-command.example.md`), or an agent is left to guess what it means.
//! A gap becomes a THOR bug candidate (`serve::thor_bugs`).

use ops::health::{eval_report, note_routine_gaps_against};
use serve::thor_bugs::{load, routine_gaps, Signal};
use thor_core::event_store::EventStore;

const SHIPPED_ROUTINE: &str = include_str!("../../eval-command.example.md");

fn store_with_an_open_candidate() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    EventStore::new(&db).unwrap();
    serve::thor_bugs::write_mode(&db, serve::bug_report::Mode::Test).unwrap();
    serve::thor_bugs::add(&db, serve::thor_bugs::hook_launch_finding("Stop", 126));
    (dir, db)
}

#[test]
fn every_line_doctor_eval_prints_is_named_in_the_routine_thor_ships() {
    let (dir, db) = store_with_an_open_candidate();
    let lines = eval_report(&db, Some(dir.path()), false, None);
    assert!(lines.iter().any(|l| l.starts_with("THOR bug candidates:")), "the open candidate is a doctor line: {lines:?}");
    let gaps = routine_gaps(SHIPPED_ROUTINE, &lines);
    assert!(gaps.is_empty(), "doctor --eval prints lines the routine never names: {gaps:?}");
}

#[test]
fn a_routine_that_lacks_a_label_makes_a_bug_candidate_once() {
    let (dir, db) = store_with_an_open_candidate();
    let lines = eval_report(&db, Some(dir.path()), false, None);
    let stale_routine = SHIPPED_ROUTINE.replace("THOR bug candidates", "something else");
    assert_eq!(note_routine_gaps_against(&db, &stale_routine, &lines), vec!["thor bug candidates".to_string()]);
    note_routine_gaps_against(&db, &stale_routine, &lines);
    let book = load(&db);
    let routine_bugs: Vec<_> = book.candidates.iter().filter(|c| c.finding.signal == Signal::DoctorRoutine).collect();
    assert_eq!(routine_bugs.len(), 1, "the same gap is one bug");
    assert_eq!(routine_bugs[0].seen, 2);
}

#[test]
fn the_test_signal_line_is_printed_for_a_project_and_named_in_the_routine() {
    let (dir, db) = store_with_an_open_candidate();
    let none = eval_report(&db, Some(dir.path()), false, None);
    assert!(!none.iter().any(|l| l.starts_with("test signal:")), "no project, no test signal: {none:?}");
    let lines = eval_report(&db, Some(dir.path()), false, Some("fxp"));
    let signal = lines.iter().find(|l| l.starts_with("test signal:")).unwrap_or_else(|| panic!("a project gets the line: {lines:?}"));
    assert!(signal.contains("run the tests in step 1"), "with nothing on record the answer is the old one: {signal}");
    let gaps = routine_gaps(SHIPPED_ROUTINE, &lines);
    assert!(gaps.is_empty(), "the routine must name the test signal: {gaps:?}");
}

#[test]
fn the_thor_changes_line_is_named_in_the_routine() {
    let (dir, db) = store_with_an_open_candidate();
    let checkout = dir.path().join("clone");
    std::fs::create_dir_all(checkout.join("thor2/core")).unwrap();
    std::fs::write(checkout.join("thor2/core/Cargo.toml"), "[package]
name = \"thor-core\"
").unwrap();
    // The maintainer name is the owner's override here; the working copy test lives in serve.
    serve::thor_changes::set_maintainer_override(&db, Some("clone")).unwrap();
    let report = |id: &str, project: &str, text: &str| {
        let mut store = EventStore::new(&db).unwrap();
        let item = model::item::Item {
            id: id.to_string(),
            kind: model::item::Kind::Report,
            text: format!(
                "{}1 to 2; renderer 1; it cannot be edited ===
facts

{}
{text}
",
                model::gate::MACHINE_SECTION_PREFIX,
                model::gate::AGENT_SECTION_BEGIN
            ),
            bindings: vec![],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        // Written raw: THOR's own token is not for tests.
        let body = model::store::canonical_body(&item).unwrap();
        let actor = model::store::EVAL_MACHINE_ACTOR;
        store.append_event("s", "s", actor, thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
    };
    report("eval-other-2026-11-01", "other", "THOR-CHANGE: a b c d | e f | g h");
    let lines = eval_report(&db, Some(dir.path()), false, Some("clone"));
    assert!(lines.iter().any(|l| l.starts_with("THOR changes open:")), "{lines:?}");
    assert!(routine_gaps(SHIPPED_ROUTINE, &lines).is_empty(), "the routine must name the line: {:?}", routine_gaps(SHIPPED_ROUTINE, &lines));
    let other = eval_report(&db, Some(dir.path()), false, Some("other"));
    assert!(!other.iter().any(|l| l.starts_with("THOR changes open:")), "a project that does not maintain THOR sees none: {other:?}");
}

#[test]
fn the_installed_routine_names_the_three_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let routine = ops::install::render_eval_command(dir.path(), &db);
    let plain = routine.split_whitespace().collect::<Vec<_>>().join(" ");
    for part in [
        "What would you change about THOR, from what happened in this project?",
        "**Fixed now**",
        "**A THOR-CHANGE line**",
        "**One-off**",
        model::store::THOR_CHANGE_FORMAT,
        "`THOR-CHANGE: none`",
    ] {
        assert!(plain.contains(part), "the installed routine must hold {part:?}");
    }
}
