//! The two tracks at the write: the functions are tried here
//! directly, each tooth red AND green. None of them is a ground yet, so
//! nothing here goes through `declare` or `revise`.

use super::*;
use crate::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use intent::Action;

fn rule(text: &str, bindings: Vec<Binding>, check: Option<Check>) -> Item {
    Item {
        id: "two-tracks".to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: None,
        project: None,
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some("the fixture turns out to be wrong".to_string()),
        check,
    }
}

fn command(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn path(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Path, value: value.to_string() }
}

fn forbidden(literals: &[&str]) -> Option<Check> {
    Some(Check::Forbidden { literals: literals.iter().map(|l| l.to_string()).collect() })
}

const FORCE_PUSH: &str = "Never run `git push --force` on main.";

// ------------------------------------------------------ literal_is_named

#[test]
fn g6_1_a_literal_inside_a_backtick_span_is_named() {
    let text = "Never run `diskpart clean` on the data disk.";
    assert!(literal_is_named(text, "clean"));
    assert!(literal_is_named(text, "diskpart clean"));
    assert!(!literal_is_named(text, "zqxj-never-typed"), "a literal the text never speaks about");
    assert!(!literal_is_named("Never repartition the data disk.", "clean"));
}

#[test]
fn g6_1_a_glyph_is_named_by_its_code_point() {
    let text = "Never write an em dash (U+2014) into any file.";
    assert!(literal_is_named(text, "\u{2014}"));
    assert!(literal_is_named("never write an em dash (u+2014) anywhere", "\u{2014}"), "case does not matter");
    assert!(literal_is_named("Never write \u{2014} anywhere.", "\u{2014}"), "the glyph itself names it too");
    assert!(!literal_is_named(text, "\u{2013}"), "U+2014 does not name the en dash");
    assert!(!literal_is_named("Never write U+20140 anywhere.", "\u{2014}"), "a longer code point is another one");
    // The same boundary on a literal of four characters or more, where the
    // whole-word rule for short literals no longer applies.
    assert!(literal_is_named("Close with end U+2500.", "end \u{2500}"));
    assert!(!literal_is_named("Close with end U+25001.", "end \u{2500}"), "U+25001 is another code point");
    assert!(!literal_is_named("Never write an em dash into any file.", "\u{2014}"), "the name of the glyph is prose");
}

#[test]
fn g6_1_a_short_literal_must_stand_as_a_whole_word() {
    assert!(!literal_is_named("Always pass --all to git fetch.", "-a"), "'-a' is never named by '--all'");
    assert!(literal_is_named("Tag every release annotated: `git tag -a v1 -m msg`.", "-a"));
    assert!(!literal_is_named("Watch for the ghost of a call.", "gh"));
    assert!(literal_is_named("Use gh for pull requests.", "gh"));
}

#[test]
fn case_and_whitespace_never_decide_whether_a_literal_is_named() {
    assert!(literal_is_named("Never run   GIT PUSH\n --FORCE on main.", "git push --force"));
    assert!(literal_is_named(FORCE_PUSH, "git  push\t--force"));
    assert!(!literal_is_named("Never run git pull --force on main.", "git push --force"));
}

#[test]
fn an_empty_literal_is_never_named() {
    assert!(!literal_is_named(FORCE_PUSH, ""));
    assert!(!literal_is_named(FORCE_PUSH, "   "));
}

#[test]
fn g6_4_a_mixed_literal_is_named_by_its_ascii_runs_and_code_points_in_order() {
    let literal = "\u{2500}\u{2500} end";
    assert!(literal_is_named("Close each block with U+2500 U+2500 end.", literal));
    assert!(literal_is_named("Close each block with u+2500u+2500 end.", literal), "space between is optional");
    assert!(literal_is_named("Close each block with \u{2500}\u{2500} end.", literal), "as written");
    assert!(!literal_is_named("Close each block with end.", literal), "the ASCII run alone never names it");
    assert!(!literal_is_named("Close each block with end U+2500 U+2500.", literal), "out of order");
    assert!(!literal_is_named("Close each block with U+2500 end.", literal), "one code point missing");
}

// --------------------------------------------- check_names_its_literals

