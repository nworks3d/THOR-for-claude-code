use super::*;

// ----------------------------------------------------------- build_check
//
// This is the one place the decision is tested. The MCP tool wiring and the
// clap flag wiring keep their OWN tests only for what is specific to them
// (the tool-argument wiring and the flag wiring), never a second copy of the
// pure-function cases below.
//
// `literals` (the fourth, set-form parameter) is `vec![]` throughout this
// first block: these are exactly the pre-existing cases, updated only to
// call through the now four-parameter signature - see `build_check_
// single_literal_forms_are_unaffected_by_the_new_list_parameter` below
// for the single test that pins this regression-freeness directly.

#[test]
fn build_check_with_all_three_absent_is_none() {
    assert_eq!(build_check(None, None, None, vec![]), Ok(None));
}

#[test]
fn build_check_accepts_path_exists() {
    let check = build_check(Some("path_exists"), Some("README.md".to_string()), None, vec![]).unwrap();
    assert_eq!(check, Some(Check::PathExists { path: "README.md".to_string() }));
}

#[test]
fn build_check_accepts_contains() {
    let check =
        build_check(Some("contains"), Some("LICENSE".to_string()), Some("GPLv3".to_string()), vec![]).unwrap();
    assert_eq!(check, Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }));
}

#[test]
fn build_check_accepts_absent() {
    let check =
        build_check(Some("absent"), Some("config.toml".to_string()), Some("TODO".to_string()), vec![]).unwrap();
    assert_eq!(check, Some(Check::Absent { path: "config.toml".to_string(), literal: "TODO".to_string() }));
}

#[test]
fn build_check_refuses_check_kind_without_check_path() {
    let err = build_check(Some("path_exists"), None, None, vec![]).unwrap_err();
    assert!(err.contains("check_path"), "{err}");
}

#[test]
fn build_check_refuses_contains_without_check_literal() {
    let err = build_check(Some("contains"), Some("README.md".to_string()), None, vec![]).unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
}

#[test]
fn build_check_refuses_absent_without_check_literal() {
    let err = build_check(Some("absent"), Some("README.md".to_string()), None, vec![]).unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
}

#[test]
fn build_check_refuses_path_exists_with_a_check_literal() {
    let err = build_check(Some("path_exists"), Some("README.md".to_string()), Some("GPLv3".to_string()), vec![])
        .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("path_exists"), "{err}");
}

#[test]
fn build_check_refuses_check_path_with_no_check_kind() {
    let err = build_check(None, Some("README.md".to_string()), None, vec![]).unwrap_err();
    assert!(err.contains("check_kind"), "{err}");
}

#[test]
fn build_check_refuses_check_literal_with_no_check_kind() {
    let err = build_check(None, None, Some("GPLv3".to_string()), vec![]).unwrap_err();
    assert!(err.contains("check_kind"), "{err}");
}

#[test]
fn build_check_refuses_an_unknown_check_kind_name() {
    let err = build_check(Some("bogus"), Some("README.md".to_string()), None, vec![]).unwrap_err();
    assert!(err.contains("bogus"), "{err}");
}

/// THE PROPERTY THE TESTS ABOVE ALREADY PROVE INDIVIDUALLY, PINNED HERE
/// DIRECTLY IN ONE PLACE: the three
/// original forms (none, path_exists, contains, absent) must accept and
/// refuse exactly what they always did, now that the signature carries a
/// fourth, `absent_all`-only parameter alongside them.
#[test]
fn build_check_single_literal_forms_are_unaffected_by_the_new_list_parameter() {
    assert_eq!(build_check(None, None, None, vec![]), Ok(None));
    assert_eq!(
        build_check(Some("path_exists"), Some("README.md".to_string()), None, vec![]),
        Ok(Some(Check::PathExists { path: "README.md".to_string() }))
    );
    assert_eq!(
        build_check(Some("contains"), Some("LICENSE".to_string()), Some("GPLv3".to_string()), vec![]),
        Ok(Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }))
    );
    assert_eq!(
        build_check(Some("absent"), Some("config.toml".to_string()), Some("TODO".to_string()), vec![]),
        Ok(Some(Check::Absent { path: "config.toml".to_string(), literal: "TODO".to_string() }))
    );
}

// ------------------------------------------------- build_check: absent_all
//
// The set form's own argument-shape rules, mirroring the single-literal
// section above one refusal ground at a time - each test named after the
// exact defect it prevents, this module's own doctrine.

#[test]
fn build_check_accepts_absent_all_with_a_single_literal() {
    // A list of one is not itself a refusal ground - see check_check's
    // own ground 15 tests for the same acceptance one layer down.
    let check =
        build_check(Some("absent_all"), Some("docs/STYLE.md".to_string()), None, vec!["TODO".to_string()])
            .unwrap();
    assert_eq!(check, Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec!["TODO".to_string()] }));
}

