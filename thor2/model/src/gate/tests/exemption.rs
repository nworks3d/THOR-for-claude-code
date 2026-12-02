use super::*;
use crate::item::{Binding, Check, Item, Kind, Severity, TargetKind};

fn base(kind: Kind) -> Item {
    Item {
        id: "id-1".to_string(),
        kind,
        text: "do the thing".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture turns out wrong".to_string()),
        check: None,
    }
}

// ------------------------------------------------ a requires exemption

fn mail_rule(exempt: &[&str], text: &str) -> Item {
    let mut item = base(Kind::Rule);
    item.text = text.to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "mcp__zz__send_message".to_string() }];
    item.check = Some(Check::Requires {
        when: "mcp__zz__send_message".to_string(),
        required: vec!["go-word".to_string()],
        exempt: exempt.iter().map(|e| e.to_string()).collect(),
    });
    item
}

#[test]
fn an_exemption_value_must_be_named_in_the_rules_text() {
    let unnamed = mail_rule(&["to=me@example.test"], "Mail needs go-word, always.");
    let err = declare(&unnamed).expect_err("the exemption value is not named");
    assert!(err.problem.contains("me@example.test") && err.problem.contains("does not name that value"), "{}", err.problem);
    let named = mail_rule(&["to=me@example.test"], "Mail needs go-word, except a mail only to me@example.test.");
    assert!(declare(&named).is_ok());
    // An empty value (the field must be absent) needs no naming, but one real value must exist.
    let both = mail_rule(&["to=me@example.test", "draftId="], "Mail needs go-word, except a mail only to me@example.test.");
    assert!(declare(&both).is_ok());
    let only_empty = mail_rule(&["draftId="], "Mail needs go-word.");
    assert!(declare(&only_empty).unwrap_err().problem.contains("only empty values"));
    let bad = mail_rule(&["not a token"], "Mail needs go-word.");
    assert!(declare(&bad).unwrap_err().problem.contains("not 'field=value'"));
}

#[test]
fn build_check_exempt_takes_the_exemption_with_requires_only() {
    let literals = vec!["mcp__zz__send_message".to_string(), "go-word".to_string()];
    let built =
        build_check_exempt(Some("requires"), None, None, literals.clone(), vec![" to = me@example.test ".to_string()]).unwrap();
    assert_eq!(
        built,
        Some(Check::Requires {
            when: "mcp__zz__send_message".to_string(),
            required: vec!["go-word".to_string()],
            exempt: vec!["to=me@example.test".to_string()],
        })
    );
    assert!(build_check_exempt(Some("forbidden"), None, None, vec!["x".to_string()], vec!["to=a".to_string()]).is_err());
    assert!(build_check_exempt(Some("requires"), None, None, literals.clone(), vec!["oops".to_string()]).is_err());
    assert!(build_check_exempt(Some("requires"), None, None, literals, vec!["to=".to_string()]).is_err());
}

fn owner_rule(exempt: &[&str]) -> Item {
    let mut item = mail_rule(exempt, "Mail needs go-word, except a mail only to me@example.test.");
    item.tags = vec![crate::store::OWNER_APPROVAL_TAG.to_string()];
    item.severity = Some(Severity::Costly);
    item
}

#[test]
fn only_a_loosening_of_a_rule_that_needs_the_owners_go_is_named() {
    let before = owner_rule(&["to=me@example.test"]);
    // Nothing changed, or only the text: nothing to say.
    assert!(owner_rule_loosened(&before, &before).is_empty());
    let mut reworded = before.clone();
    reworded.falsifier = Some("another falsifier".to_string());
    assert!(owner_rule_loosened(&before, &reworded).is_empty());

    // Loosening: the exemption widens or appears, the check goes, the tag goes, the severity drops.
    let wider = owner_rule(&["to=me@example.test", "cc=me@example.test"]);
    assert!(owner_rule_loosened(&before, &wider).iter().any(|p| p.contains("adds or widens")));
    let appears = owner_rule(&["to=me@example.test"]);
    assert!(owner_rule_loosened(&owner_rule(&[]), &appears).iter().any(|p| p.contains("adds or widens")));
    let mut cleared = before.clone();
    cleared.check = None;
    assert!(!owner_rule_loosened(&before, &cleared).is_empty());
    let mut untagged = before.clone();
    untagged.tags.clear();
    assert!(owner_rule_loosened(&before, &untagged).iter().any(|p| p.contains("owner's go")));
    let mut lower = before.clone();
    lower.severity = Some(Severity::HouseStyle);
    assert!(!owner_rule_loosened(&before, &lower).is_empty());
    let mut more_answers = before.clone();
    if let Some(Check::Requires { required, .. }) = &mut more_answers.check {
        required.push("go-other".to_string());
    }
    assert!(!owner_rule_loosened(&before, &more_answers).is_empty(), "one more answer opens the rule wider");

    // Narrowing or strengthening: no quote needed.
    assert!(owner_rule_loosened(&wider, &before).is_empty(), "a narrower exemption");
    assert!(owner_rule_loosened(&before, &owner_rule(&[])).is_empty(), "no exemption at all");
    let mut higher = before.clone();
    higher.severity = Some(Severity::Irreversible);
    assert!(owner_rule_loosened(&before, &higher).is_empty());

    // A rule that does not need the owner's go is not this gate's business.
    let mut plain = before.clone();
    plain.tags.clear();
    let mut plain_wider = wider.clone();
    plain_wider.tags.clear();
    assert!(owner_rule_loosened(&plain, &plain_wider).is_empty());
}
