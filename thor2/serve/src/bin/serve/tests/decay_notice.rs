use super::*;
use model::item::{Binding, Check, Item, Kind, TargetKind};

/// A checkout the way `project::resolve_project` recognises one, holding
/// one file, plus a store on disk beside it.
fn checkout(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(name);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("guarded.rs"), "fn kept() {}\n").unwrap();
    (dir, root)
}

/// The next `decay_notice` scans again: the scan runs once a day, so a test that looks twice in
/// one day forgets the first look's stamp.
fn forget_the_day(db: &Path) {
    let _ = std::fs::remove_file(thor_core::sidecar::beside(db, DECAY_NOTICE_FILE));
}

fn rule_with_check(store: &mut EventStore, id: &str, project: &str, literal: &str) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("guarded.rs still says {literal}"),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "guarded.rs".to_string() }],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the file stops saying it".to_string()),
        check: Some(Check::Contains { path: "guarded.rs".to_string(), literal: literal.to_string() }),
    };
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
}

/// Why: and it is a mechanism defect rather than a
/// bug. This scan is the only thing that looks at EVERY fact of a
/// project, including ones whose file nobody touched all session. It used
/// to print a count and stop there, while the two Stop-time guards that
/// actually make somebody act only ever saw files written during the
/// turn. So the thing that could find rot could not ask, and the things
/// that ask could not see it - which is why a session only worked on
/// staleness when the owner raised it himself. Recording into the same
/// sidecar `serve::stale_guard` already reads is what turns the finding
/// into a question.
#[test]
fn a_proof_that_comes_out_false_is_handed_to_the_stop_guard() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    rule_with_check(&mut store, "gone-literal", "Some-Project", "fn vanished()");

    let notice = decay_notice(&store, &db, Some(&root));
    assert!(notice.is_some(), "a false proof must still produce the owner's line");

    let sidecar = serve::absent_guard::default_stale_path(&db);
    let text = std::fs::read_to_string(&sidecar).expect("the finding must be recorded, not just counted");
    assert!(text.contains("gone-literal"), "the item has to be nameable at Stop: {text}");
}

/// The other half: a proof that HOLDS says nothing at all. A scan that
/// recorded every fact it looked at would hand the Stop guard a backlog
/// of non-problems, and a guard that cries wolf gets bypassed.
#[test]
fn a_proof_that_holds_is_never_recorded() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    rule_with_check(&mut store, "still-true", "Some-Project", "fn kept()");

    assert!(decay_notice(&store, &db, Some(&root)).is_none(), "nothing is wrong, so nothing is said");
    assert!(
        !serve::absent_guard::default_stale_path(&db).exists(),
        "a healthy store must not grow a staleness sidecar out of nowhere"
    );
}

/// A rule anchored at a path, with no check, so only the dead-anchor count
/// can ever see it.
fn anchored_rule(store: &mut EventStore, id: &str, project: &str, path: &str, tags: Vec<String>) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("guards {path}"),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
        severity: None,
        project: Some(project.to_string()),
        tags,
        expires: None,
        key: None,
        falsifier: Some("the guarded file stops mattering".to_string()),
        check: None,
    };
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
}

/// Why: Two rules anchored at
/// the gitignored `firmware/src/secrets.h` carry the `deliberate-anchor`
/// tag: the file is SUPPOSED to be absent, the anchor is there so the rule
/// fires the moment someone touches it. Doctor's decay line skips them,
/// but this session-start line did not, so every session in that project
/// was told "2 anchor(s) point at a file that is not there" while doctor
/// said "decay: none".
#[test]
fn a_deliberately_dead_anchor_is_not_decay() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    anchored_rule(
        &mut store,
        "ignored-secrets",
        "Some-Project",
        "firmware/src/secrets.h",
        vec![model::store::DELIBERATE_ANCHOR_TAG.to_string()],
    );

    assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a deliberate anchor must never read as rot");
}

/// The other half: the SAME dead anchor without the tag is real decay and
/// must still be counted, exactly once.
#[test]
fn an_untagged_dead_anchor_still_counts_once() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    anchored_rule(&mut store, "moved-file", "Some-Project", "firmware/src/secrets.h", vec![]);

    let notice = decay_notice(&store, &db, Some(&root)).expect("an untagged dead anchor is decay");
    assert!(notice.contains("Some-Project: 1 note(s) point at a file that has moved or gone"), "{notice}");
}