#[test]
fn build_check_accepts_absent_all_with_the_real_typography_rule_literal_set() {
    // The concrete case this whole feature exists for: the owner's
    // typography rule forbids six punctuation characters as ONE rule,
    // not six near-duplicate items - see `Check::AbsentAll`'s own doc
    // comment and this task's own report.
    let literals: Vec<String> = vec![
        "\u{2014}".to_string(), // em dash
        "\u{2013}".to_string(), // en dash
        "\u{2212}".to_string(), // minus glyph
        "\u{2018}".to_string(), // curly single quote (open)
        "\u{2019}".to_string(), // curly single quote (close)
        "\u{2026}".to_string(), // ellipsis glyph
    ];
    let check =
        build_check(Some("absent_all"), Some("docs/STYLE.md".to_string()), None, literals.clone()).unwrap();
    assert_eq!(check, Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals }));
}

#[test]
fn build_check_refuses_absent_all_with_no_check_literals() {
    // Caught HERE, at the argument-shape layer - see build_check's own
    // doc comment for why an empty list is refused at this layer rather
    // than left solely to check_check's (content-level) ground 15.
    let err = build_check(Some("absent_all"), Some("docs/STYLE.md".to_string()), None, vec![]).unwrap_err();
    assert!(err.contains("check_literals"), "names the missing field: {err}");
    assert!(err.contains("absent_all"), "{err}");
}

#[test]
fn build_check_refuses_absent_all_given_a_single_check_literal_instead_of_a_list() {
    let err = build_check(
        Some("absent_all"),
        Some("docs/STYLE.md".to_string()),
        Some("TODO".to_string()),
        vec![],
    )
    .unwrap_err();
    assert!(err.contains("check_literals"), "names the field to use instead: {err}");
    assert!(err.contains("absent_all"), "{err}");
}

#[test]
fn build_check_refuses_check_literals_given_to_contains_instead_of_check_literal() {
    let err = build_check(
        Some("contains"),
        Some("README.md".to_string()),
        None,
        vec!["GPLv3".to_string()],
    )
    .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("contains"), "{err}");
}

#[test]
fn build_check_refuses_check_literals_given_to_absent_instead_of_check_literal() {
    let err = build_check(
        Some("absent"),
        Some("config.toml".to_string()),
        None,
        vec!["TODO".to_string()],
    )
    .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("absent"), "{err}");
}

#[test]
fn build_check_refuses_path_exists_with_check_literals() {
    let err = build_check(
        Some("path_exists"),
        Some("README.md".to_string()),
        None,
        vec!["GPLv3".to_string()],
    )
    .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("path_exists"), "{err}");
}

#[test]
fn build_check_refuses_giving_both_check_literal_and_check_literals_together() {
    // Why: a caller naming both a single literal AND
    // a set at once has a self-contradictory request - silently picking
    // one and ignoring the other would be exactly the kind of guessing
    // this gate refuses everywhere else.
    let err = build_check(
        Some("absent_all"),
        Some("docs/STYLE.md".to_string()),
        Some("TODO".to_string()),
        vec!["FIXME".to_string()],
    )
    .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("check_literals"), "{err}");
}

#[test]
fn build_check_refuses_both_literal_forms_together_even_with_no_check_kind_at_all() {
    // The "both given" refusal fires unconditionally, before check_kind
    // is even inspected - proven separately from the case above (which
    // names a real check_kind) so a future reordering of these checks
    // cannot accidentally make the both-given refusal depend on kind
    // being present first.
    let err =
        build_check(None, None, Some("TODO".to_string()), vec!["FIXME".to_string()]).unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("check_literals"), "{err}");
}

#[test]
fn build_check_refuses_check_literals_with_no_check_kind() {
    let err = build_check(None, None, None, vec!["GPLv3".to_string()]).unwrap_err();
    assert!(err.contains("check_kind"), "{err}");
}

// -------------------------------------------------- build_check: forbidden
//
// The path-less SET form's own argument-shape rules. Mirrors the
// absent_all section above one refusal ground at a time, plus the one
// ground unique to this kind: unlike every other kind, `forbidden`
// REFUSES a check_path rather than requiring one - each test below is
// named after the exact defect it prevents, this module's own doctrine.

#[test]
fn build_check_accepts_forbidden_with_a_single_literal_and_no_path() {
    // THE CORE NEW CAPABILITY: every other check_kind refuses a missing
    // check_path (see build_check_refuses_check_kind_without_check_path
    // above) - forbidden is the one kind where OMITTING check_path is
    // the correct, accepted shape.
    let check = build_check(Some("forbidden"), None, None, vec!["TODO".to_string()]).unwrap();
    assert_eq!(check, Some(Check::Forbidden { literals: vec!["TODO".to_string()] }));
}

/// THE CASE THIS FORM WAS BUILT FOR, a swarm was
/// spawned without the field naming a cheap model, twenty-four times over,
/// and no check could see it - forgetting leaves no fragment to catch.
#[test]
fn build_check_accepts_a_conditional_pair() {
    let check = build_check(
        Some("requires"),
        None,
        None,
        vec!["agent(".to_string(), "model:".to_string()],
    )
    .unwrap();
    assert_eq!(
        check,
        Some(Check::Requires { when: "agent(".to_string(), required: vec!["model:".to_string()], exempt: Vec::new() })
    );
}

