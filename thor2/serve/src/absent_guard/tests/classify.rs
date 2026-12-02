use super::*;

// ------------------------------------------------------ classification
//
// `classify_check`/`classify_moment` (see this file's own "classification"
// section above) never blocks anything - it only ANSWERS, for an item
// already selected for a moment, whether ITS OWN check would have caught
// the very thing being proposed. Each test below is named after the exact
// defect it prevents, per the owner's own instruction.

/// A fact with a forbidden check whose literal occurs in the proposed
/// command is a prohibition, and the literal is named - never a bare
/// boolean, so a caller never has to re-search the command for what
/// matched.
#[test]
fn a_forbidden_literal_present_in_the_command_is_a_prohibition_naming_the_literal() {
    let check = Check::Forbidden { literals: vec!["--force".to_string()] };
    let verdict = classify_check(Some(&check), "git push --force origin main", None);
    assert_eq!(verdict, Verdict::Prohibition { literal: "--force".to_string() });
}

/// Why: a program that treats every `Forbidden`
/// check as a standing prohibition, regardless of whether it actually
/// matches THIS command, would refuse things its own rule never named.
#[test]
fn the_same_forbidden_check_is_advice_when_its_literal_does_not_occur_in_the_command() {
    let check = Check::Forbidden { literals: vec!["--force".to_string()] };
    let verdict = classify_check(Some(&check), "git push origin main", None);
    assert_eq!(verdict, Verdict::Advice);
}

/// Why: and the one the owner named first: a program
/// refusing an action on `severity: irreversible` ALONE, with no check to
/// back it, would be refusing on a hunch - severity says being wrong is
/// EXPENSIVE, never that it is machine-verifiable. A heavy fact with no
/// check at all must classify as advice, never a prohibition, however
/// loudly its own text reads like a command.
#[test]
fn a_heavy_fact_with_no_check_is_advice_never_a_prohibition_on_severity_alone() {
    let item = Item {
        id: "irreversible-no-check".to_string(),
        kind: Kind::Rule,
        text: "never run the irreversible thing".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "rm".to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the irreversible thing turns out fine".to_string()),
        check: None,
    };
    let ranked = vec![RankedItem { id: item.id.clone(), item, via: None }];
    let verdicts = classify_moment(&ranked, "rm -rf /", None);
    assert_eq!(verdicts, vec![("irreversible-no-check".to_string(), Verdict::Advice)]);
}

/// A fact with a non-forbidden check - contains, absent, absent_all,
/// path_exists or requires - is advice at a command moment, even when the
/// command text carries exactly what the check's own literal names: only
/// `Forbidden` is ever machine-verifiable at THIS surface (an anchored
/// check's own currency is a file-system question, never a command-text
/// one), so every other form stays advice regardless of what the command
/// says.
#[test]
fn a_non_forbidden_check_is_advice_at_a_command_moment() {
    for check in [
        Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() },
        Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() },
        Check::AbsentAll { path: "README.md".to_string(), literals: vec!["TODO".to_string()] },
        Check::PathExists { path: "README.md".to_string() },
        Check::Requires { when: "git commit".to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() },
    ] {
        let verdict = classify_check(Some(&check), "git commit -m TODO", None);
        assert_eq!(verdict, Verdict::Advice, "{check:?} must never be a prohibition here");
    }
}

/// Why: a second, independent copy of "does this
/// item's forbidden literal occur in what is about to happen" drifting
/// from the one `find_command_violation` already runs, so a program
/// reading the classifier's verdict and the real guard's refusal could
/// disagree about the very same call. Drives both over the identical
/// item and command and asserts they agree - so a future change to
/// either one shows up here, not in production.
#[test]
fn the_classifier_and_the_command_guard_never_disagree() {
    let dir = tempfile::tempdir().unwrap();
    let live = command_item_with_forbidden_check("no-public", "gh repo edit", &["--visibility public"]);
    let command = "gh repo edit --visibility public";

    let (reason, _anchor) = find_command_violation(std::slice::from_ref(&live), command, Some(dir.path()))
        .expect("sanity: the guard must actually refuse this command");
    assert!(reason.contains("no-public"), "{reason}");

    let ranked = vec![RankedItem { id: live.id.clone(), item: live.item.clone(), via: None }];
    let verdicts = classify_moment(&ranked, command, None);
    assert_eq!(
        verdicts,
        vec![(live.id.clone(), Verdict::Prohibition { literal: "--visibility public".to_string() })],
        "a command the guard refuses must be the classifier's own prohibition for the same item"
    );

    // The other side, on a compound command: the literal sits in ANOTHER
    // list element than the one the anchor reaches. The guard reads only
    // the reached segment's unit, so it lets this through - and the
    // classifier, reading the same unit, must call it advice.
    let compound = "gh repo edit --description x; echo --visibility public";
    assert!(
        find_command_violation(std::slice::from_ref(&live), compound, Some(dir.path())).is_none(),
        "sanity: the guard lets the compound through"
    );
    assert_eq!(classify_moment(&ranked, compound, None), vec![(live.id.clone(), Verdict::Advice)]);
    // And the reached segment carrying it after a cd: both refuse.
    let after_cd = "cd repo && gh repo edit --visibility public";
    assert!(find_command_violation(std::slice::from_ref(&live), after_cd, Some(dir.path())).is_some());
    assert_eq!(
        classify_moment(&ranked, after_cd, None),
        vec![(live.id.clone(), Verdict::Prohibition { literal: "--visibility public".to_string() })]
    );
}
