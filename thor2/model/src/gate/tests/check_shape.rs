use super::*;

// -------------------------------------------------------- ground 12

#[test]
fn a_report_with_a_check_is_refused() {
    let mut item = base(Kind::Report);
    item.falsifier = None;
    item.expires = Some("2027-01-01".to_string());
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("check"), "names the offending field: {}", err.problem);
}

#[test]
fn a_lookup_with_a_check_is_refused() {
    let mut item = base(Kind::Lookup);
    item.key = Some("release-checklist".to_string());
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    assert!(declare(&item).is_err());
}

#[test]
fn a_chunk_with_a_check_is_refused() {
    let mut item = base(Kind::Chunk);
    item.falsifier = None;
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    assert!(declare(&item).is_err());
}

#[test]
fn a_rule_with_a_check_is_accepted() {
    let mut item = base(Kind::Rule);
    // A path_exists check guards the path the rule is anchored to (A4).
    item.bindings = vec![Binding::Always, Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }];
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn an_orientation_with_a_check_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn a_rule_with_no_check_is_still_accepted() {
    // A check is optional even for a kind that can fire - unlike
    // falsifier (ground 10), which IS required for these two kinds.
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    assert!(item.check.is_none());
    assert!(declare(&item).is_ok());
}

// -------------------------------------------------------- ground 13

#[test]
fn a_check_with_an_empty_path_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::PathExists { path: "   ".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("path"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_check_with_an_empty_literal_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Contains { path: "README.md".to_string(), literal: "".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("literal"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_whitespace_only_literal_passes_the_shape_ground_and_a4_refuses_it_on_a_rule() {
    // Unlike the path above, a literal is content to search for
    // verbatim - a whitespace-only literal (a trailing-space check, an
    // exact indent) is a deliberate thing to look for, so the SHAPE ground
    // must NOT refuse it the way it refuses an empty-after-trim path.
    let check = Check::Contains { path: "README.md".to_string(), literal: "  ".to_string() };
    assert!(check_check(&check).is_ok(), "the shape ground accepts it");
    // A rule's tooth must be named in its own text (A4), and
    // no text can name whitespace: the one fix is to drop the check.
    let mut item = base(Kind::Orientation);
    item.check = Some(check);
    let err = declare(&naming(&item)).expect_err("A4: whitespace is never named");
    assert!(err.problem.contains("not named anywhere in the rule's own text"), "{}", err.problem);
    assert!(err.fix.contains("drop the check"), "{}", err.fix);
}
// -------------------------------------------------------- ground 14

#[test]
fn a_check_path_with_a_glob_star_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::PathExists { path: "src/*.rs".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("glob"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_check_path_with_a_glob_question_mark_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Contains { path: "src/main?.rs".to_string(), literal: "fn main".to_string() });
    assert!(declare(&item).is_err());
}

#[test]
fn a_check_path_without_a_glob_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Absent { path: "src/main.rs".to_string(), literal: "TODO".to_string() });
    assert!(declare(&naming(&item)).is_ok());
}

// -------------------------------------------------------- ground 26
//
// A check_path may now name a DIRECTORY as well as a file (see
// `Check::Absent`'s own doc comment on the two shapes) - refused here,
// purely lexically, when that directory is one of the filesystem's own
// roots, reusing the SAME closed list `check_target_binding` already
// applies to a `Dir` Target value (`anchor_shape::is_a_root_directory`),
// never a second, independently maintained one.

#[test]
fn a_check_path_naming_a_root_level_directory_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Absent { path: "/tmp".to_string(), literal: "danger".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("root-level"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_check_path_naming_an_ordinary_project_directory_is_accepted() {
    // THE FALSE REFUSAL THIS AVOIDS: ground 26 must refuse only the
    // closed list of filesystem-wide roots, never an ordinary project
    // directory that merely happens to hold more than one file - exactly
    // the shape the whole directory feature exists to accept.
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Absent { path: "P1-5/config".to_string(), literal: "danger".to_string() });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn a_path_exists_check_naming_a_root_level_directory_is_also_refused() {
    // Ground 26 is shared, unconditionally, by every path-carrying form
    // - proven again here, not just assumed, the same way ground 15's
    // own tests re-prove ground 13/14 for AbsentAll rather than trusting
    // the shared code path by inspection alone.
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::PathExists { path: "/var".to_string() });
    assert!(declare(&item).is_err());
}

// ------------------------------------- check_dir_check_path_exists
//
// The root-aware counterpart to `check_path`/ground 26 above (see that
// function's own doc comment for why it cannot live in `declare`'s pure
// validation): whether a check_path meant as a DIRECTORY actually
// resolves to a real, existing, non-root-level one. Exercised directly
// here, never through `declare`/`declare_in`: `declare` has no root at
// all to prove existence against, and `declare_in` (`model::store`) only
// ever calls this once it has ALREADY confirmed the path is a directory
// - see that function's own doc comment for exactly why "missing" is
// reachable here but not through that wiring.

#[test]
fn check_dir_check_path_exists_accepts_a_real_existing_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("config")).unwrap();
    assert!(check_dir_check_path_exists("config", dir.path()).is_ok());
}

#[test]
fn check_dir_check_path_exists_refuses_a_directory_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let err = check_dir_check_path_exists("never-created", dir.path()).unwrap_err();
    assert!(err.problem.contains("does not exist"), "names what is wrong: {}", err.problem);
}

