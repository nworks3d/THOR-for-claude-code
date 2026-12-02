use super::*;

/// `when: "Workflow"` on purpose, not the "agent(" this fixture does not
/// carry: reach is decided entirely by the item's own Command BINDING
/// (`command_anchor_names`) now - `when` is never compared to the call
/// at all any more - so a fixture meant to exercise a Command-bound
/// reach needs its BINDING to actually name a tool or command; "agent("
/// never could, and every test below that still needs that exact
/// literal (the false-block shape it was originally reported in) builds
/// its own item inline instead. `when` is kept equal to the binding
/// here only because a real stored item must satisfy that too
/// (`model::gate`'s own ground 24) - this fixture is never run through
/// the gate, but there is no reason to build one that could not pass it.
fn conditional_item(binding: model::item::Binding) -> Vec<LiveItem> {
    let item = model::item::Item {
        id: "cheap-swarm".to_string(),
        kind: model::item::Kind::Rule,
        text: "name a model on every agent you spawn".to_string(),
        bindings: vec![binding],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a swarm without that field turns out to be cheap anyway".to_string()),
        check: Some(model::item::Check::Requires {
            when: "Workflow".to_string(),
            required: vec!["model".to_string()],
            exempt: Vec::new(),
        }),
    };
    vec![LiveItem { id: item.id.clone(), item }]
}

/// The false block to avoid, and its shape: bound Always,
/// this item must not be reached by EVERY call, held back only by a
/// content-substring match on the trigger - the very match that let
/// "reagent(" trip "agent(" and let a comment merely mentioning the
/// trigger trip it too. Always is no longer a reach for this check kind
/// at all - the gate now refuses declaring one outright (`gate::declare`
/// ground 23) - and this proves the guard agrees on its own terms, for a
/// store that somehow still held one anyway: no call reaches it, however
/// loudly the content matches what the trigger is.
#[test]
fn a_conditional_check_bound_always_reaches_nothing() {
    let items = conditional_item(model::item::Binding::Always);
    assert!(find_requires_violation(&items, "Workflow", None, "await agent('do it')").is_none());
    assert!(find_requires_violation(
        &items,
        "Bash",
        Some("echo \"a comment mentioning Workflow\""),
        "echo \"a comment mentioning Workflow\""
    )
    .is_none());
}

/// Why: and it happened the hour this form was
/// built: bound Always, the rule refused the very message asking someone
/// to WRITE such a call, because the old trigger read the call's own
/// free-text content. Bound to the tool it is about instead, content
/// plays no part in the trigger at all any more - only the call's own
/// tool/command identity does, so the SAME words on a DIFFERENT tool
/// never trip it, whatever they say.
#[test]
fn a_conditional_check_bound_to_a_tool_leaves_every_other_call_alone() {
    let items = conditional_item(model::item::Binding::Target {
        kind: model::item::TargetKind::Command,
        value: "Workflow".to_string(),
    });
    assert!(
        find_requires_violation(&items, "Workflow", None, "a script with nothing named").is_some(),
        "on its own tool it still refuses"
    );
    assert!(
        find_requires_violation(&items, "Workflow", None, "a script naming a model").is_none(),
        "naming it is the way through"
    );
    assert!(
        find_requires_violation(&items, "Task", None, "a message about Workflow, not a Workflow call")
            .is_none(),
        "a different tool is none of its business, whatever the text says"
    );
}

/// THE SILENCE THIS PREVENTS: reach must not be decided against the bare
/// TOOL NAME only, so a multi-word BINDING like "git commit" could never
/// match ("Bash" never equals "git commit", whatever the call actually
/// ran). Reach is decided against the REAL command string when the call
/// carries one, exactly like the sibling command guard
/// (`find_command_violation`) already does - a PREFIX match, so the
/// binding "git commit" reaches `git commit -m x` and stays quiet on a
/// mere mention of it (`echo "remember to git commit later"`).
#[test]
fn a_multi_word_command_binding_matches_the_real_invocation_not_the_bare_tool_name() {
    let item = model::item::Item {
        id: "no-commit-without-issue".to_string(),
        kind: model::item::Kind::Rule,
        text: "every commit names the issue it closes".to_string(),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "git commit".to_string(),
        }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a commit with no issue: line turns out fine anyway".to_string()),
        check: Some(model::item::Check::Requires {
            when: "git commit".to_string(),
            required: vec!["issue:".to_string()],
            exempt: Vec::new(),
        }),
    };
    let items = vec![LiveItem { id: item.id.clone(), item }];

    assert!(
        find_requires_violation(&items, "Bash", Some("git commit -m \"x\""), "git commit -m \"x\"").is_some(),
        "the real invocation trips it when the requirement is missing"
    );
    assert!(
        find_requires_violation(
            &items,
            "Bash",
            Some("git commit -m \"x issue: 42\""),
            "git commit -m \"x issue: 42\""
        )
        .is_none(),
        "naming it is the way through"
    );
    assert!(
        find_requires_violation(
            &items,
            "Bash",
            Some("echo \"remember to git commit later\""),
            "echo \"remember to git commit later\""
        )
        .is_none(),
        "mentioning the subcommand is not running it"
    );
}

