use super::*;

// -------------------------------------------------------- ground 22
//
// `Check::Requires`'s own structural rules, re-proven at `declare`/
// `revise` regardless of how the item was built - `build_check`'s own
// "conditional pair" tests already prove these for the MCP/CLI
// translation layer; these prove the SAME three things hold for an
// `Item` built directly, the gap `check_check` must not leave open
// (`Check::Requires { .. } => Ok(())`).

#[test]
fn a_requires_check_with_an_empty_trigger_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check = Some(Check::Requires { when: "   ".to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("trigger"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_requires_check_with_no_required_answers_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check = Some(Check::Requires { when: "git commit".to_string(), required: vec![], exempt: Vec::new() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("nothing it requires"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_requires_check_with_an_empty_required_entry_is_refused() {
    // Worse than merely unmet: an empty entry is trivially a substring of
    // any content, so the whole check would be satisfied by every call.
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check = Some(Check::Requires {
        when: "git commit".to_string(),
        required: vec!["issue:".to_string(), "".to_string()],
        exempt: Vec::new(),
    });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("empty entry"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_requires_check_naming_its_own_trigger_as_a_required_answer_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check =
        Some(Check::Requires { when: "git commit".to_string(), required: vec!["git commit".to_string()], exempt: Vec::new() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("own trigger"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_short_plain_required_answer_is_not_refused_for_being_short() {
    // Ground 18's "too short and too ordinary" bar is for a literal whose presence blocks a
    // write. It is the wrong bar for one the caller must say to pass, and this ground does not
    // apply it (see `check_requires`): "ok" is accepted.
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check = Some(Check::Requires { when: "git commit".to_string(), required: vec!["ok".to_string()], exempt: Vec::new() });
    assert!(declare(&naming(&item)).is_ok());
}

#[test]
fn a_well_formed_requires_check_bound_to_a_command_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git commit".to_string() }];
    item.check = Some(Check::Requires {
        when: "git commit".to_string(),
        required: vec!["issue:".to_string(), "no-issue".to_string()],
        exempt: Vec::new(),
    });
    assert!(declare(&naming(&item)).is_ok());
}

// -------------------------------------------------------- ground 23
//
// Bound Always, a `Requires` check has nothing to narrow its trigger with: a rule triggered by
// "agent(" and bound Always would refuse even a message asking someone to write such a call
// (see `serve::absent_guard::find_requires_violation_in`). The gate refuses the shape
// outright rather than build a check that can never fire or one that fires on everything.

#[test]
fn a_requires_check_bound_always_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("Always"), "names what is wrong: {}", err.problem);
    assert!(err.fix.contains("command or tool"), "points at the fix: {}", err.fix);
}

/// The way out is exactly what the refusal says: a Command target, not
/// Always.
#[test]
fn a_requires_check_moved_off_always_onto_a_command_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
    let err = declare(&naming(&item)).unwrap_err();
    assert!(err.problem.contains("Always"), "refused for its Always binding: {}", err.problem);

    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
    assert!(declare(&naming(&item)).is_ok(), "the same check, bound to the command it is about, is not refused");
}

/// `pin` (adding Always to an existing item, via `model::store::revise`)
/// goes through this same gate function, so a Command-bound Requires
/// item cannot be pinned either - proven here at the one place both
/// `pin` and a hand-written revise share.
#[test]
fn pinning_a_command_bound_requires_item_is_refused() {
    let mut existing = base(Kind::Rule);
    existing.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
    existing.check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });

    let mut updated = existing.clone();
    updated.bindings.push(Binding::Always);
    let err = revise(&existing, &updated).unwrap_err();
    assert!(err.problem.contains("Always"), "{}", err.problem);
}

/// A rule bound to two command targets ("Agent" and "Workflow"), triggered by "Agent" alone,
/// requiring one of several cheap models: the shape a real model-naming rule is stored in.
#[test]
fn a_rule_bound_to_two_commands_and_triggered_by_one_declares() {
    let mut item = base(Kind::Rule);
    item.text = "name a cheap model (haiku or sonnet) on every agent or workflow you spawn".to_string();
    item.bindings = vec![
        Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() },
        Binding::Target { kind: TargetKind::Command, value: "Workflow".to_string() },
    ];
    item.check = Some(Check::Requires {
        when: "Agent".to_string(),
        required: vec!["haiku".to_string(), "sonnet".to_string()],
        exempt: Vec::new(),
    });
    assert!(declare(&item).is_ok(), "{:?}", declare(&item));
}

// -------------------------------------------------------- ground 24
//
// The guard (`serve::absent_guard::find_requires_violation_in`) does not compare `when`
// against the call a second time, so a rule bound to two commands and triggered by one
// watches both. This ground keeps the stored trigger honest, so a reader is never pointed at
// a binding the item does not carry.

/// A trigger that names none of the bindings is read as a literal inside the bound command,
/// so it has to be specific enough to mean something there: one plain word ("push", "dev")
/// would pick out half of all calls, or none of the ones meant.
#[test]
fn a_requires_check_whose_trigger_is_one_plain_word_is_refused() {
    for (binding, when) in [("git commit", "push"), ("ssh", "dev"), ("ssh", "-p")] {
        let mut item = base(Kind::Rule);
        item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: binding.to_string() }];
        item.check = Some(Check::Requires { when: when.to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() });
        let err = declare(&item).unwrap_err();
        assert!(err.problem.contains(&format!("'{when}'")), "names the trigger: {}", err.problem);
        assert!(err.problem.contains("not specific enough"), "{}", err.problem);
        assert!(err.fix.contains("commands or tools this rule is bound to"), "{}", err.fix);
    }
}

/// "A dev compose run over ssh must name the dev compose file": the rule stays bound to `ssh`,
/// the command that runs, and demands its answer only when the literal that marks the dev
/// stack appears inside it.
#[test]
fn a_specific_trigger_inside_the_bound_command_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "ssh".to_string() }];
    item.check = Some(Check::Requires {
        when: "-p acme-dev".to_string(),
        required: vec!["-f docker-compose.dev.yml".to_string()],
        exempt: Vec::new(),
    });
    assert!(declare(&naming(&item)).is_ok(), "{:?}", declare(&naming(&item)));
}

