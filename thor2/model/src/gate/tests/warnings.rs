use super::*;

// ------------------------------------------------------ write-time warnings
//
// Everything below tests `warnings`/`falsifier_warnings`/`check_warnings`,
// never the private helpers directly - the same convention every test
// above this section already follows for `declare`/`revise`/`build_check`.
// No test here needs `declare` to also pass first: `warnings` is meant to
// stand on its own, and several cases below deliberately build an item
// `declare` would refuse for an unrelated reason, to prove this never
// panics or gives a confusing answer on one.

// --------------------------------------------- falsifier restates the text

/// Why: the degenerate case of a falsifier left
/// stale after the text it guards changed - here, never rewritten at
/// all. A falsifier that is word-for-word the text can never be false
/// while the text is true, so it can never do a falsifier's one job.
#[test]
fn a_falsifier_identical_to_the_text_is_warned() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "the release checklist lives in RELEASE.md".to_string();
    item.falsifier = Some("the release checklist lives in RELEASE.md".to_string());
    let warnings = falsifier_warnings(&item);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].problem.contains("RELEASE.md"), "names the falsifier: {:?}", warnings[0]);
}

/// The realistic shape of the same defect: a falsifier reordered around
/// the text's own words rather than left byte-identical, which is what a
/// falsifier that was never really rewritten actually looks like in
/// practice.
#[test]
fn a_falsifier_that_only_reorders_the_texts_own_words_is_warned() {
    let mut item = base(Kind::Orientation);
    item.text = "the release checklist lives in RELEASE.md".to_string();
    item.falsifier = Some("the release checklist RELEASE.md lives".to_string());
    assert_eq!(falsifier_warnings(&item).len(), 1);
}

/// THE CASE THIS MUST NEVER MISFIRE ON: the default falsifier/text pair
/// (`base`, above) that every other gate test builds on. If this
/// warning ever fired on it, it would be noise on the single most common
/// fixture in this whole suite - exactly the "cries wolf" failure mode
/// the task that built this warning was told to avoid above all else.
#[test]
fn a_falsifier_that_names_something_the_text_does_not_is_not_warned() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    assert_eq!(item.text, "do the thing");
    assert_eq!(item.falsifier.as_deref(), Some("the thing turns out to have already been done"));
    assert!(falsifier_warnings(&item).is_empty());
}

/// A handful of the real falsifiers already used elsewhere in this test
/// file, none of which may ever be flagged - a second, broader proof
/// that a genuine contrastive falsifier (the only kind ground 10 wants)
/// passes clean.
#[test]
fn other_real_falsifiers_already_used_in_this_file_are_never_warned() {
    for falsifier in [
        "the next force-push to main lands clean with nobody reverting it",
        "this incident happens again within a week",
    ] {
        let mut item = base(Kind::Rule);
        item.bindings = vec![Binding::Always];
        item.falsifier = Some(falsifier.to_string());
        assert!(falsifier_warnings(&item).is_empty(), "must not warn on: {falsifier}");
    }
}

/// Why: firing on a single coincidentally shared
/// word. "changes" appears in both, and would be a 100% overlap if the
/// evidence threshold did not first require at least three significant
/// words in the falsifier itself.
#[test]
fn a_short_falsifier_below_the_evidence_threshold_is_not_warned() {
    let mut item = base(Kind::Orientation);
    item.text = "the value changes daily".to_string();
    item.falsifier = Some("it changes".to_string());
    assert!(falsifier_warnings(&item).is_empty());
}

/// Only a Rule/Orientation is ever served at a gate where a stale
/// falsifier matters (`Kind::can_fire`) - the same gating ground 10
/// itself uses. A Report may carry a falsifier-shaped field but it is
/// never what stands between a stale claim and a reader.
#[test]
fn a_report_with_a_duplicate_falsifier_is_not_warned_only_rule_and_orientation_are() {
    let mut item = base(Kind::Report);
    item.text = "do the thing".to_string();
    item.falsifier = Some("do the thing".to_string());
    item.expires = Some("2027-01-01".to_string());
    assert!(falsifier_warnings(&item).is_empty());
}