#[test]
fn r8_19_an_invented_literal_is_refused_in_these_words() {
    let item = rule("Never repartition the data disk.", vec![command("diskpart")], forbidden(&["zqxj-never-typed"]));
    assert_eq!(unnamed_literals(&item), vec!["zqxj-never-typed".to_string()]);
    let refusal = check_names_its_literals(&item, None).unwrap_err();
    assert_eq!(
        refusal.problem,
        "this check's literal 'zqxj-never-typed' is not named anywhere in the rule's own text - a rule's tooth has \
             to say in its own words what it refuses"
    );
    assert_eq!(refusal.fix, "put it in the text, or drop the check");

    let named = rule("Never run `diskpart clean` on the data disk.", vec![command("diskpart")], forbidden(&["clean"]));
    assert_eq!(check_names_its_literals(&named, None), Ok(()));
    assert!(unnamed_literals(&named).is_empty());
}

#[test]
fn g6_1_a_set_kind_needs_every_literal_named() {
    let all = rule(FORCE_PUSH, vec![command("git push")], forbidden(&["--force"]));
    assert_eq!(check_names_its_literals(&all, None), Ok(()));

    let one_missing = rule(FORCE_PUSH, vec![command("git push")], forbidden(&["--force", "--mirror"]));
    assert_eq!(unnamed_literals(&one_missing), vec!["--mirror".to_string()]);
    let refusal = check_names_its_literals(&one_missing, None).unwrap_err();
    assert!(refusal.problem.contains("literal '--mirror' is not named"), "{}", refusal.problem);
    assert!(!refusal.problem.contains("'--force'"), "a named literal is never listed: {}", refusal.problem);

    let absent_all = |literals: &[&str]| {
        rule(
            "Keep TODO and FIXME out of docs/release.md.",
            vec![path("docs/release.md")],
            Some(Check::AbsentAll {
                path: "docs/release.md".to_string(),
                literals: literals.iter().map(|l| l.to_string()).collect(),
            }),
        )
    };
    assert_eq!(check_names_its_literals(&absent_all(&["TODO", "FIXME"]), None), Ok(()));
    let refusal = check_names_its_literals(&absent_all(&["TODO", "XXX", "HACK"]), None).unwrap_err();
    assert!(refusal.problem.contains("literals 'XXX', 'HACK' are not named"), "{}", refusal.problem);
    assert_eq!(refusal.fix, "put them in the text, or drop the check");
}

#[test]
fn contains_and_absent_need_their_literal_named() {
    let contains = |text: &str| {
        rule(
            text,
            vec![path("src/main.rs")],
            Some(Check::Contains { path: "src/main.rs".to_string(), literal: "fn main".to_string() }),
        )
    };
    assert!(check_names_its_literals(&contains("Log every request at info level."), None).is_err());
    assert_eq!(check_names_its_literals(&contains("Keep `fn main` in src/main.rs."), None), Ok(()));

    let absent = |text: &str| {
        rule(
            text,
            vec![path("deploy.sh")],
            Some(Check::Absent { path: "deploy.sh".to_string(), literal: "--no-verify".to_string() }),
        )
    };
    assert!(check_names_its_literals(&absent("Never skip the hooks in deploy.sh."), None).is_err());
    assert_eq!(check_names_its_literals(&absent("Never pass --no-verify in deploy.sh."), None), Ok(()));
}

