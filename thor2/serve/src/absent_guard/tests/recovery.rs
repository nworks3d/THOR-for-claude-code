use super::*;

fn finding(id: &str) -> StaleFinding {
    StaleFinding {
        id: id.to_string(),
        outcome: StaleOutcome::Failed,
        check: "Absent { path: \"NOTES.md\", literal: \"TODO\" }".to_string(),
        file: "NOTES.md".to_string(),
    }
}

/// THE DEFECT, reported from a fresh session a proof that
/// once came out false was reported for hours after it had been fixed,
/// because nothing ever took the record back out.
#[test]
fn a_proof_that_healed_is_dropped_when_the_scan_sees_it_pass() {
    let seen = vec!["r1".to_string()];
    let recorded = record_stale_text(None, &[finding("r1")], &seen, 5).unwrap();
    assert!(recorded.contains("r1"), "fixture sanity");

    let cleared = record_stale_text(Some(&recorded), &[], &seen, 9)
        .expect("a scan that clears something must write the file");
    assert!(!cleared.contains("r1"), "a healed proof must not stay on file: {cleared}");
}

/// "Not looked at" is not "healthy". A pass that never examined an item
/// leaves its record alone, or a narrow scan would erase what a broad one
/// found.
#[test]
fn an_item_this_pass_never_looked_at_keeps_its_record() {
    let recorded = record_stale_text(None, &[finding("r1")], &["r1".to_string()], 5).unwrap();
    let after = record_stale_text(Some(&recorded), &[], &["other".to_string()], 9);
    assert!(after.is_none(), "nothing to add and nothing to drop means nothing to write");
}

#[test]
fn a_clean_scan_with_an_empty_file_still_writes_nothing() {
    assert!(record_stale_text(None, &[], &["r1".to_string()], 5).is_none());
}
