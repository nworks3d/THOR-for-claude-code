use super::*;

#[test]
fn opposing_literals_finds_the_shared_literal_between_contains_and_absent() {
    let a = contains("LICENSE", "GPLv3");
    let b = absent("LICENSE", "GPLv3");
    assert_eq!(opposing_literals(&a, &b), vec!["GPLv3".to_string()]);
    // Unordered: the reverse pairing must find the identical opposition.
    assert_eq!(opposing_literals(&b, &a), vec!["GPLv3".to_string()]);
}

#[test]
fn opposing_literals_is_empty_for_different_literals() {
    let a = contains("LICENSE", "GPLv3");
    let b = absent("LICENSE", "MIT");
    assert!(opposing_literals(&a, &b).is_empty());
}

#[test]
fn opposing_literals_finds_the_shared_literal_against_an_absent_all_set() {
    let a = contains("STYLE.md", "TODO");
    let b = absent_all("STYLE.md", &["FIXME", "TODO"]);
    assert_eq!(opposing_literals(&a, &b), vec!["TODO".to_string()]);
}

#[test]
fn opposing_literals_is_empty_for_two_positive_checks() {
    // Both require the literal PRESENT: nothing here ever requires it
    // absent, so there is nothing to oppose, regardless of whether the
    // literals match.
    let a = contains("LICENSE", "GPLv3");
    let b = contains("LICENSE", "GPLv3");
    assert!(opposing_literals(&a, &b).is_empty());
}

#[test]
fn opposing_literals_is_empty_for_path_exists_against_anything() {
    let a = Check::PathExists { path: "LICENSE".to_string() };
    let b = absent("LICENSE", "GPLv3");
    assert!(opposing_literals(&a, &b).is_empty());
}

#[test]
fn opposing_literals_comparison_is_case_sensitive_and_exact() {
    // Why: a case-folded or substring comparison
    // would refuse two checks anchored to literals that merely look
    // alike, never the same literal at all.
    let a = contains("LICENSE", "GPLv3");
    let b = absent("LICENSE", "gplv3");
    assert!(opposing_literals(&a, &b).is_empty(), "different case is a different literal, never merged");
}

#[test]
fn check_opposition_refuses_and_names_the_rival() {
    let item_check = contains("LICENSE", "GPLv3");
    let rival_check = absent("LICENSE", "GPLv3");
    let err = check_opposition(&item_check, "rival-id", "the rival's own text", &rival_check).unwrap_err();
    assert!(err.problem.contains("rival-id"), "must name the rival's id: {err}");
    assert!(err.problem.contains("the rival's own text"), "must quote the rival's own text: {err}");
    assert!(
        err.fix.to_lowercase().contains("correct one of the two"),
        "must say to correct one of the two rather than store both: {err}"
    );
}

#[test]
fn check_opposition_accepts_a_non_opposing_pair() {
    let item_check = contains("LICENSE", "GPLv3");
    let rival_check = absent("LICENSE", "MIT");
    assert!(check_opposition(&item_check, "rival-id", "the rival's own text", &rival_check).is_ok());
}
