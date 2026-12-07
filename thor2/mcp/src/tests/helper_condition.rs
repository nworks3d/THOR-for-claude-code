use super::*;

/// A note about helpers, bound to the tool only when it is sent to a helper.
async fn remember_bound_to(id: &str, anchor: &str) -> String {
    let srv = server_knowing(&["docs-fixture"]);
    let mut args = base_remember(id);
    args.text = "a message to a running helper does not redirect it; start a new helper".to_string();
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "command".to_string(), value: anchor.to_string() }];
    srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await
}

#[tokio::test]
async fn remember_accepts_the_helper_condition_on_a_tool() {
    let reply = remember_bound_to("helper-note-1", "SendMessage to=<helper>").await;
    assert!(reply.starts_with("stored"), "{reply}");
}

#[tokio::test]
async fn remember_refuses_a_malformed_condition_in_plain_words() {
    let reply = remember_bound_to("helper-note-2", "SendMessage to=<somebody>").await;
    assert!(!reply.starts_with("stored"), "{reply}");
    assert!(reply.contains("<tool> <field>=<helper>"), "{reply}");
}