#[test]
fn a_requires_trigger_is_an_anchor_or_named_and_every_answer_is_named() {
    let requires = |text: &str, bindings: Vec<Binding>, when: &str, required: &[&str]| {
        rule(
            text,
            bindings,
            Some(Check::Requires {
                when: when.to_string(),
                required: required.iter().map(|r| r.to_string()).collect(),
                exempt: Vec::new(),
            }),
        )
    };
    let tag = "Tag every release annotated: `git tag -a v1 -m msg`.";
    assert_eq!(check_names_its_literals(&requires(tag, vec![command("git tag")], "git tag", &["-a"]), None), Ok(()));
    let refusal =
        check_names_its_literals(&requires(tag, vec![command("git tag")], "git tag", &["-a", "-s"]), None).unwrap_err();
    assert!(refusal.problem.contains("literal '-s' is not named"), "{}", refusal.problem);

    let inner = "Always pass compose.dev.yml when you run ssh with -p my-dev.";
    assert_eq!(
        check_names_its_literals(&requires(inner, vec![command("ssh")], "-p my-dev", &["compose.dev.yml"]), None),
        Ok(())
    );
    let unnamed_trigger = requires("Always pass compose.dev.yml over ssh.", vec![command("ssh")], "-p my-dev", &["compose.dev.yml"]);
    assert_eq!(unnamed_literals(&unnamed_trigger), vec!["-p my-dev".to_string()]);
    let refusal = check_names_its_literals(&unnamed_trigger, None).unwrap_err();
    assert!(
        refusal.problem.contains("trigger '-p my-dev' is neither one of the rule's own command anchors nor named"),
        "{}",
        refusal.problem
    );

    let star = |text: &str| requires(text, vec![command("mkdir")], "/thor*", &["-p"]);
    assert_eq!(check_names_its_literals(&star("Create every /thor folder with mkdir -p."), None), Ok(()));
    assert_eq!(unnamed_literals(&star("Create every scratch folder with mkdir -p.")), vec!["/thor*".to_string()]);
}

#[test]
fn a_path_exists_check_needs_its_path_to_be_an_anchor() {
    let check = Some(Check::PathExists { path: "deploy/prod.env".to_string() });
    let bound = rule("Never edit the production env file.", vec![path("deploy/prod.env")], check.clone());
    assert_eq!(check_names_its_literals(&bound, None), Ok(()));
    let elsewhere = rule("Never edit deploy/prod.env by hand.", vec![path("deploy/other.env")], check);
    let refusal = check_names_its_literals(&elsewhere, None).unwrap_err();
    assert!(refusal.problem.contains("path 'deploy/prod.env' is not one of the rule's own path or dir anchors"));
    assert!(refusal.fix.contains("anchor the rule to 'deploy/prod.env'"), "{}", refusal.fix);
}

#[test]
fn a_glyph_is_shown_by_its_code_point_never_as_the_glyph() {
    let item = rule("Never write a dash into any file.", vec![Binding::Always], forbidden(&["\u{2014}"]));
    let refusal = check_names_its_literals(&item, None).unwrap_err();
    assert!(refusal.problem.contains("'U+2014'"), "{}", refusal.problem);
    assert!(!refusal.problem.contains('\u{2014}') && !refusal.fix.contains('\u{2014}'));
    assert!(refusal.fix.contains("named by its code point"), "{}", refusal.fix);
    let named = rule("Never write an em dash (U+2014) into any file.", vec![Binding::Always], forbidden(&["\u{2014}"]));
    assert_eq!(check_names_its_literals(&named, None), Ok(()));
}

#[test]
fn f18_a_literal_too_long_to_name_gets_a_shorter_one_proposed() {
    // Thirty box-drawing glyphs: naming them takes 209 characters.
    let line = "\u{2500}".repeat(30);
    assert!(naming_cost(&line) > A4_NAMING_BUDGET);
    let item = rule("Never draw a rule line in the log.", vec![Binding::Always], forbidden(&[&line]));
    let refusal = check_names_its_literals(&item, None).unwrap_err();
    assert!(refusal.fix.contains("use the shorter literal"), "{}", refusal.fix);
    let shorter = shorter_literal(&line, None).expect("a run of the line fits");
    assert!(naming_cost(&shorter) <= A4_NAMING_BUDGET && shorter.chars().count() >= 6, "{shorter:?}");
    assert!(line.contains(&shorter));

    // A contains literal of 130 plain characters: the proposal is the
    // longest run that fits and occurs once in the file.
    let literal = format!("{}{}", "header ".repeat(10), "x".repeat(60));
    let file = format!("header header header\n{literal}\nfooter\n");
    let shorter = shorter_literal(&literal, Some(&file)).expect("a run of it occurs once");
    assert!(shorter.chars().count() <= A4_NAMING_BUDGET);
    assert_eq!(file.matches(shorter.as_str()).count(), 1, "{shorter:?}");
    // When the whole literal occurs twice, no run of it occurs once.
    let twice = format!("{literal}\n{literal}\n");
    assert_eq!(shorter_literal(&literal, Some(&twice)), None);

    // Green: a literal that fits the budget gets no proposal at all.
    assert_eq!(shorter_literal("--force", None), None);
    let short = rule("Never draw a line.", vec![Binding::Always], forbidden(&["zqxj-never-typed"]));
    assert!(!check_names_its_literals(&short, None).unwrap_err().fix.contains("shorter literal"));
}

