use super::*;

// -------------------------------------------------- staleness sidecar

/// Why: a content rule that matched the file being
/// written and carried a check whose currency could not be proven (the
/// anchored file was deleted or renamed) walks away in total silence -
/// the exact moment doctrine says is the most informative one to observe
/// is lost forever instead of recorded. Mirrors
/// `a_rule_whose_anchored_path_no_longer_exists_never_blocks` above for
/// the "still allows" half, then proves the new "and is recorded" half
/// on top of it.
#[test]
fn a_failing_currency_check_on_a_matching_content_rule_is_recorded_and_still_allows() {
    let dir = tempfile::tempdir().unwrap();
    // NOTES.md is deliberately never created, so the check's own anchor
    // cannot prove it is current.
    let ranked = vec![item_with_check("r1", "NOTES.md", "forbidden")];
    let content = "this text contains the forbidden word";

    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None, "must still allow");

    let findings = stale_in_content(&ranked, "NOTES.md", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "r1");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert_eq!(findings[0].file, "NOTES.md");
    assert!(findings[0].check.contains("must not contain"), "{}", findings[0].check);
    assert!(findings[0].check.contains("NOTES.md"), "{}", findings[0].check);
}

/// The other negative outcome, kept distinct: a check whose own path
/// escapes the root can never even be attempted, which is a different
/// fact from "definitely not there any more" - both must still allow,
/// but they must not collapse into the same recorded outcome.
#[test]
fn a_content_check_that_cannot_run_is_recorded_with_a_different_outcome_and_still_allows() {
    let dir = tempfile::tempdir().unwrap();
    let ranked = vec![item_with_check("r2", "../escape.txt", "forbidden")];
    let content = "this text contains the forbidden word";

    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None, "must still allow");

    let findings = stale_in_content(&ranked, "whatever.md", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "r2");
    assert_eq!(
        findings[0].outcome,
        StaleOutcome::CouldNotRun,
        "an escaping path proves nothing either way, which is a different outcome from Failed"
    );
}

/// The set-form counterpart to
/// `a_failing_currency_check_on_a_matching_content_rule_is_recorded_and_
/// still_allows`: a set-carrying rule whose check cannot prove its own
/// currency must never block, and the silence must still be recorded -
/// `absent_literals` (never a second, parallel currency path for
/// `AbsentAll`) is what makes this fall through exactly like the plain
/// `Absent` case does.
#[test]
fn a_set_carrying_rule_whose_check_cannot_run_does_not_block_and_is_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // STYLE.md is deliberately never created, so the check's own anchor
    // cannot prove it is current.
    let ranked = vec![item_with_absent_all_check("r14", "STYLE.md", &["forbidden-one", "forbidden-two"])];
    let content = "this text carries forbidden-one";

    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None, "must still allow");

    let findings = stale_in_content(&ranked, "STYLE.md", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "r14");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert!(findings[0].check.contains("must contain none of"), "{}", findings[0].check);
}

/// A rule whose currency HOLDS (and therefore blocks) must never also
/// show up in the staleness sidecar - the two are mutually exclusive by
/// construction, but worth pinning explicitly: a bug that recorded every
/// candidate regardless of outcome would pass every test above
/// undetected.
#[test]
fn a_holding_content_check_that_blocks_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let ranked = vec![item_with_check("r3", "NOTES.md", "forbidden")];
    let content = "the quick brown fox jumps over the forbidden fence";

    assert!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())).is_some(), "sanity: this must actually block");
    assert!(stale_in_content(&ranked, "NOTES.md", Some(dir.path())).is_empty());
}

