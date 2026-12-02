use super::*;

/// The defect this guards against: `doctor` refuses a missing store on
/// purpose, so the documented "check it before you install anything" step
/// would fail on every brand new machine. The installer creates one, and
/// the store it creates has to be a real openable store, not a blank file.
#[test]
fn ensure_store_creates_one_that_actually_opens() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("fresh").join("thor.db");
    assert_eq!(ensure_store(&db).unwrap(), StoreOutcome::Created);
    assert!(db.exists(), "the store file must be there afterwards");
    thor_core::event_store::EventStore::open_existing(&db)
        .expect("the store the installer creates must open with the constructor that never creates");
}

/// The defect this guards against: a re-run that "makes sure" the store is
/// there and quietly replaces a real memory with an empty one.
#[test]
fn ensure_store_never_touches_an_existing_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let before = fs::read(&db).unwrap();

    assert_eq!(ensure_store(&db).unwrap(), StoreOutcome::AlreadyThere);
    assert_eq!(fs::read(&db).unwrap(), before, "a second run must not write a single byte");
}

/// Why: a fresh store got the `Stop` hook wired in from
/// the very first run, but no rulebook for it to read - `respond::block_reason`
/// fails open on a missing file BY DESIGN, so the guard ran on every
/// reply and blocked nothing, silently, until someone found the example
/// file in the repository and copied it over by hand.
#[test]
fn seed_response_rulebook_writes_when_absent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();

    let report = seed_response_rulebook(&db).unwrap();
    assert_eq!(report.outcome, RulebookOutcome::Written);
    assert_eq!(report.path, respond::default_rulebook_path(&db));
    assert!(report.path.exists());
    assert_eq!(fs::read_to_string(&report.path).unwrap(), RESPONSE_RULEBOOK_TEMPLATE);
}

/// The defect this guards against: an installer that "helpfully"
/// refreshes the rulebook on every run would silently overwrite an
/// owner's own tuned rules the next time a binary gets rebuilt.
#[test]
fn seed_response_rulebook_leaves_an_existing_file_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let path = respond::default_rulebook_path(&db);
    let owners_own = r#"[{"id":"owners-own-rule","any_of":["x"],"reminder":"mine"}]"#;
    fs::write(&path, owners_own).unwrap();

    let report = seed_response_rulebook(&db).unwrap();
    assert_eq!(report.outcome, RulebookOutcome::AlreadyThere);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        owners_own,
        "an existing rulebook must never be overwritten, seeded or not"
    );
}

/// Required to actually prove the seeded file is usable, not merely
/// present: parsed with the guard's own type (`respond::parse_opt_in_rules`),
/// never hand-checked as JSON, so a shape only respond.rs itself would
/// reject is caught here too.
#[test]
fn the_seeded_rulebook_parses_with_the_guards_own_rule_type() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let report = seed_response_rulebook(&db).unwrap();

    let text = fs::read_to_string(&report.path).unwrap();
    let rules = respond::parse_opt_in_rules(&text);
    assert_eq!(rules.len(), 6, "the six shipped rules must all parse");

    let ids: Vec<&str> = rules.iter().map(|r| r.base.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "no-plain-language-tldr",
            "ask-user-to-check-or-fetch",
            "no-reflexive-disclaimers",
            "answer-is-too-long",
            "checked-claim-needs-evidence",
            "absolute-verification-claim",
        ]
    );

    let tldr = rules.iter().find(|r| r.base.id == "no-plain-language-tldr").unwrap();
    assert_eq!(tldr.base.min_chars, 600);
    assert!(tldr.base.any_of.contains(&"gepusht".to_string()));
    assert!(tldr.base.none_of.contains(&"tldr".to_string()));

    let length_rule = rules.iter().find(|r| r.base.id == "answer-is-too-long").unwrap();
    assert_eq!(length_rule.base.min_chars, 1000);
    assert!(
        !length_rule.list_request_any_of.is_empty(),
        "the length rule must keep its list exemption"
    );

    let evidence = rules.iter().find(|r| r.base.id == "checked-claim-needs-evidence").unwrap();
    assert!(evidence.none_of_patterns.contains(&"commit_sha".to_string()));
    assert!(evidence.none_of_patterns.contains(&"path_line".to_string()));
    assert!(!evidence.base.reminder.is_empty());

    let absolute = rules.iter().find(|r| r.base.id == "absolute-verification-claim").unwrap();
    assert!(absolute.base.any_of.contains(&"alles nagekeken".to_string()));
    assert!(!absolute.backed_by_turn_tools, "it must fire even when the turn looked at something");
    // A helper's numbers passed on to the owner carry their source.
    assert!(
        absolute.base.reminder.contains("number or result a helper gave you")
            && absolute.base.reminder.contains("'according to the helper's report'"),
        "the reminder lost the helper-numbers label: {}",
        absolute.base.reminder
    );
}