// -------------------------------------------------------- teeth_candidates

fn values(item: &Item) -> Vec<(String, CandidateSource)> {
    teeth_candidates(item).into_iter().map(|c| (c.value, c.source)).collect()
}

#[test]
fn g6_3_the_force_push_text_gives_its_span_its_flag_and_its_anchor() {
    let item = rule(FORCE_PUSH, vec![command("git push")], None);
    assert_eq!(
        values(&item),
        vec![
            ("git push --force".to_string(), CandidateSource::Backtick),
            ("--force".to_string(), CandidateSource::Flag),
            ("git push".to_string(), CandidateSource::Anchor(TargetKind::Command)),
        ]
    );
    let plain = rule("Keep commit subjects under 60 characters.", vec![Binding::Moment(Action::Commit)], None);
    assert_eq!(values(&plain), Vec::new(), "nothing to build a tooth from");
}

#[test]
fn a_quote_opens_only_at_the_start_of_a_word() {
    let item = rule("Never 'git push' until the owner's go, and don't guess 'ab'.", vec![], None);
    assert_eq!(values(&item), vec![("git push".to_string(), CandidateSource::Quoted)]);
    let long = format!("Say \"{}\" once.", "word ".repeat(30).trim_end());
    assert_eq!(values(&rule(&long, vec![], None)), Vec::new(), "a quoted span over 120 characters");
    let double = rule("Run \"make release\" from the top.", vec![], None);
    assert_eq!(values(&double), vec![("make release".to_string(), CandidateSource::Quoted)]);
}

#[test]
fn flags_and_paths_are_read_as_tokens() {
    let item = rule(
        "Pass -a and --sort=-creatordate; keep docs/a.md, C:/data/x and \\\\nas\\share in sync - en/of never, -5 never.",
        vec![],
        None,
    );
    assert_eq!(
        values(&item),
        vec![
            ("-a".to_string(), CandidateSource::Flag),
            ("--sort".to_string(), CandidateSource::Flag),
            ("docs/a.md".to_string(), CandidateSource::Path),
            ("C:/data/x".to_string(), CandidateSource::Path),
            ("\\\\nas\\share".to_string(), CandidateSource::Path),
        ]
    );
}

#[test]
fn only_command_path_and_dir_anchors_are_candidates() {
    let item = rule(
        "A plain sentence.",
        vec![
            path("docs/a.md"),
            Binding::Target { kind: TargetKind::Dir, value: "deploy".to_string() },
            Binding::Target { kind: TargetKind::Host, value: "nas".to_string() },
            Binding::Target { kind: TargetKind::Symbol, value: "main".to_string() },
            Binding::Moment(Action::Push),
        ],
        None,
    );
    assert_eq!(
        values(&item),
        vec![
            ("docs/a.md".to_string(), CandidateSource::Anchor(TargetKind::Path)),
            ("deploy".to_string(), CandidateSource::Anchor(TargetKind::Dir)),
        ]
    );
}

// ------------------------------------------------------ weakenings_widened

fn labels(found: &[Weakening]) -> Vec<&'static str> {
    found.iter().map(|w| w.label).collect()
}

#[test]
fn a_candidate_leaving_the_text_is_a_weakening_even_on_a_light_rule_with_no_check() {
    let before = rule(FORCE_PUSH, vec![command("git push")], None);
    let mut after = before.clone();
    after.text = "Never rewrite shared history.".to_string();
    assert!(weakenings(&before, &after).is_empty(), "the old list never saw it");
    let found = weakenings_widened(&before, &after);
    assert_eq!(labels(&found), vec!["text candidate removed"]);
    assert_eq!(
        found[0].problem,
        "this revise removes 'git push --force', '--force' from the text, and THOR builds teeth from it"
    );

    // A swapped flag is a candidate leaving too.
    after.text = "Never run `git push --dry-run` on main.".to_string();
    assert_eq!(labels(&weakenings_widened(&before, &after)), vec!["text candidate removed"]);

    // Green: a text edit that keeps every candidate.
    after.text = "Never, ever run `git push --force` on main.".to_string();
    assert!(weakenings_widened(&before, &after).is_empty());
}

