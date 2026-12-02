use super::*;

#[test]
fn a_call_holding_only_the_listed_values_is_exempt() {
    let exempt = own_address_only();
    let call = |input: serde_json::Value| exempt_call(&tool_call_segment(input), &exempt);
    assert!(call(serde_json::json!({"to": ["me@example.test"], "subject": "hi"})));
    // Case and white space around a value do not matter; a string or a list both read.
    assert!(call(serde_json::json!({"to": ["ME@Example.Test "]})));
    assert!(call(serde_json::json!({"to": "me@example.test"})));
    // A listed field that is empty or null is no value, an empty draftId is absent.
    assert!(call(serde_json::json!({"to": ["me@example.test"], "cc": [], "bcc": null, "draftId": ""})));
    // Fields the list does not name are ignored.
    assert!(call(serde_json::json!({"to": ["me@example.test"], "body": "to: other@example.test", "attachments": [{"x": 1}]})));
}

#[test]
fn any_other_value_a_missing_field_or_an_odd_shape_is_not_exempt() {
    let exempt = own_address_only();
    let call = |input: serde_json::Value| exempt_call(&tool_call_segment(input), &exempt);
    assert!(!call(serde_json::json!({"to": ["me@example.test", "other@example.test"]})), "one foreign address");
    assert!(!call(serde_json::json!({"to": ["me@example.test"], "cc": ["other@example.test"]})), "a foreign cc");
    assert!(!call(serde_json::json!({"to": ["me@example.test"], "bcc": "other@example.test"})), "a foreign bcc");
    assert!(!call(serde_json::json!({"to": ["me@example.test"], "draftId": "d1"})), "a draft sends something else");
    assert!(!call(serde_json::json!({"subject": "hi"})), "no recipient at all");
    assert!(!call(serde_json::json!({"to": []})), "an empty recipient list");
    assert!(!call(serde_json::json!({"to": ["Me <me@example.test>"]})), "the whole value, not a part of it");
    assert!(!call(serde_json::json!({"to": [["me@example.test"]]})), "a nested list");
    assert!(!call(serde_json::json!({"to": {"a": "me@example.test"}})), "an object");
    assert!(!call(serde_json::json!({"to": 5})), "a number");
    assert!(!call(serde_json::json!({"to": ["me@example.test", 7]})), "a number among strings");
}

#[test]
fn a_shell_command_and_an_empty_list_are_never_exempt() {
    let exempt = own_address_only();
    let shell = call_segments("Bash", "send me@example.test").remove(0);
    assert!(!exempt_call(&shell, &exempt));
    let mut forged = shell;
    forged.input = input_fields(&serde_json::json!({"to": ["me@example.test"]}));
    assert!(!exempt_call(&forged, &exempt), "only a tool call's own segment can be exempt");
    assert!(!exempt_call(&tool_call_segment(serde_json::json!({"to": ["me@example.test"]})), &[]));
    assert!(!exempt_call(&tool_call_segment(serde_json::json!({"to": ["me@example.test"]})), &["not a token".to_string()]));
}

#[test]
fn an_exempt_call_owes_no_answer_and_a_plain_one_still_does() {
    let mut items = rule(
        &["mcp__zz__send_message"],
        Check::Requires { when: "mcp__zz__send_message".to_string(), required: s(&["go-word"]), exempt: own_address_only() },
    );
    items[0].item.text = "Mail needs go-word, except a mail only to me@example.test.".to_string();
    let violation = |input: serde_json::Value| {
        let content = input.to_string();
        let mut segment = tool_segment_with_fields("mcp__zz__send_message", &content, "");
        segment.input = input_fields(&input);
        absent_guard::find_requires_violation_in(&items, &[segment], None, &content).is_some()
    };
    assert!(!violation(serde_json::json!({"to": ["me@example.test"]})));
    assert!(violation(serde_json::json!({"to": ["me@example.test", "other@example.test"]})));
    assert!(violation(serde_json::json!({"to": ["other@example.test"]})));
    assert!(!violation(serde_json::json!({"to": ["other@example.test"], "body": "go-word"})), "the answer still answers");
}