/// Defensive: `warnings`/`falsifier_warnings` must stay safe to call on
/// an item `declare` would separately refuse for missing a falsifier
/// (ground 10) - never panic, just report nothing about a field that
/// is not there.
#[test]
fn an_item_with_no_falsifier_produces_no_falsifier_warning() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.falsifier = None;
    assert!(falsifier_warnings(&item).is_empty());
}

// ------------------------------------------------------- short check literal

#[test]
fn a_short_ordinary_literal_is_warned() {
    let check = Check::Contains { path: "README.md".to_string(), literal: "index".to_string() };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].problem.contains("index"), "names the literal: {:?}", warnings[0]);
}

#[test]
fn a_seven_character_ordinary_literal_is_warned() {
    let check = Check::Contains { path: "README.md".to_string(), literal: "lookups".to_string() };
    assert_eq!(check_warnings(&check).len(), 1);
}

/// THE BOUNDARY: the task's own threshold is "shorter than 8 characters"
/// - exactly 8 must already be on the safe side of it.
#[test]
fn an_eight_character_ordinary_literal_is_not_warned() {
    let check = Check::Contains { path: "README.md".to_string(), literal: "function".to_string() };
    assert!(check_warnings(&check).is_empty());
}

/// Why: warning on the single most valuable literal
/// this system has. Mirrors `a_single_punctuation_character_is_accepted`
/// (ground 18) - a typography rule is a set of one-character literals,
/// and this warning must never treat the shortest of them as a smell.
#[test]
fn a_single_punctuation_character_literal_is_never_warned_for_length() {
    let check = Check::Absent { path: "docs/STYLE.md".to_string(), literal: "\u{2014}".to_string() };
    assert!(check_warnings(&check).is_empty());
}

/// Mirrors `a_whitespace_literal_is_still_accepted` (ground 13): a
/// trailing-space or exact-indent check is deliberate content, never a
/// smell just because it is short.
#[test]
fn a_whitespace_literal_is_never_warned_for_length() {
    let check = Check::Absent { path: "docs/STYLE.md".to_string(), literal: " \n".to_string() };
    assert!(check_warnings(&check).is_empty());
}

#[test]
fn a_long_distinctive_literal_is_not_warned() {
    let check = Check::Contains { path: "guard.rs".to_string(), literal: "additionalContext".to_string() };
    assert!(check_warnings(&check).is_empty());
}

// --------------------------------------------------- filename/literal overlap

/// THE CONCRETE REAL EXAMPLE: "RELEASE" checked for inside
/// RELEASE-CHECKLIST.md. Also short enough (7 characters) to trip the
/// length smell above at the same time - both fire, independently and
/// correctly, on the one literal that is weak both ways.
#[test]
fn a_literal_matching_a_filename_token_is_warned() {
    let check =
        Check::Contains { path: "docs/RELEASE-CHECKLIST.md".to_string(), literal: "RELEASE".to_string() };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.problem.contains("filename")), "{warnings:?}");
    assert!(
        warnings.iter().any(|w| w.problem.contains("characters")),
        "the same literal is also short: {warnings:?}"
    );
}

/// The filename smell in isolation, on a literal long enough (12
/// characters) that the length smell stays silent - proves the two
/// warnings are independent signals, not one disguised as two.
#[test]
fn a_literal_matching_a_filename_token_alone_is_warned_once() {
    let check = Check::Contains {
        path: "docs/CONTRIBUTING-CHECKLIST.md".to_string(),
        literal: "CONTRIBUTING".to_string(),
    };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].problem.contains("filename"), "{:?}", warnings[0]);
}

/// The whole-stem shape: no single filename token equals the literal,
/// but the literal, punctuation stripped, equals the whole stem.
#[test]
fn a_literal_matching_the_whole_filename_stem_is_warned() {
    let check = Check::Contains {
        path: "docs/RELEASE-CHECKLIST.md".to_string(),
        literal: "ReleaseChecklist".to_string(),
    };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].problem.contains("filename"), "{:?}", warnings[0]);
}