#[test]
fn an_anchor_removed_or_replaced_is_a_weakening_even_on_a_light_rule() {
    let before = rule(FORCE_PUSH, vec![command("git push"), Binding::Moment(Action::Push)], None);
    let mut after = before.clone();
    after.bindings = vec![command("git pull"), Binding::Moment(Action::Push)];
    assert_eq!(labels(&weakenings_widened(&before, &after)), vec!["binding removed"]);
    after.bindings = vec![Binding::Moment(Action::Push)];
    assert_eq!(labels(&weakenings_widened(&before, &after)), vec!["binding removed"]);

    // Green: adding an anchor, and removing a moment from a light rule.
    after.bindings = vec![command("git push"), command("git pull"), Binding::Moment(Action::Push)];
    assert!(weakenings_widened(&before, &after).is_empty());
    after.bindings = vec![command("git push")];
    assert!(weakenings_widened(&before, &after).is_empty());
}

#[test]
fn severity_lowered_is_a_weakening_on_every_rule() {
    let mut before = rule(FORCE_PUSH, vec![command("git push")], None);
    before.severity = Some(Severity::HouseStyle);
    let mut after = before.clone();
    after.severity = None;
    assert!(weakenings(&before, &after).is_empty(), "the old list never saw a light one");
    assert_eq!(labels(&weakenings_widened(&before, &after)), vec!["severity cleared"]);
    after.severity = Some(Severity::Costly);
    assert!(weakenings_widened(&before, &after).is_empty(), "raising it is no weakening");
}

#[test]
fn d16_a_kind_change_to_report_takes_the_rule_off_the_rule_track() {
    let before = rule(FORCE_PUSH, vec![command("git push")], None);
    let mut after = before.clone();
    after.kind = Kind::Report;
    let found = weakenings_widened(&before, &after);
    assert_eq!(labels(&found), vec!["taken off the rule track"]);
    assert!(found[0].problem.contains("into a report, which is never tried and never fires"), "{}", found[0].problem);
    after.kind = Kind::Orientation;
    assert!(weakenings_widened(&before, &after).is_empty(), "an orientation is still on the rule track");
}

#[test]
fn the_widened_list_keeps_every_old_weakening_once() {
    let mut before = rule(FORCE_PUSH, vec![command("git push")], forbidden(&["--force"]));
    before.severity = Some(Severity::Irreversible);
    let mut after = before.clone();
    after.check = None;
    after.severity = Some(Severity::Costly);
    after.bindings = vec![command("git pull")];
    after.project = Some("demo".to_string());
    let old = weakenings(&before, &after);
    let widened = weakenings_widened(&before, &after);
    for w in &old {
        assert_eq!(widened.iter().filter(|x| x.label == w.label).count(), 1, "{} listed once", w.label);
        assert!(widened.contains(w), "{} keeps its own words", w.label);
    }
    assert_eq!(labels(&widened), vec!["check cleared", "severity lowered", "binding removed", "scope narrowed"]);

    // Checked, and the check changed.
    let mut changed = before.clone();
    changed.check = forbidden(&["--force", "--mirror"]);
    assert_eq!(labels(&weakenings_widened(&before, &changed)), vec!["check changed"]);
}

#[test]
fn tags_falsifier_and_a_non_firing_kind_widen_nothing() {
    let before = rule(FORCE_PUSH, vec![command("git push")], forbidden(&["--force"]));
    let mut after = before.clone();
    after.tags = vec!["gotcha".to_string()];
    after.falsifier = Some("another falsifier".to_string());
    assert!(weakenings_widened(&before, &after).is_empty());

    let mut report = rule("An evaluation of demo that mentioned `git push --force`.", vec![], None);
    report.kind = Kind::Report;
    let mut rewritten = report.clone();
    rewritten.text = "An evaluation of demo.".to_string();
    assert!(weakenings_widened(&report, &rewritten).is_empty(), "a report was never on the rule track");
}

// ------------------------------------------ the grounds of the two tracks

