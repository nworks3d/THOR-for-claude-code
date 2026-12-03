use super::*;

// ----------------------------------------------------- contradiction_line

#[test]
fn contradiction_line_is_silent_when_nothing_disagrees() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("LICENSE"), "Licensed under GPLv3").unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut a = rule("license-says-gpl");
        a.text = "the license file must say GPLv3".to_string();
        a.project = Some("Real-Repo".to_string());
        a.check = Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() });
        store::declare(&mut s, "s", "l", "a", &a).unwrap();

        let mut b = rule("license-must-not-say-mit");
        b.text = "the license file must never mention the MIT license".to_string();
        b.project = Some("Real-Repo".to_string());
        b.check = Some(Check::Absent { path: "LICENSE".to_string(), literal: "MIT".to_string() });
        store::declare(&mut s, "s", "l", "a", &b).unwrap();
    }
    // Both checks currently Holds against the real file - nothing to
    // report, and this must stay silent rather than print "0 pairs".
    assert_eq!(contradiction_line(&db, Some(&checkouts)), None);
}

/// `PathExists` and `Contains` ask unrelated questions (see
/// `contradiction_line`'s own doc comment) so GROUND 29 never refuses
/// this pair at write time - it can only ever be caught here, once the
/// two checks happen to disagree on the file as it stands today.
#[test]
fn contradiction_line_names_a_pair_that_currently_disagrees() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("STYLE.md"), "no special marker in here").unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut a = rule("style-guide-must-exist");
        a.text = "the style guide must exist at STYLE.md".to_string();
        a.project = Some("Real-Repo".to_string());
        a.check = Some(Check::PathExists { path: "STYLE.md".to_string() });
        legacy_declare(&mut s, &a);

        let mut b = rule("style-guide-carries-the-marker");
        b.text = "the style guide names the MARKER_TOKEN convention".to_string();
        b.project = Some("Real-Repo".to_string());
        b.check = Some(Check::Contains { path: "STYLE.md".to_string(), literal: "MARKER_TOKEN".to_string() });
        store::declare(&mut s, "s", "l", "a", &b).unwrap();
    }
    // STYLE.md exists (PathExists Holds) but does not contain
    // MARKER_TOKEN (Contains Fails) - a real disagreement right now.
    let line = contradiction_line(&db, Some(&checkouts)).expect("a pair that currently disagrees must be named");
    assert!(line.starts_with("contradictions: "), "{line}");
    assert!(line.contains('1'), "must name the count: {line}");
}

#[test]
fn contradiction_line_is_silent_with_no_checkouts_given() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(contradiction_line(&db, None), None);
}

#[test]
fn store_line_reports_missing_store_without_creating_one() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.db");
    let line = store_line(&missing);
    assert!(line.contains("not found"), "{line}");
    assert!(!missing.exists(), "the health check must never create a store");
}

#[test]
fn store_line_counts_events_and_reports_an_intact_chain() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("r1")).unwrap();
    }
    let line = store_line(&db);
    assert!(line.contains("intact"), "{line}");
    assert!(line.contains('1'), "{line}");
}

#[test]
fn code_index_line_says_plainly_when_not_configured() {
    assert_eq!(code_index_line(None, None), "code index: not checked (name one with --index-db and --repo to check it)");
}

#[test]
fn replica_line_says_plainly_when_not_configured() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(replica_line(&db, None), "replica: not checked (name a copy with --to to check it)");
}

fn provenance(current: Result<&str, &str>, uncommitted: Option<usize>) -> serve::lookup::CodeProvenance {
    serve::lookup::CodeProvenance {
        indexed_commit: "abcdef1234567890".to_string(),
        current_commit: current.map(str::to_string).map_err(str::to_string),
        files_differ: None,
        uncommitted_changed: uncommitted,
        other_checkout: None,
    }
}

/// A number that could not be measured is not "no drift".
#[test]
fn code_index_line_never_calls_an_unmeasured_working_copy_matching() {
    let same = "abcdef1234567890";
    assert!(code_index_words(&provenance(Ok(same), Some(0))).contains("matches the working copy"));
    assert!(code_index_words(&provenance(Ok(same), Some(4))).contains("4 file(s)"));
    let unknown = code_index_words(&provenance(Ok(same), None));
    assert!(!unknown.contains("matches") && unknown.contains("could not be checked"), "{unknown}");
    assert!(code_index_words(&provenance(Err("no git"), Some(0))).contains("could not be read (no git)"));
}

/// An index read from another checkout says so.
#[test]
fn code_index_line_names_the_other_checkout() {
    let mut p = provenance(Ok("abcdef1234567890"), Some(0));
    p.other_checkout = Some(("C:/main".to_string(), "C:/worktree".to_string()));
    let line = code_index_words(&p);
    assert!(line.contains("another checkout") && line.contains("C:/main"), "{line}");
}

/// A memory that cannot be read is never an empty list or a silent line: every check that needs it
/// says it could not run.
#[test]
fn checks_on_a_memory_that_cannot_be_read_say_so_instead_of_staying_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("missing.db");
    let said = |line: Option<String>| line.expect("a line, not silence");
    for line in [
        said(secrets_in_notes_line(&db)),
        said(owner_queue_line(&db)),
        said(open_points_line(&db, false)),
        said(answer_guard_line(&db)),
        said(judgement_debt_line(&db, Some("p"), false)),
        said(contradiction_line(&db, Some(dir.path()))),
        said(folderless_note(&db)),
    ]
    .into_iter()
    .chain(pinned_block_lines(&db))
    .chain(pin_exception_lines(&db))
    .chain(split_scope_lines(&db))
    .chain(standing_rules_overflow_lines(&db, false))
    .chain(refusal_outcomes_at(&db, false, 0))
    .chain(false_block_sweep_lines(&db))
    {
        assert!(line.contains("could not be checked"), "{line}");
    }
}

#[test]
fn a_working_copy_record_id_gives_back_its_project_key() {
    for id in [model::store::project_opened_id("acme-shop"), model::store::project_root_id("acme-shop")] {
        assert_eq!(project_key_of_record(&id), Some("acme-shop"), "{id}");
    }
    assert_eq!(project_key_of_record("project-notes"), None);
}