/// Why: a rule that is not even a candidate for the
/// file actually being written still ends up in the staleness sidecar -
/// proven, like `a_forbidden_literal_written_to_a_different_file_is_not_
/// blocked` above, through the SAME real matching pipeline
/// (`live::candidates_for` + `rank::select`) surface 2 itself uses, for a
/// file the item is not bound to at all.
#[test]
fn a_content_rule_that_does_not_match_the_file_is_not_recorded() {
    let dir = tempfile::tempdir().unwrap();
    // NOTES.md deliberately never created either, so a bug that skipped
    // the matching step entirely (and jumped straight to a currency
    // check) would still be caught here.
    let mut db = thor_core::event_store::EventStore::in_memory().unwrap();
    let mut item = item_with_check("r4", "NOTES.md", "forbidden").item;
    // A rule's tooth is named in its own text.
    item.text.push_str(" - never write forbidden into it");
    model::store::declare(&mut db, "s", "l", "a", &item).unwrap();

    let mut input = crate::input::ServeInput::default();
    input.add_file("OTHER.md");
    let candidates = crate::live::candidates_for(&db, &input).unwrap();
    let ranked = crate::rank::select(&candidates, &input);
    assert!(ranked.is_empty(), "fixture sanity: an unrelated file must not even match the binding");

    assert!(stale_in_content(&ranked, "OTHER.md", Some(dir.path())).is_empty());
}

/// Why: a rule that keeps failing to prove its own
/// currency accumulates a new duplicate row every time instead of one
/// row whose count grows - which would make the sidecar an ever-growing
/// log instead of a small, readable ledger keyed by id.
#[test]
fn a_second_stale_occurrence_increments_the_count_instead_of_duplicating() {
    let finding = StaleFinding {
        id: "r1".to_string(),
        outcome: StaleOutcome::Failed,
        check: "Absent { path: \"NOTES.md\", literal: \"forbidden\" }".to_string(),
        file: "NOTES.md".to_string(),
    };
    let seen = vec![finding.id.clone()];
    let text1 = record_stale_text(None, std::slice::from_ref(&finding), &seen, 5).unwrap();
    let text2 = record_stale_text(Some(&text1), std::slice::from_ref(&finding), &seen, 9).unwrap();

    let records = read_stale(&text2);
    assert_eq!(records.len(), 1, "must stay one row, never a duplicate");
    let record = records.get("r1").unwrap();
    assert_eq!(record.count, 2);
    assert_eq!(record.outcome, StaleOutcome::Failed);
    assert_eq!(
        record.seq_at_record, 9,
        "seq_at_record must reflect the MOST RECENT occurrence, like outcome/check/file already do"
    );
}

/// Fail-open: a sidecar file that is missing or malformed reads back as
/// an empty ledger, never an error - the same stance every marker file
/// in this crate takes.
#[test]
fn a_missing_or_corrupt_stale_sidecar_reads_as_empty() {
    assert!(read_stale("").is_empty());
    assert!(read_stale("{ not json").is_empty());
}

/// Why: a sidecar written before `seq_at_record`
/// existed fails to parse at all (or panics) once this field is added -
/// backward compatibility for every existing on-disk sidecar. The
/// missing field must read back as 0 ("since the beginning of the log"),
/// never an error - see `StaleRecord::seq_at_record`'s own doc comment
/// for why that default is the safe, fail-open direction.
#[test]
fn a_stale_record_written_before_seq_at_record_existed_still_parses_and_defaults_to_zero() {
    let legacy = r#"{"r1":{"outcome":"failed","check":"Absent","file":"NOTES.md","count":1}}"#;
    let records = read_stale(legacy);
    assert_eq!(records.get("r1").unwrap().seq_at_record, 0);
}

/// The location guard's own mirror of
/// `a_failing_currency_check_on_a_matching_content_rule_is_recorded_and_still_allows`:
/// a write landing inside a directory a rule protects, whose protected
/// directory was itself deleted or renamed, is recorded - the exact
/// moment `a_rule_whose_protected_path_no_longer_exists_never_blocks`
/// above proves stays silent on the BLOCK side.
#[test]
fn a_failing_currency_check_on_a_matching_location_rule_is_recorded_and_still_allows() {
    let dir = tempfile::tempdir().unwrap();
    // "frozen" is deliberately never created.
    let items = vec![location_item("loc1", TargetKind::Dir, "frozen")];

    assert_eq!(find_location_violation(&items, "frozen/cli.rs", Some(dir.path())), None, "must still allow");

    let findings = stale_in_location(&items, "frozen/cli.rs", Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "loc1");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert_eq!(findings[0].file, "frozen/cli.rs");
    assert!(findings[0].check.contains("must exist"), "{}", findings[0].check);
}