/// K14: an `answer-guard:<entry>` tag names where a rule about
/// what gets SAID is enforced; it answers no teeth question and settles
/// nothing - whether the entry it names exists or not. The gate stores
/// it like any other tag, and no reader of a teeth answer sees one in it.
#[test]
fn answer_guard_tag_settles_nothing() {
    let tag = format!("{}no-such-entry", crate::store::ANSWER_GUARD_TAG_PREFIX);
    assert_eq!(crate::store::teeth_answer(&tag), None, "not an answer to the teeth question");
    assert_eq!(command_teeth_answer(&tag), None);

    let mut item = base_rule();
    item.text = "Every answer to the owner opens with a one-line summary.".to_string();
    item.severity = Some(Severity::Costly);
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }];
    item.falsifier = Some("An answer without a summary line cost the owner nothing.".to_string());
    item.tags = vec![tag];
    declare(&item).expect("the tag is an ordinary tag to the gate");
    assert_eq!(teeth_reason_tag(&item), None, "no reason stands in for a verdict, and this is not even a reason");
    // Beside a check that refuses it is no contradiction either: it never
    // claimed that nothing can catch the rule's mistake.
    let mut checked = item.clone();
    checked.text = "Every answer opens with a summary; README.md never says `no summary needed`.".to_string();
    checked.check = Some(Check::Absent { path: "README.md".to_string(), literal: "no summary needed".to_string() });
    declare(&checked).expect("an answer-guard tag beside a refusing check is not a contradiction");
}

/// A project-scoped rule with no binding yet (ground 19 refuses a global
/// rule anchored to a source file, which is not what these test).
fn base_rule() -> Item {
    let mut item = rule("do the thing", Vec::new(), None);
    item.project = Some("demo".to_string());
    item
}

fn force_push(text: &str) -> Item {
    let mut item = base_rule();
    item.text = text.to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
    item.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    item
}

/// R8.19 (A4 on declare): a check whose literal the text never names is
/// refused, with the sentence and the one fix; the same rule naming it
/// passes. The contains arm the same way.
#[test]
fn a4_refuses_a_declare_whose_literal_the_text_does_not_name() {
    let mut diskpart = base_rule();
    diskpart.text = "Never repartition the data disk.".to_string();
    diskpart.severity = Some(Severity::Irreversible);
    diskpart.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "diskpart".to_string() }];
    diskpart.check = Some(Check::Forbidden { literals: vec!["zqxj-never-typed".to_string()] });
    let err = declare(&diskpart).unwrap_err();
    assert!(err.problem.contains("'zqxj-never-typed' is not named anywhere in the rule's own text"), "{}", err.problem);
    assert!(err.problem.contains("a rule's tooth has to say in its own words what it refuses"), "{}", err.problem);
    assert_eq!(err.fix, "put it in the text, or drop the check");
    diskpart.text = "Never run `diskpart clean` on the data disk.".to_string();
    diskpart.check = Some(Check::Forbidden { literals: vec!["clean".to_string()] });
    declare(&diskpart).expect("G8.4: named in the text");

    let mut logging = base_rule();
    logging.text = "Log every request at info level.".to_string();
    logging.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/main.rs".to_string() }];
    logging.check = Some(Check::Contains { path: "src/main.rs".to_string(), literal: "fn main".to_string() });
    assert!(declare(&logging).unwrap_err().problem.contains("'fn main' is not named"));
}

/// A new rule that is too long AND whose check names a literal its text does not hold is
/// told both at once, not one per call.
#[test]
fn a_declare_with_two_problems_is_told_both_in_one_refusal() {
    let mut item = force_push(&format!("Never rewrite shared history on main. {}", "It breaks every clone. ".repeat(14)));
    assert!(item.text.chars().count() > 300);
    item.check = Some(Check::Forbidden { literals: vec!["zqxj-never-typed".to_string()] });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("more than one problem"), "{}", err.problem);
    assert!(err.problem.contains("300") && err.problem.contains("'zqxj-never-typed' is not named"), "{}", err.problem);
    assert!(err.fix.contains("put it in the text, or drop the check"), "{}", err.fix);
}