#[test]
fn a_conditional_check_needs_a_trigger_and_at_least_one_answer() {
    assert!(build_check(Some("requires"), None, None, vec!["agent(".to_string()]).is_err());
    // and several answers are the point: "name a model" is satisfied by
    // any of the cheap ones, so a rule accepting only one would refuse
    // the other.
    let many = build_check(
        Some("requires"),
        None,
        None,
        vec!["Agent".to_string(), "haiku".to_string(), "sonnet".to_string()],
    )
    .unwrap();
    assert_eq!(
        many,
        Some(Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        })
    );
}

/// The same word twice can never refuse anything: the trigger would
/// always satisfy its own requirement.
#[test]
fn a_conditional_check_refuses_the_same_literal_twice() {
    assert!(build_check(
        Some("requires"),
        None,
        None,
        vec!["agent(".to_string(), "agent(".to_string()]
    )
    .is_err());
}

#[test]
fn a_conditional_check_carries_no_path() {
    assert!(build_check(
        Some("requires"),
        Some("src/main.rs".to_string()),
        None,
        vec!["a".to_string(), "b".to_string()]
    )
    .is_err());
}

#[test]
fn build_check_accepts_forbidden_with_the_real_typography_rule_literal_set() {
    // The concrete case this whole variant exists for: the owner's
    // typography rule forbids six punctuation characters as ONE rule,
    // with no file to anchor any of them to - see `Check::Forbidden`'s
    // own doc comment and this task's own report. Same literal set as
    // `build_check_accepts_absent_all_with_the_real_typography_rule_
    // literal_set` above, this time with no check_path at all.
    let literals: Vec<String> = vec![
        "\u{2014}".to_string(), // em dash
        "\u{2013}".to_string(), // en dash
        "\u{2212}".to_string(), // minus glyph
        "\u{2018}".to_string(), // curly single quote (open)
        "\u{2019}".to_string(), // curly single quote (close)
        "\u{2026}".to_string(), // ellipsis glyph
    ];
    let check = build_check(Some("forbidden"), None, None, literals.clone()).unwrap();
    assert_eq!(check, Some(Check::Forbidden { literals }));
}

#[test]
fn build_check_refuses_forbidden_with_no_check_literals() {
    let err = build_check(Some("forbidden"), None, None, vec![]).unwrap_err();
    assert!(err.contains("check_literals"), "names the missing field: {err}");
    assert!(err.contains("forbidden"), "{err}");
}

#[test]
fn build_check_refuses_forbidden_given_a_single_check_literal_instead_of_a_list() {
    let err = build_check(Some("forbidden"), None, Some("TODO".to_string()), vec![]).unwrap_err();
    assert!(err.contains("check_literals"), "names the field to use instead: {err}");
    assert!(err.contains("forbidden"), "{err}");
}

#[test]
fn build_check_refuses_forbidden_given_a_check_path() {
    // THE GROUND UNIQUE TO THIS KIND: forbidden carries no path at all
    // (see `Check::Forbidden`'s own doc comment) - a supplied check_path
    // must be refused by name, never silently accepted and dropped.
    let err = build_check(Some("forbidden"), Some("docs/STYLE.md".to_string()), None, vec!["TODO".to_string()])
        .unwrap_err();
    assert!(err.contains("check_path"), "names the offending field: {err}");
    assert!(err.contains("forbidden"), "{err}");
}

#[test]
fn build_check_refuses_giving_both_check_literal_and_check_literals_to_forbidden() {
    let err = build_check(
        Some("forbidden"),
        None,
        Some("TODO".to_string()),
        vec!["FIXME".to_string()],
    )
    .unwrap_err();
    assert!(err.contains("check_literal"), "{err}");
    assert!(err.contains("check_literals"), "{err}");
}

#[test]
fn build_check_single_literal_and_absent_all_forms_are_unaffected_by_forbidden() {
    // Mirrors build_check_single_literal_forms_are_unaffected_by_the_
    // new_list_parameter above: every kind that existed before
    // `forbidden` must accept and refuse exactly what it always did,
    // now that a fifth, path-less kind sits alongside them.
    assert_eq!(build_check(None, None, None, vec![]), Ok(None));
    assert_eq!(
        build_check(Some("path_exists"), Some("README.md".to_string()), None, vec![]),
        Ok(Some(Check::PathExists { path: "README.md".to_string() }))
    );
    assert_eq!(
        build_check(Some("contains"), Some("LICENSE".to_string()), Some("GPLv3".to_string()), vec![]),
        Ok(Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }))
    );
    assert_eq!(
        build_check(Some("absent"), Some("config.toml".to_string()), Some("TODO".to_string()), vec![]),
        Ok(Some(Check::Absent { path: "config.toml".to_string(), literal: "TODO".to_string() }))
    );
    assert_eq!(
        build_check(Some("absent_all"), Some("docs/STYLE.md".to_string()), None, vec!["TODO".to_string()]),
        Ok(Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec!["TODO".to_string()] }))
    );
}
