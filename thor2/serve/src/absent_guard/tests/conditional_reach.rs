use super::*;

/// A `Requires` rule with the given bindings, trigger and accepted answers.
fn requires_rule(id: &str, bindings: Vec<model::item::Binding>, when: &str, required: &[&str]) -> Vec<LiveItem> {
    let item = model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: format!("{id}: a call that trips '{when}' names one of {required:?}"),
        bindings,
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("a call without {required:?} turns out fine anyway")),
        check: Some(model::item::Check::Requires {
            when: when.to_string(),
            required: required.iter().map(|r| r.to_string()).collect(),
            exempt: Vec::new(),
        }),
    };
    vec![LiveItem { id: item.id.clone(), item }]
}

fn command_target(value: &str) -> model::item::Binding {
    model::item::Binding::Target { kind: model::item::TargetKind::Command, value: value.to_string() }
}

/// A rule asking for a `model` field. Reach is decided entirely by the item's own binding,
/// never by comparing `when` to the call.
fn conditional_item(binding: model::item::Binding) -> Vec<LiveItem> {
    requires_rule("cheap-swarm", vec![binding], "Workflow", &["model"])
}

/// A conditional check bound Always is not reached by EVERY call, nor held back by a
/// content-substring match on the trigger ("reagent(" must not trip "agent(", and neither must
/// a comment that merely mentions it). Always is no reach for this check kind at all (the write
/// gate refuses declaring one), and the guard agrees on its own terms for a store that still
/// holds one: no call reaches it, however loudly the content matches the trigger.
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

/// Bound to the tool it is about, the trigger reads only the call's own tool or command
/// identity, never its free text: the SAME words on a DIFFERENT tool never trip it.
#[test]
fn a_conditional_check_bound_to_a_tool_leaves_every_other_call_alone() {
    let items = conditional_item(command_target("Workflow"));
    assert!(
        find_requires_violation(&items, "Workflow", None, "a script with nothing named").is_some(),
        "on its own tool it still refuses"
    );
    assert!(
        find_requires_violation(&items, "Workflow", None, "a script naming a model").is_none(),
        "naming it is the way through"
    );
    assert!(
        find_requires_violation(&items, "Task", None, "a message about Workflow, not a Workflow call").is_none(),
        "a different tool is none of its business, whatever the text says"
    );
}

/// Reach is decided against the REAL command string when the call carries one, exactly like
/// the sibling command guard (`find_command_violation`): a PREFIX match, so the binding
/// "git commit" reaches `git commit -m x` and stays quiet on a mere mention of it
/// (`echo "remember to git commit later"`), even though the bare tool name "Bash" never equals
/// "git commit".
#[test]
fn a_multi_word_command_binding_matches_the_real_invocation_not_the_bare_tool_name() {
    let items = requires_rule("no-commit-without-issue", vec![command_target("git commit")], "git commit", &["issue:"]);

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

/// A Grep call searching FOR the trigger text does not trip the rule: the trigger is the CALL
/// itself (its own tool or command), never a substring of what it carries. Grep is not the tool
/// the rule is bound to, so it is never a candidate, whatever its pattern says.
#[test]
fn a_grep_for_the_trigger_text_is_never_refused() {
    let items = conditional_item(command_target("Workflow"));
    assert!(find_requires_violation(&items, "Grep", None, "Workflow").is_none());
}

// ------------------------------------------- inner triggers

/// A rule bound to `ssh` whose trigger is a literal INSIDE the command:
/// a dev compose run over ssh must name the dev compose file.
fn dev_compose_over_ssh() -> Vec<LiveItem> {
    let mut items = requires_rule(
        "dev-compose-names-its-file",
        vec![command_target("ssh")],
        "-p acme-dev",
        &["-f docker-compose.dev.yml"],
    );
    items[0].item.severity = Some(model::item::Severity::Costly);
    items
}

fn requires_on(items: &[LiveItem], command: &str) -> Option<String> {
    find_requires_violation(items, "Bash", Some(command), command)
}

/// The rule fires on the ssh call that carries the inner trigger and forgot the answer.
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

/// Every other ssh call - the prod stack, a status check, a project whose name merely starts
/// with the trigger's - goes through untouched.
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

/// A brief saying READ-ONLY answers a rule that accepts read-only: answers match without regard to case.
#[test]
fn a_requires_answer_matches_without_regard_to_case() {
    let items = requires_rule("agent-brief-says-read-only", vec![command_target("Agent")], "Agent", &["read-only", "writes"]);
    assert!(find_requires_violation(&items, "Agent", None, "READ-ONLY: look around").is_none());
    assert!(find_requires_violation(&items, "Agent", None, "Read-Only task").is_none());
    assert!(find_requires_violation(&items, "Agent", None, "look around").is_some());
}

/// A rule bound to two tools (Agent and Workflow) whose `when` names only Agent refuses a call
/// naming no model on BOTH tools: reach is decided by the bindings alone, `when` never narrows it.
#[test]
fn a_second_bound_tool_is_watched_even_though_when_only_names_the_first() {
    let items = requires_rule(
        "cheap-model-on-every-spawn",
        vec![command_target("Agent"), command_target("Workflow")],
        "Agent",
        &["haiku", "sonnet"],
    );

    assert!(
        find_requires_violation(&items, "Workflow", None, "vat deze drie bestanden samen").is_some(),
        "a Workflow call naming no model is refused too: the binding reaches, `when` does not narrow it"
    );
    assert!(
        find_requires_violation(&items, "Workflow", None, "vat samen\nsonnet").is_none(),
        "and a Workflow call that does name one still passes"
    );
    // The message names the binding that actually matched, not `when`: a Workflow call is
    // never told it "trips 'Agent'".
    let reason = find_requires_violation(&items, "Workflow", None, "vat deze drie bestanden samen").unwrap();
    assert!(reason.contains("Workflow"), "{reason}");
}

/// The trigger fires on the tool's own name, and the requirement holds several right answers,
/// because "name a model" is satisfied by any of the cheap ones.
#[test]
fn a_conditional_check_can_watch_a_tool_and_accept_any_of_several_answers() {
    let items = requires_rule("cheap-swarm", vec![command_target("Agent")], "Agent", &["haiku", "sonnet"]);

    assert!(
        find_requires_violation(&items, "Agent", None, "vat deze drie bestanden samen").is_some(),
        "the tool name alone trips it, because a direct call carries no fragment of its own"
    );
    assert!(
        find_requires_violation(&items, "Agent", None, "vat samen\nhaiku").is_none(),
        "the first answer satisfies it"
    );
    assert!(
        find_requires_violation(&items, "Agent", None, "vat samen\nsonnet").is_none(),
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