/// A4 on revise (K23): a write that CHANGES the check to an unnamed
/// literal is refused; a write that leaves an old failure alone (a tag,
/// an unrelated text edit, a pin) is not; a text change that unnames a
/// literal that was named is refused with its own words (R8.13).
#[test]
fn a4_on_revise_refuses_only_a_write_that_touches_the_check_or_its_naming() {
    let named = force_push("Never run `git push --force` on main.");
    let mut changed = named.clone();
    changed.check = Some(Check::Forbidden { literals: vec!["--mirror".to_string()] });
    assert!(a4_ground(Some(&named), &changed, None).unwrap_err().problem.contains("'--mirror' is not named"));

    let mut unnamed_now = named.clone();
    unnamed_now.text = "Never rewrite shared history.".to_string();
    let err = a4_ground(Some(&named), &unnamed_now, None).unwrap_err();
    assert!(err.problem.contains("the check's literal '--force' is no longer named in the text"), "{}", err.problem);

    // A pre-existing failure: an unrelated change lands.
    let mut old = force_push("Never rewrite shared history.");
    old.tags = vec!["legacy".to_string()];
    let mut tagged = old.clone();
    tagged.tags.push("gotcha".to_string());
    a4_ground(Some(&old), &tagged, None).expect("a tag change leaves the check and its naming alone");
    let mut pinned = old.clone();
    pinned.bindings.push(Binding::Always);
    a4_ground(Some(&old), &pinned, None).expect("a pin leaves the check and its naming alone");
    let mut edited = old.clone();
    edited.text = "Never rewrite shared history on main.".to_string();
    a4_ground(Some(&old), &edited, None).expect("an unrelated text edit is no new failure");
    // Green: naming it settles it.
    let mut fixed = old.clone();
    fixed.text = "Never rewrite shared history with --force.".to_string();
    a4_ground(Some(&old), &fixed, None).expect("named now");
}

/// THE NOTE TRACK: a `teeth:note` item carries no check - on declare and
/// on revise (R8.20's gate half).
#[test]
fn a_note_label_together_with_a_check_is_refused_on_declare_and_revise() {
    let mut note = force_push("Never run `git push --force` on main.");
    note.check = None;
    note.tags = vec![crate::store::TEETH_NOTE_TAG.to_string()];
    declare(&note).expect("a note without a check is fine");
    let mut hung = note.clone();
    hung.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let err = declare(&hung).unwrap_err();
    assert!(err.problem.contains("an item on the note track carries no check"), "{}", err.problem);
    assert!(err.fix.contains("write it through remember/revise so THOR can try the new one"), "{}", err.fix);
    let err = revise(&note, &hung).unwrap_err();
    assert!(err.problem.contains("an item on the note track carries no check"), "{}", err.problem);
}

/// R8.23 and D16: each widened weakening needs a because, on a rule with
/// no check and no severity too.
#[test]
fn each_widened_weakening_needs_a_because() {
    let mut before = force_push("Never run `git push --force` on main.");
    before.check = None;
    before.severity = Some(Severity::Costly);
    let mut text_gone = before.clone();
    text_gone.text = "Never rewrite shared history.".to_string();
    let mut anchor_replaced = before.clone();
    anchor_replaced.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git fetch".to_string() }];
    let mut lowered = before.clone();
    lowered.severity = Some(Severity::HouseStyle);
    let mut reported = before.clone();
    reported.kind = Kind::Report;
    reported.bindings = vec![];
    for (label, updated) in [
        ("text candidate removed", &text_gone),
        ("binding removed", &anchor_replaced),
        ("severity lowered", &lowered),
        ("taken off the rule track", &reported),
    ] {
        let found = weakenings_widened(&before, updated);
        assert!(found.iter().any(|w| w.label == label), "{label}: {found:?}");
        let err = revise_weakening(&before, updated, None).expect_err(label);
        assert!(err.problem.contains("with no `because`"), "{label}: {}", err.problem);
        revise_weakening(&before, updated, Some("fixture: the rule really changed")).expect(label);
    }
    let err = revise_weakening(&before, &text_gone, None).unwrap_err();
    assert!(err.problem.contains("removes 'git push --force', '--force' from the text, and THOR builds teeth from it"), "{}", err.problem);
}

/// Every code the refusal table must carry a row for is listed once.
#[test]
fn the_two_track_ground_codes_are_distinct() {
    let mut codes = TWO_TRACK_GROUND_CODES.to_vec();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), TWO_TRACK_GROUND_CODES.len());
}