/// A broader binding with a narrower trigger is the ordinary inner-trigger shape: the guard
/// demands the answer only on a call that carries the narrower words.
#[test]
fn a_trigger_narrower_than_its_binding_is_an_inner_trigger() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git".to_string() }];
    item.check = Some(Check::Requires { when: "git commit".to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() });
    assert!(declare(&naming(&item)).is_ok(), "{:?}", declare(&naming(&item)));
}

/// An inner trigger lives inside a command, so a requires check still
/// needs a Command binding to live in.
#[test]
fn a_requires_check_with_no_command_binding_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "deploy/compose.yml".to_string() }];
    item.check = Some(Check::Requires {
        when: "-p acme-dev".to_string(),
        required: vec!["-f docker-compose.dev.yml".to_string()],
        exempt: Vec::new(),
    });
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("no Command binding"), "{}", err.problem);
}

#[test]
fn a_trigger_equal_to_its_single_binding_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
    item.check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
    assert!(declare(&naming(&item)).is_ok());
}

/// `when` naming only one of several bindings is the ordinary way to store such a rule (the
/// two-command case above is the full item); this pins the minimal case.
#[test]
fn a_trigger_equal_to_one_of_several_bindings_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![
        Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() },
        Binding::Target { kind: TargetKind::Command, value: "Workflow".to_string() },
    ];
    item.check = Some(Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
    assert!(declare(&naming(&item)).is_ok(), "naming only one of several bindings is not a dead binding any more");
}

/// An inner trigger ending in one `*` is a prefix at the guard ("/thor*" finds "/thor-probe-eval"). It is accepted when
/// the stem is specific, and refused in every other shape, each with the
/// fix spelled out.
#[test]
fn a_star_trigger_is_a_prefix_only_once_at_the_end_and_judged_by_its_stem() {
    let with = |when: &str| {
        let mut item = base(Kind::Rule);
        item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "mkdir".to_string() }];
        item.check = Some(Check::Requires {
            when: when.to_string(),
            required: vec!["thor2".to_string(), "scratchpad".to_string()],
            exempt: Vec::new(),
        });
        declare(&naming(&item))
    };
    assert!(with("/thor*").is_ok(), "{:?}", with("/thor*"));
    // One plain word as the stem is as unspecific as the word itself.
    let err = with("thor*").unwrap_err();
    assert!(err.problem.contains("not specific enough"), "{}", err.problem);
    // A star anywhere but once at the end.
    for when in ["/th*or", "**", "/thor**", "*/thor"] {
        let err = with(when).unwrap_err();
        assert!(err.problem.contains(&format!("'{when}'")), "{}", err.problem);
        assert!(
            err.fix.contains("a requires trigger may carry one * and only as its last character: /thor* means any name that starts with /thor"),
            "{}",
            err.fix
        );
    }
    // A stem that is the binding itself picks out every call on it.
    let err = with("mkdir*").unwrap_err();
    assert!(err.problem.contains("one of this item's own bindings"), "{}", err.problem);
    assert!(err.fix.contains("drop the *"), "{}", err.fix);
}

/// The stem, not the star, is what `inner_trigger_is_specific` judges.
#[test]
fn inner_trigger_specificity_reads_the_stem_of_a_star_trigger() {
    assert!(inner_trigger_is_specific("/thor*"));
    assert!(!inner_trigger_is_specific("thor*"));
    assert!(!inner_trigger_is_specific("dev*"));
    assert!(inner_trigger_is_specific("-p acme*"));
}

/// A trigger is compared the way the guard compares it, case-insensitively:
/// `serve::absent_guard::command_anchor_names` lowercases both sides before comparing words.
#[test]
fn a_trigger_matching_a_binding_only_by_case_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
    item.check = Some(Check::Requires { when: "AGENT".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
    assert!(declare(&naming(&item)).is_ok());
}