/// Why: reproduced verbatim from the report: a
/// Grep call searching FOR the trigger text must not trip the rule,
/// because the old trigger was `content.contains(when)` and a search
/// pattern is exactly that content. The trigger is now the CALL itself -
/// its own tool or command - never a substring of what it carries: Grep
/// names no command and is not the tool this rule is bound to, so it is
/// never even a candidate, whatever its pattern says.
#[test]
fn a_grep_for_the_trigger_text_is_never_refused() {
    let items = conditional_item(model::item::Binding::Target {
        kind: model::item::TargetKind::Command,
        value: "Workflow".to_string(),
    });
    assert!(find_requires_violation(&items, "Grep", None, "Workflow").is_none());
}

// ------------------------------------------- inner triggers

/// A rule bound to `ssh` whose trigger is a literal INSIDE the command:
/// a dev compose run over ssh must name the dev compose file.
fn dev_compose_over_ssh() -> Vec<LiveItem> {
    let item = model::item::Item {
        id: "dev-compose-names-its-file".to_string(),
        kind: model::item::Kind::Rule,
        text: "a dev docker compose over ssh must carry -f docker-compose.dev.yml".to_string(),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "ssh".to_string(),
        }],
        severity: Some(model::item::Severity::Costly),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the dev stack starts correctly without naming its compose file".to_string()),
        check: Some(model::item::Check::Requires {
            when: "-p acme-dev".to_string(),
            required: vec!["-f docker-compose.dev.yml".to_string()],
            exempt: Vec::new(),
        }),
    };
    vec![LiveItem { id: item.id.clone(), item }]
}

fn requires_on(items: &[LiveItem], command: &str) -> Option<String> {
    find_requires_violation(items, "Bash", Some(command), command)
}

/// THE CATCH THIS MAKES POSSIBLE: the rule fires on the ssh call that
/// carries the inner trigger and forgot the answer.
#[test]
fn an_inner_trigger_fires_when_it_appears_and_the_answer_is_missing() {
    let items = dev_compose_over_ssh();
    let reason = requires_on(&items, "ssh admin@host \"cd /srv/app && docker compose -p acme-dev up -d\"")
        .expect("the dev compose run without its file must be refused");
    assert!(reason.contains("dev-compose-names-its-file"), "{reason}");
    assert!(reason.contains("-p acme-dev"), "the reason names the inner trigger that tripped: {reason}");
}

#[test]
fn an_inner_trigger_passes_when_the_answer_is_there() {
    let items = dev_compose_over_ssh();
    assert!(requires_on(
        &items,
        "ssh admin@host \"cd /srv/app && docker compose -f docker-compose.dev.yml -p acme-dev up -d\""
    )
    .is_none());
}

/// A false block that must never happen: every other ssh call - the
/// prod stack, a status check, a project whose name merely starts with
/// the trigger's - goes through untouched.
#[test]
fn an_inner_trigger_never_blocks_another_call_on_the_same_binding() {
    let items = dev_compose_over_ssh();
    for command in [
        "ssh admin@host \"docker ps\"",
        "ssh admin@host \"cd /srv/app && docker compose -p acme-prod up -d\"",
        "ssh admin@host \"docker compose -p acme-dev-old logs\"",
        "ssh admin@host uptime",
    ] {
        assert!(requires_on(&items, command).is_none(), "{command} must pass");
    }
    assert!(requires_on(&items, "scp -p acme-dev host:/x .").is_none(), "another command is never reached");
}

/// THE REAL RULE ALREADY ON THE OWNER'S OWN MACHINE, proven at the guard
/// itself rather than by installing anything or touching the real store:
/// `zwerm-noemt-altijd-een-model` is bound to TWO command targets
/// ("Agent" and "Workflow"), triggered by "Agent" alone, and requires one
/// of several cheap models. It must still refuse an Agent call naming no
/// model and pass one that names haiku.
#[test]
fn the_real_stored_cheap_model_rule_still_refuses_and_still_passes() {
    let item = model::item::Item {
        id: "zwerm-noemt-altijd-een-model".to_string(),
        kind: model::item::Kind::Rule,
        text: "name a cheap model (haiku or sonnet) on every agent or workflow you spawn".to_string(),
        bindings: vec![
            model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "Agent".to_string() },
            model::item::Binding::Target {
                kind: model::item::TargetKind::Command,
                value: "Workflow".to_string(),
            },
        ],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a swarm without that field turns out to be cheap anyway".to_string()),
        check: Some(model::item::Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        }),
    };
    let items = vec![LiveItem { id: item.id.clone(), item }];

    assert!(
        find_requires_violation(&items, "Agent", None, "vat deze drie bestanden samen").is_some(),
        "an Agent call naming no model is still refused"
    );
    assert!(
        find_requires_violation(&items, "Agent", None, "vat samen\nhaiku").is_none(),
        "an Agent call naming haiku still passes"
    );
}

