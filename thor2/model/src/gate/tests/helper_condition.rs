//! `SendMessage to=<helper>`: a tool anchor with one field condition.

use super::*;
use crate::item::Check;

fn bound_to(anchor: &str) -> Item {
    let mut item = base(Kind::Orientation);
    item.text = "a message to a running helper does not redirect it".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: anchor.to_string() }];
    item
}

#[test]
fn the_helper_condition_is_accepted_on_a_note() {
    assert!(declare(&bound_to("SendMessage to=<helper>")).is_ok());
    assert!(declare(&bound_to("SendMessage")).is_ok());
}

#[test]
fn a_malformed_condition_is_refused_with_a_plain_reason() {
    for anchor in ["SendMessage to=<other>", "SendMessage to=", "SendMessage to=<helper> x=1", "SendMessage =<helper>"] {
        let refusal = declare(&bound_to(anchor)).expect_err(anchor);
        assert!(refusal.problem.contains("<tool> <field>=<helper>"), "{anchor}: {}", refusal.problem);
    }
}

#[test]
fn a_condition_on_an_item_with_a_check_is_refused() {
    let mut item = bound_to("SendMessage to=<helper>");
    item.check = Some(Check::Forbidden { literals: vec!["--force-everything".to_string()] });
    item.text = "a helper message never carries '--force-everything'".to_string();
    let refusal = declare(&item).expect_err("a check ignores the condition");
    assert!(refusal.problem.contains("has a check"), "{}", refusal.problem);
}

#[test]
fn the_condition_reads_only_a_tool_name_and_one_field() {
    use crate::shell::helper_condition;
    assert_eq!(helper_condition("SendMessage to=<helper>"), Some(("SendMessage", "to")));
    assert_eq!(helper_condition("mcp__x__y recipient=<helper>"), Some(("mcp__x__y", "recipient")));
    assert_eq!(helper_condition("git to=<helper>"), None);
    assert_eq!(helper_condition("SendMessage"), None);
}