/// Why: reading a DIRECTORY segment as if it were
/// the filename. Only the file's own base name counts - "settings.md"
/// here, never the "configuration" directory it sits in.
#[test]
fn a_literal_matching_only_a_directory_segment_is_not_warned() {
    let check =
        Check::Contains { path: "configuration/settings.md".to_string(), literal: "configuration".to_string() };
    assert!(check_warnings(&check).is_empty());
}

/// Sanity: an unrelated, long, ordinary literal trips neither smell.
#[test]
fn a_literal_unrelated_to_the_filename_is_not_warned() {
    let check = Check::Contains { path: "LICENSE.md".to_string(), literal: "copyleft".to_string() };
    assert!(check_warnings(&check).is_empty());
}

#[test]
fn a_check_with_no_smell_produces_no_warnings() {
    let check = Check::Contains {
        path: "docs/ARCHITECTURE.md".to_string(),
        literal: "must never accept a partial write".to_string(),
    };
    assert!(check_warnings(&check).is_empty());
}

// ------------------------------------------------- warnings by check variant

#[test]
fn path_exists_never_produces_a_literal_warning() {
    let check = Check::PathExists { path: "RELEASE-CHECKLIST.md".to_string() };
    assert!(check_warnings(&check).is_empty());
}

/// `Absent` shares its match arm with `Contains` in `check_warnings` -
/// proven separately so a future split of that arm cannot silently drop
/// coverage for this variant.
#[test]
fn absent_gets_the_same_warnings_as_contains() {
    let check = Check::Absent { path: "README.md".to_string(), literal: "index".to_string() };
    assert_eq!(check_warnings(&check).len(), 1);
}

/// `Forbidden` carries no path at all (see `Check::Forbidden`'s own doc
/// comment) - proves the short-literal warning still fires, and that
/// nothing here panics for lack of a path to compare against.
#[test]
fn forbidden_gets_the_short_literal_warning_but_never_a_filename_warning() {
    let check = Check::Forbidden { literals: vec!["bad".to_string()] };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].problem.contains("characters"), "{:?}", warnings[0]);
}

/// Why: one weak literal in a set hiding behind
/// stronger ones. Every offending entry must be named, not just the
/// first - mirrors `one_useless_entry_refuses_the_whole_set` (ground 18)
/// for the refusal side.
#[test]
fn absent_all_warns_once_per_offending_literal() {
    let check = Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec!["bad".to_string(), "wrong".to_string(), "a genuinely distinctive phrase".to_string()],
    };
    let warnings = check_warnings(&check);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.problem.contains("bad")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.problem.contains("wrong")), "{warnings:?}");
}

// ---------------------------------------------------------- warnings(item)

/// The one entry point a caller needs, combining both classes - proves
/// `warnings` actually calls both halves rather than just one of them.
#[test]
fn warnings_combines_falsifier_and_check_warnings() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "the release checklist lives in RELEASE.md".to_string();
    item.falsifier = Some("the release checklist RELEASE.md lives".to_string());
    item.check = Some(Check::Contains { path: "README.md".to_string(), literal: "index".to_string() });

    let warnings = warnings(&item);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.problem.contains("falsifier")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.problem.contains("check literal")), "{warnings:?}");
}

#[test]
fn warnings_is_empty_for_a_clean_item() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.check = Some(Check::Contains {
        path: "docs/ARCHITECTURE.md".to_string(),
        literal: "must never accept a partial write".to_string(),
    });
    assert!(warnings(&item).is_empty());
}

/// THE CORE DESIGN PROPERTY: a warning never blocks. An item that trips
/// a warning must still pass `declare` cleanly - if this ever failed, a
/// `Warning` would have quietly become a second `Refusal`.
#[test]
fn declare_still_succeeds_on_an_item_that_produces_warnings() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Contains { path: "README.md".to_string(), literal: "index".to_string() });

    assert!(declare(&naming(&item)).is_ok(), "a warning must never turn into a refusal");
    assert!(!check_warnings(item.check.as_ref().unwrap()).is_empty(), "the fixture must actually warn");
}
