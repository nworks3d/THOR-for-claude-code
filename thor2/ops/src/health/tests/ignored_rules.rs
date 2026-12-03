use super::*;

fn db_with_two_bad_rules(dir: &Path) -> std::path::PathBuf {
    let db = dir.join("thor.db");
    EventStore::new(&db).unwrap();
    std::fs::write(serve::respond::default_rulebook_path(&db), r#"[{"id":"r1","any_of":["a"]}]"#).unwrap();
    std::fs::write(serve::capture::default_rulebook_path(&db), r#"[{"id":"c1","tier":"nope"}]"#).unwrap();
    db
}

#[test]
fn the_long_report_names_every_ignored_rule_and_the_summary_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_with_two_bad_rules(dir.path());

    let lines = report(&db, None, None, None, None, None, false, None);
    let text = lines.join("\n");
    assert!(text.contains("Rule r1 in guard-response-rulebook.json is ignored, because it has no reminder text"), "{text}");
    assert!(text.contains("Rule c1 in guard-capture-rulebook.json is ignored"), "{text}");

    let summary = ignored_rules_summary(&db).unwrap();
    assert!(summary.starts_with("2 rule(s)") && summary.contains("are ignored, because"), "{summary}");
    assert!(summary.contains("it has no reminder text") && summary.contains("its tier is missing"), "{summary}");

    let short = plain_summary(&db, dir.path(), None, None).join("\n");
    assert!(short.contains("NOTE: 2 rule(s) in the reply or capture rulebook"), "{short}");
}

#[test]
fn a_memory_with_no_ignored_rule_says_nothing_about_them() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    EventStore::new(&db).unwrap();
    assert!(ignored_rules_lines(&db).is_empty());
    assert_eq!(ignored_rules_summary(&db), None);
}