#[test]
fn check_dir_check_path_exists_refuses_an_existing_file_the_same_way_as_a_missing_directory() {
    // A file is not a directory, whatever its name suggests: this
    // function's whole contract is "does this name a usable directory",
    // so an existing FILE is refused exactly like a path that is not
    // there at all, never silently accepted as though it were the
    // classic single-file check_path shape - that leniency belongs to
    // `check_path`/`declare`, never to this function.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("calibrate.cfg"), b"fan_speed: 100").unwrap();
    assert!(check_dir_check_path_exists("calibrate.cfg", dir.path()).is_err());
}

#[test]
fn check_dir_check_path_exists_refuses_a_root_level_directory() {
    let dir = tempfile::tempdir().unwrap();
    let err = check_dir_check_path_exists("/tmp", dir.path()).unwrap_err();
    assert!(err.problem.contains("root-level"), "names what is wrong: {}", err.problem);
}

// -------------------------------------------------------- ground 15
//
// AbsentAll's own validation: the path rule is shared unconditionally
// with the other three forms
// `check_check` now extracts `path` through a second match arm added
// for this variant), and the literal LIST gets its own two refusals no
// single-literal form needed - an empty list, and an empty entry inside
// an otherwise non-empty one.

// GROUND 18 - a literal that cannot prove anything. The two acceptance
// tests below matter more than the refusal: they pin the exact line, and
// a naive length rule would break both.

/// Why: a check whose literal is in nearly every
/// file. It would always hold, never report, and look exactly like
/// protection - worse than no check, because with no check you at least
/// know you have nothing.
#[test]
fn a_check_on_a_short_ordinary_fragment_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Contains { path: "src/lib.rs".to_string(), literal: "fn".to_string() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("fn"), "names the literal: {}", err.problem);
}

/// Why: refusing the single most valuable literal
/// this system has. A typography rule IS a set of one-character
/// literals, so any rule phrased as "too short to be distinctive" would
/// refuse the clearest real use there is.
#[test]
fn a_single_punctuation_character_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Absent { path: "docs/STYLE.md".to_string(), literal: "\u{2014}".to_string() });
    assert!(declare(&naming(&item)).is_ok());
}

/// Why: the SHAPE ground refusing a deliberate
/// whitespace check. A trailing space or an exact indent is a real thing
/// to search for, as `check_single_literal`'s own doc comment already
/// says. A4 refuses it on a rule (nothing names whitespace),
/// which is a different ground with its own fix.
#[test]
fn a_whitespace_literal_is_still_accepted_by_the_shape_ground() {
    let check = Check::Absent { path: "docs/STYLE.md".to_string(), literal: " \n".to_string() };
    assert!(check_check(&check).is_ok());
    let mut item = base(Kind::Orientation);
    item.check = Some(check);
    assert!(declare(&naming(&item)).unwrap_err().problem.contains("not named anywhere"));
}
/// Why: one useless member letting a whole set
/// hold forever. The rule applies per entry, not just to a single
/// literal.
#[test]
fn one_useless_entry_refuses_the_whole_set() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec!["\u{2014}".to_string(), "if".to_string()],
    });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("if"), "names the offending entry: {}", err.problem);
}

#[test]
fn an_absent_all_check_with_an_empty_literal_list_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec![] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("empty"), "names what is wrong: {}", err.problem);
}

#[test]
fn an_absent_all_check_with_an_empty_literal_inside_the_list_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec!["\u{2014}".to_string(), "".to_string()],
    });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("empty"), "names what is wrong: {}", err.problem);
}