/// Defect 57: a brief saying READ-ONLY answers a rule that accepts read-only.
#[test]
fn a_requires_answer_matches_without_regard_to_case() {
    let item = model::item::Item {
        id: "agent-brief-says-read-only".to_string(),
        kind: model::item::Kind::Rule,
        text: "an agent brief says read-only or writes".to_string(),
        bindings: vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "Agent".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a brief without it is fine".to_string()),
        check: Some(model::item::Check::Requires {
            when: "Agent".to_string(),
            required: vec!["read-only".to_string(), "writes".to_string()],
            exempt: Vec::new(),
        }),
    };
    let items = vec![LiveItem { id: item.id.clone(), item }];
    assert!(find_requires_violation(&items, "Agent", None, "READ-ONLY: look around").is_none());
    assert!(find_requires_violation(&items, "Agent", None, "Read-Only task").is_none());
    assert!(find_requires_violation(&items, "Agent", None, "look around").is_some());
}

/// Why: Before this function stopped comparing `when`
/// against the call a second time, this exact item's "Workflow" binding
/// was dead: it reached this function (the binding matched), then
/// failed `command_anchor_names("Agent", "Workflow ...")` and passed
/// through unwatched - forever, since nothing about the item ever
/// changed. Reach is now decided by the bindings alone, so BOTH tools
/// this rule is bound to must refuse a call naming no model, not only
/// the one spelled in `when`.
#[test]
fn the_workflow_binding_is_no_longer_dead_even_though_when_only_names_agent() {
    let item = model::item::Item {
        id: "zwerm-noemt-altijd-een-model".to_string(),
        kind: model::item::Kind::Rule,
        text: "name a cheap model (haiku or sonnet) on every agent or workflow you spawn".to_string(),
        bindings: vec![
            model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "Agent".to_string() },
            model::item::Binding::Target {
                kind: model::item::TargetKind::Command,
                value: "Workflow".to_string(),
            },
        ],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a swarm without that field turns out to be cheap anyway".to_string()),
        check: Some(model::item::Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        }),
    };
    let items = vec![LiveItem { id: item.id.clone(), item }];

    assert!(
        find_requires_violation(&items, "Workflow", None, "vat deze drie bestanden samen").is_some(),
        "a Workflow call naming no model must be refused too - the binding is what reaches, `when` no longer narrows it"
    );
    assert!(
        find_requires_violation(&items, "Workflow", None, "vat samen\nsonnet").is_none(),
        "and a Workflow call that does name one still passes"
    );
    // The message names the binding that actually matched, not `when` -
    // a Workflow call must never be told it "trips 'Agent'".
    let reason = find_requires_violation(&items, "Workflow", None, "vat deze drie bestanden samen").unwrap();
    assert!(reason.contains("Workflow"), "{reason}");
}

/// THE DOOR THE BLIND TEST a cheap agent asked for a
/// swarm reached for the direct tool, not for a script, so a rule aimed
/// at the script form watched the wrong door and three agents went out on
/// the expensive model. The trigger now also fires on the tool's own
/// name, and the requirement holds several right answers, because "name a
/// model" is satisfied by any of the cheap ones.
#[test]
fn a_conditional_check_can_watch_a_tool_and_accept_any_of_several_answers() {
    let item = model::item::Item {
        id: "cheap-swarm".to_string(),
        kind: model::item::Kind::Rule,
        text: "name a cheap model on every agent you spawn".to_string(),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "Agent".to_string(),
        }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a swarm without that field turns out to be cheap anyway".to_string()),
        check: Some(model::item::Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        }),
    };
    let items = vec![LiveItem { id: item.id.clone(), item }];

    assert!(
        find_requires_violation(&items, "Agent", None, "vat deze drie bestanden samen").is_some(),
        "the tool name alone trips it, because a direct call carries no fragment of its own"
    );
    assert!(
        find_requires_violation(&items, "Agent", None, "vat samen
haiku").is_none(),
        "the first answer satisfies it"
    );
    assert!(
        find_requires_violation(&items, "Agent", None, "vat samen
sonnet").is_none(),
        "and so does the second"
    );
    assert!(
        find_requires_violation(&items, "Bash", None, "Agent noemen in een commando").is_none(),
        "another tool is none of its business, whatever the text says"
    );
}

/// A path anchor carries no reach here: this form is about a CALL, and a
/// rule that cannot say which calls it means would refuse all of them.
#[test]
fn a_conditional_check_anchored_at_a_file_reaches_nothing() {
    let items = conditional_item(model::item::Binding::Target {
        kind: model::item::TargetKind::Path,
        value: "src/main.rs".to_string(),
    });
    assert!(find_requires_violation(&items, "Workflow", None, "await agent('do it')").is_none());
}