/// Why: doctor's decay line counts a dead DIRECTORY
/// anchor as well as a dead file anchor; this
/// session-start line counted only files, so a project whose directory
/// had gone was told nothing while doctor said it was rotten. An anchor
/// at a directory that still exists is not decay, and the deliberate-
/// anchor tag skips a Dir anchor the same way it skips a Path one.
#[test]
fn a_dead_directory_anchor_counts_like_a_dead_file() {
    let (dir, root) = checkout("Some-Project");
    std::fs::create_dir_all(root.join("fleet").join("kept")).unwrap();
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    let dir_rule = |id: &str, value: &str, tags: Vec<String>| Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("guards the {value} tree"),
        bindings: vec![Binding::Target { kind: TargetKind::Dir, value: value.to_string() }],
        severity: None,
        project: Some("Some-Project".to_string()),
        tags,
        expires: None,
        key: None,
        falsifier: Some("the directory stops mattering".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "t", "t", "t", &dir_rule("kept-dir", "fleet/kept", vec![])).unwrap();
    assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a directory that exists is not decay");
    forget_the_day(&db);

    let tagged = vec![model::store::DELIBERATE_ANCHOR_TAG.to_string()];
    model::store::declare(&mut store, "t", "t", "t", &dir_rule("ignored-dir", "fleet/ignored", tagged)).unwrap();
    forget_the_day(&db);
    assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a deliberate Dir anchor is skipped like a Path one");

    model::store::declare(&mut store, "t", "t", "t", &dir_rule("gone-dir", "fleet/gone", vec![])).unwrap();
    forget_the_day(&db);
    let notice = decay_notice(&store, &db, Some(&root)).expect("a dead Dir anchor is decay");
    assert!(notice.contains("Some-Project: 1 note(s)"), "{notice}");
}

/// Scope: another project's dead anchor, under the same checkouts folder,
/// never counts toward this session's project - and this project's own
/// dead anchor still does.
#[test]
fn another_projects_dead_anchor_is_not_counted() {
    let (dir, root) = checkout("Project-A");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    anchored_rule(&mut store, "b-gone", "Project-B", "fleet/web/app.js", vec![]);
    assert!(decay_notice(&store, &db, Some(&root)).is_none(), "project B's rot is not project A's");
    forget_the_day(&db);

    anchored_rule(&mut store, "a-gone", "Project-A", "fleet/web/app.js", vec![]);
    let notice = decay_notice(&store, &db, Some(&root)).expect("A's own dead anchor must count");
    assert!(notice.contains("Project-A: 1 note(s)"), "{notice}");
}

/// The once-a-day stamp is per project: a scan of A today leaves B's scan to run, and A is not
/// scanned a second time.
#[test]
fn one_projects_scan_does_not_silence_another_projects_scan_the_same_day() {
    let dir = tempfile::tempdir().unwrap();
    let mk = |name: &str| {
        let root = dir.path().join(name);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        root
    };
    let (a, b) = (mk("Project-A"), mk("Project-B"));
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    anchored_rule(&mut store, "a-gone", "Project-A", "fleet/web/app.js", vec![]);
    anchored_rule(&mut store, "b-gone", "Project-B", "fleet/web/app.js", vec![]);

    let first = decay_notice(&store, &db, Some(&a)).expect("A is scanned");
    assert!(first.contains("Project-A: 1 note(s)"), "{first}");
    assert!(decay_notice(&store, &db, Some(&a)).is_none(), "A is not scanned twice in one day");
    let second = decay_notice(&store, &db, Some(&b)).expect("B is scanned although A was today");
    assert!(second.contains("Project-B: 1 note(s)"), "{second}");
    assert!(decay_notice(&store, &db, Some(&b)).is_none(), "B is not scanned twice either");
}

/// What the person's screen gets at a session start is one short sentence in their language: no
/// path, no command, no number. The command and the repair steps stay in the assistant's context.
#[test]
fn the_person_gets_one_short_sentence_and_the_assistant_gets_the_command() {
    let (dir, root) = checkout("Some-Project");
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    anchored_rule(&mut store, "moved-file", "Some-Project", "firmware/src/secrets.h", vec![]);
    let for_assistant = decay_notice(&store, &db, Some(&root));
    for language in [None, Some("nl"), Some("de"), Some("fr"), Some("es")] {
        let json = hook_output_json(decay_output("SessionStart".to_string(), "rules".to_string(), for_assistant.clone(), language));
        let person = json["systemMessage"].as_str().expect("the person is told");
        assert!(person.len() < 160, "{person}");
        assert!(person.matches(". ").count() <= 1, "at most two short sentences: {person}");
        for forbidden in ["\\", "/", "`", "--db", "doctor", "Some-Project", "note(s)"] {
            assert!(!person.contains(forbidden), "{forbidden:?} in {person}");
        }
        let context = json["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(context.starts_with("rules") && context.contains("--checkouts") && context.contains("Some-Project: 1 note(s)"), "{context}");
    }
    let dutch = hook_output_json(decay_output("SessionStart".to_string(), String::new(), for_assistant, Some("nl")));
    assert!(dutch["systemMessage"].as_str().unwrap().contains("verouderd"));
    let quiet = hook_output_json(decay_output("SessionStart".to_string(), "rules".to_string(), None, None));
    assert!(quiet.get("systemMessage").is_none());
}