/// The location guard's own mirror of
/// `a_holding_content_check_that_blocks_is_not_recorded_as_stale`.
#[test]
fn a_holding_location_check_that_blocks_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("frozen")).unwrap();
    let items = vec![location_item("loc2", TargetKind::Dir, "frozen")];

    assert!(find_location_violation(&items, "frozen/cli.rs", Some(dir.path())).is_some(), "sanity: must block");
    assert!(stale_in_location(&items, "frozen/cli.rs", Some(dir.path())).is_empty());
}

/// Why: the location guard's own candidate pool is
/// fetched WITHOUT narrowing by the actual file value (see this module's
/// own top-of-file doc comment - only the target KIND narrows it), so
/// skipping the containment check inside `stale_in_location` would flag
/// every stale, Irreversible location rule in the whole store on every
/// single write anywhere, however unrelated - noise, not observation.
#[test]
fn a_location_rule_that_does_not_contain_the_file_is_not_recorded() {
    let dir = tempfile::tempdir().unwrap();
    // "frozen" is deliberately never created, so its currency proof
    // would fail too - but containment must be checked FIRST, so an
    // unrelated file must never even reach that check.
    let items = vec![location_item("loc3", TargetKind::Dir, "frozen")];

    assert!(stale_in_location(&items, "elsewhere/cli.rs", Some(dir.path())).is_empty());
}

/// The `Dir`-anchored content guard's own mirror of
/// `a_holding_content_check_that_blocks_is_not_recorded_as_stale`/
/// `a_holding_location_check_that_blocks_is_not_recorded_as_stale`: a
/// rule whose currency HOLDS (and therefore blocks) must never also show
/// up in the staleness sidecar.
#[test]
fn a_holding_dir_anchored_check_that_blocks_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("thor2")).unwrap();
    let items = vec![dir_item_with_check("d7", "thor2", "forbidden")];
    let content = "a line carrying the forbidden word";

    assert!(
        find_dir_content_violation(&items, "thor2/probe-scratch.md", content, Some(dir.path())).is_some(),
        "sanity: this must actually block"
    );
    assert!(stale_in_dir_content(&items, "thor2/probe-scratch.md", Some(dir.path())).is_empty());
}

/// Why: the staleness scan must check CONTAINMENT
/// before CURRENCY (the same deliberately-reversed order
/// `stale_in_location`'s own
/// `a_location_rule_that_does_not_contain_the_file_is_not_recorded` test
/// pins, mirrored here) - a file outside the protected directory must
/// never be recorded, even though the directory's own currency proof
/// would also fail.
#[test]
fn a_dir_anchored_rule_that_does_not_contain_the_file_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // "thor2" is deliberately never created, so its currency proof
    // would fail too - but containment must be checked FIRST, so an
    // unrelated file must never even reach that check.
    let items = vec![dir_item_with_check("d8", "thor2", "forbidden")];

    assert!(stale_in_dir_content(&items, "elsewhere/probe-scratch.md", Some(dir.path())).is_empty());
}

#[test]
fn a_check_is_put_in_plain_words() {
    let words = |check: Check| plain_check(&check);
    assert_eq!(
        words(Check::Absent { path: "NOTES.md".to_string(), literal: "forbidden".to_string() }),
        "the file NOTES.md must not contain 'forbidden'"
    );
    assert_eq!(words(Check::Contains { path: "a/b.md".to_string(), literal: "x".to_string() }), "the file a/b.md must contain 'x'");
    assert_eq!(
        words(Check::AbsentAll { path: "N.md".to_string(), literals: vec!["one".to_string(), "two".to_string()] }),
        "the file N.md must contain none of 'one', 'two'"
    );
    assert_eq!(words(Check::PathExists { path: "src/x.rs".to_string() }), "the file src/x.rs must exist");
    assert_eq!(words(Check::Forbidden { literals: vec!["--force".to_string()] }), "a call must not carry '--force'");
}
