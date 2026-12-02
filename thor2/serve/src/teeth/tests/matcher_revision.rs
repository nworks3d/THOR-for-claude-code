//! Tests of the matcher revision.

use super::*;

// ------------------------------------------------------ the matcher revision

/// Run `body` with this thread's matcher revision standing in for `rev`.
fn under_matcher(rev: &str, body: impl FnOnce()) {
    MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = Some(rev.to_string()));
    body();
    MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = None);
}

/// A comment, a blank line or a reindent is no change of behaviour and must
/// not make every verdict look old; a changed line of code is one.
#[test]
fn the_matcher_revision_follows_code_not_comments() {
    let base = "fn refuses(x: &str) -> bool {\n    x.contains(\"--force\")\n}\n";
    let commented = "// Whether x is refused.\nfn refuses(x: &str) -> bool {\r\n\n        x.contains(\"--force\")   \n}\n// end\n";
    let changed = "fn refuses(x: &str) -> bool {\n    x.contains(\"--force-with-lease\")\n}\n";
    assert_eq!(matcher_rev_of(&[base]), matcher_rev_of(&[commented]));
    assert_ne!(matcher_rev_of(&[base]), matcher_rev_of(&[changed]));
    assert_ne!(matcher_rev_of(&[base, "x"]), matcher_rev_of(&["x", base]), "the order of the sources counts");
    assert_eq!(matcher_rev_of(&[base]).len(), 12);
    assert_eq!(matcher_rev(), matcher_rev(), "one build, one revision");
}

/// Every verdict a trial writes names the matcher that decided it.
#[test]
fn a_verdict_records_the_matcher_that_decided_it() {
    let fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    let t = fx.write(&item);
    assert_eq!(t.record.as_ref().unwrap().fields().matcher_rev, Some(matcher_rev()));
    under_matcher("old-matcher", || {
        let t = fx.write(&item);
        assert_eq!(t.record.as_ref().unwrap().fields().matcher_rev.as_deref(), Some("old-matcher"));
    });
}

/// A verdict an older matcher wrote is found, and stops being found once
/// this build has written its own.
#[test]
fn a_verdict_from_an_older_matcher_is_due_to_be_tried_again() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    assert!(!decided_by_older_matcher(&fx.store, "fp"), "no verdict at all is not an old one");
    assert_eq!(decided_by(&fx.store, "fp"), None);
    under_matcher("old-matcher", || {
        let r = fx.retest("fp");
        apply(&mut fx.store, &r, retest_actor()).unwrap();
    });
    assert_eq!(decided_by(&fx.store, "fp"), Some(Some("old-matcher".to_string())));
    assert!(decided_by_older_matcher(&fx.store, "fp"));
    let r = fx.retest("fp");
    apply(&mut fx.store, &r, retest_actor()).unwrap();
    assert_eq!(decided_by(&fx.store, "fp"), Some(Some(matcher_rev())));
    assert!(!decided_by_older_matcher(&fx.store, "fp"));
}

/// How a verdict now compares with the one a rule holds.
#[test]
fn a_verdict_is_compared_by_its_class() {
    use model::store::CurrentVerdict as Old;
    let rule_now = Maintenance::Rule { check: Check::Forbidden { literals: vec!["--force".to_string()] }, proven: false };
    let note_now = Maintenance::Note { because: "no tooth holds".to_string() };
    let agent_now = Maintenance::NeedsAgent("fix it".to_string());
    let blocked_now = Maintenance::Blocked(Blocker::WorkingTreeDiffers { path: "NOTES.md".to_string() });
    let undecided = Old::Undecided { why: "never tried".to_string() };

    assert_eq!(change_of(&Old::RuleWired, &rule_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::RuleProven, &rule_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::Note, &note_now), Some(Change::Unchanged));
    assert_eq!(change_of(&Old::Note, &rule_now), Some(Change::Promote));
    assert_eq!(change_of(&Old::RuleWired, &note_now), Some(Change::Demote));
    assert_eq!(change_of(&Old::RuleProven, &note_now), Some(Change::Demote));
    assert_eq!(change_of(&Old::RuleWired, &agent_now), Some(Change::Unresolved));
    assert_eq!(change_of(&Old::Note, &blocked_now), Some(Change::Unresolved));
    assert_eq!(change_of(&undecided, &rule_now), None, "no verdict, nothing to compare");
}

/// `compare` skips nothing that holds a verdict, writes nothing, and reports
/// a rule this build decides the same as unchanged; a rule with no verdict is
/// left to a plain retest.
#[test]
fn compare_tries_a_decided_rule_again_and_writes_nothing() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), None);
    fx.legacy(&item);
    let corpus = Corpus::load(&fx.store);
    assert!(compare(&fx.store, Some(&fx.db), "fp", &corpus).unwrap().is_none(), "no verdict yet");
    under_matcher("old-matcher", || {
        let r = fx.retest("fp");
        apply(&mut fx.store, &r, retest_actor()).unwrap();
    });
    let before = fx.store.get_all_events().unwrap().len();
    let compared = compare(&fx.store, Some(&fx.db), "fp", &corpus).unwrap().expect("it holds a verdict");
    assert_eq!(compared.change, Change::Unchanged);
    assert_eq!(compared.old_rev.as_deref(), Some("old-matcher"));
    assert_eq!(fx.store.get_all_events().unwrap().len(), before, "compare writes nothing");
}

/// A requires check that answers with the absolute-path token is tried with a
/// real absolute path as the answer, and is stored as a rule.
#[test]
fn a_requires_trial_accepts_the_absolute_path_answer() {
    let fx = Fx::new();
    let token = model::shell::ABSOLUTE_PATH_ANSWER.to_string();
    let item = rule(
        "agent-names-a-folder",
        "An Agent brief must name the absolute path of the folder the helper works in.",
        vec![cmd("Agent")],
        Some(Check::Requires { when: "Agent".to_string(), required: vec![token.clone()], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
    let shell_item = rule(
        "tar-names-a-folder",
        "tar must be told an absolute path to extract into.",
        vec![cmd("tar")],
        Some(Check::Requires { when: "tar".to_string(), required: vec![token], exempt: Vec::new() }),
        None,
    );
    let t = fx.write(&shell_item);
    assert!(matches!(t.outcome, Outcome::Rule { .. }), "{:?}\n{}", t.outcome, receipt(&t));
}

/// The matcher revision is a hash of `MATCHER_SOURCES`, so a production file
/// split off `model/src/shell/`, `serve/src/rank/` or `serve/src/guard_verdict/`
/// and left out of that list would change what a call is refused for without
/// changing the revision. Every non-test `.rs` file in those folders must be named there.
#[test]
fn every_matcher_file_on_disk_is_in_the_matcher_sources() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let list = include_str!("../matcher.rs");
    let mut missing = Vec::new();
    for (folder, include_prefix) in [
        ("../model/src/shell", "../../../model/src/shell/"),
        ("src/rank", "../rank/"),
        ("src/guard_verdict", "../guard_verdict/"),
    ] {
        for entry in std::fs::read_dir(manifest.join(folder)).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let is_test_file = name == "tests.rs" || name.ends_with("_tests.rs");
            if path.is_dir() || path.extension().is_none_or(|e| e != "rs") || is_test_file {
                continue;
            }
            if !list.contains(&format!("include_str!(\"{include_prefix}{name}\")")) {
                missing.push(format!("{folder}/{name}"));
            }
        }
    }
    assert!(missing.is_empty(), "add these files to MATCHER_SOURCES in serve/src/teeth/matcher.rs: {missing:?}");
}