// D7 (revise gate)

const SHORT_PATH_TEXT: &str = "The dashboard render is guarded by server/test/dashboard-render.test.js only.";

/// a path only shortened (its directory prefix
/// dropped), on a note that never had a tooth, was refused for a missing
/// `because`.
#[test]
fn a_path_only_shortened_is_not_a_removal() {
    let mut before = rule(SHORT_PATH_TEXT, vec![command("node --test")], forbidden(&["--wipe"]));
    before.text = SHORT_PATH_TEXT.to_string();
    before.check = None;
    let mut after = before.clone();
    after.text = "The dashboard render is guarded by test/dashboard-render.test.js only.".to_string();
    assert!(weakenings_widened(&before, &after).is_empty(), "{:?}", weakenings_widened(&before, &after));
    // The same in the other direction and with the other slash.
    after.text = r"The dashboard render is guarded by server\test\dashboard-render.test.js only.".to_string();
    assert!(weakenings_widened(&before, &after).is_empty(), "{:?}", weakenings_widened(&before, &after));
}

#[test]
fn a_path_that_really_leaves_is_still_a_removal_on_a_rule_with_a_tooth() {
    let mut before = rule(SHORT_PATH_TEXT, vec![command("node --test")], None);
    before.tags = vec![crate::store::TEETH_WIRED_TAG.to_string()];
    let mut after = before.clone();
    after.text = "The dashboard render is guarded by other-file.test.js only.".to_string();
    assert_eq!(labels(&weakenings_widened(&before, &after)), vec!["text candidate removed"]);
}

#[test]
fn nothing_is_lost_when_a_fragment_leaves_a_rule_that_never_had_a_tooth() {
    let mut before = rule("Never run `git push --force` on main.", vec![command("git push")], None);
    before.tags = vec![crate::store::TEETH_NOTE_TAG.to_string()];
    let mut after = before.clone();
    after.text = "Never rewrite shared history.".to_string();
    assert!(weakenings_widened(&before, &after).is_empty());
    // A different file name is a different file.
    assert!(!same_path_by_suffix("a/b/x.js", "a/b/y.js"));
    assert!(!same_path_by_suffix("x.js", "a/x.js"), "a bare name has no directory to drop");
    assert!(same_path_by_suffix("a/b/x.js", "b/x.js"));
    assert!(same_path_by_suffix("C:/a/b/x.js", "b/x.js"));
}

/// The length, the weakening and A4 in ONE answer.
#[test]
fn a_revise_with_several_problems_is_refused_once_with_all_of_them() {
    let mut before = rule(
        "Never run `git push --force` on main - it rewrites shared history.",
        vec![command("git push")],
        forbidden(&["--force"]),
    );
    before.severity = Some(Severity::Irreversible);
    let mut after = before.clone();
    // Over the length limit, drops the severity (a weakening, no because)
    // and no longer names the check's literal.
    after.text = format!("Never rewrite shared history. {}", "x".repeat(MAX_TEXT_CHARS));
    after.severity = None;
    let refusal = revise_refusals(&before, &before, &after, None, false).unwrap_err();
    assert!(refusal.problem.starts_with("this revise has 3 problems"), "{}", refusal.problem);
    assert!(refusal.problem.contains("300") || refusal.problem.contains("characters"), "{}", refusal.problem);
    assert!(refusal.problem.contains("no `because`"), "{}", refusal.problem);
    assert!(refusal.problem.contains("--force"), "{}", refusal.problem);
    assert!(refusal.fix.starts_with("fix all 3 in one revise"), "{}", refusal.fix);
}

#[test]
fn one_problem_is_refused_exactly_as_before() {
    let before = rule("Never run `git push --force` on main.", vec![command("git push")], None);
    let mut after = before.clone();
    after.text = format!("{} {}", before.text, "x".repeat(MAX_TEXT_CHARS));
    let one = revise_refusals(&before, &before, &after, None, false).unwrap_err();
    let plain = revise(&before, &after).unwrap_err();
    assert_eq!(one.problem, plain.problem);
    assert!(revise_refusals(&before, &before, &before, None, true).is_ok());
}