#[test]
fn an_absent_all_check_with_an_empty_path_is_refused() {
    // Same path rule as the other three forms, proven again for
    // AbsentAll specifically since `check_check` now extracts `path`
    // through its own match arm for this variant.
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll { path: "   ".to_string(), literals: vec!["TODO".to_string()] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("path"), "names what is wrong: {}", err.problem);
}

#[test]
fn an_absent_all_check_path_with_a_glob_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll { path: "src/*.rs".to_string(), literals: vec!["TODO".to_string()] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("glob"), "names what is wrong: {}", err.problem);
}

#[test]
fn an_absent_all_check_with_a_single_non_empty_literal_is_accepted() {
    // A list of one is not itself a refusal ground - the SET form used
    // with exactly one literal is an unusual way to write what Absent
    // already says, not a malformed request.
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec!["TODO".to_string()] });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn an_absent_all_check_with_several_non_empty_literals_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec![
            "\u{2014}".to_string(),
            "\u{2013}".to_string(),
            "\u{2212}".to_string(),
            "\u{2018}".to_string(),
            "\u{2019}".to_string(),
            "\u{2026}".to_string(),
        ],
    });
    assert!(declare(&naming(&item)).is_ok());
}

// -------------------------------------------------------- ground 17
//
// Forbidden's own validation: no path rule at all - Forbidden has no
// path field to validate in the first place (see its own doc comment on
// `Check`) - only the literal LIST rule it shares with AbsentAll via
// `check_literal_list`: an empty list, and an empty entry inside an
// otherwise non-empty one.

#[test]
fn a_forbidden_check_with_an_empty_literal_list_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Forbidden { literals: vec![] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("empty"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_forbidden_check_with_an_empty_literal_inside_the_list_is_refused() {
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Forbidden { literals: vec!["\u{2014}".to_string(), "".to_string()] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("empty"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_forbidden_check_with_a_single_non_empty_literal_is_accepted() {
    // A list of one is not itself a refusal ground - the SET form used
    // with exactly one literal is an unusual way to write a fact with
    // no set at all, not a malformed request.
    let mut item = base(Kind::Orientation);
    item.check = Some(Check::Forbidden { literals: vec!["TODO".to_string()] });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn a_forbidden_check_with_several_non_empty_literals_is_accepted() {
    // The concrete case this variant exists for: the owner's typography
    // rule, six literals, one check, no file to anchor any of them to.
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.check = Some(Check::Forbidden {
        literals: vec![
            "\u{2014}".to_string(),
            "\u{2013}".to_string(),
            "\u{2212}".to_string(),
            "\u{2018}".to_string(),
            "\u{2019}".to_string(),
            "\u{2026}".to_string(),
        ],
    });
    assert!(declare(&naming(&item)).is_ok());
}

// -------------------------------------------- ground 9 (check half)

#[test]
fn a_revise_that_drops_the_check_is_refused() {
    let mut existing = base(Kind::Orientation);
    existing.check = Some(Check::PathExists { path: "README.md".to_string() });

    let mut updated = existing.clone();
    updated.check = None;

    let err = revise(&existing, &updated).unwrap_err();
    assert!(err.problem.contains("check"), "names the dropped field: {}", err.problem);
}

#[test]
fn a_revise_that_changes_the_check_form_is_accepted() {
    // Only a total removal (Some -> None) is a drop; swapping which
    // check form is carried is an ordinary correction, exactly like
    // changing a Target's value is for bindings.
    let mut existing = base(Kind::Orientation);
    existing.check = Some(Check::PathExists { path: "README.md".to_string() });

    let mut updated = existing.clone();
    updated.check = Some(Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() });

    assert!(revise(&existing, &updated).is_ok());
}

#[test]
fn a_revise_that_swaps_a_path_carrying_check_for_a_path_less_forbidden_one_is_accepted() {
    // The same "swap forms, not a drop" rule as the test just above,
    // proven again across the one boundary that is new here: FROM a
    // form that carries a path TO one that carries none at all.
    // `revise`'s ground-9 comparison must see this as an ordinary
    // correction, not as `check` silently vanishing.
    let mut existing = base(Kind::Orientation);
    existing.check =
        Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec!["TODO".to_string()] });

    let mut updated = existing.clone();
    updated.check = Some(Check::Forbidden { literals: vec!["TODO".to_string()] });

    assert!(revise(&existing, &updated).is_ok());
}
