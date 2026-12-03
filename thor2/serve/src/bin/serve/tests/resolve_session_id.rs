use super::*;

#[test]
fn a_real_session_id_is_used_as_is() {
    let payload = serde_json::json!({"session_id": "abc-123"});
    assert_eq!(resolve_session_id(&payload), "abc-123");
}

/// Two calls that both lack a `session_id` never resolve to the same value:
/// a shared bucket (the bare literal `"hook"` once was one) would let
/// `served_ids_in_session` hand one caller's history to the other, the
/// cross-session leak `judgement_debt`'s session filter exists to prevent.
#[test]
fn two_payloads_missing_session_id_never_resolve_to_the_same_identity() {
    let missing = serde_json::json!({});
    let a = resolve_session_id(&missing);
    let b = resolve_session_id(&missing);
    assert_ne!(a, b, "two separate invocations must never share one manufactured identity");
}

#[test]
fn a_missing_session_id_is_never_the_old_shared_literal() {
    let payload = serde_json::json!({});
    assert_ne!(
        resolve_session_id(&payload),
        "hook",
        "the fallback must no longer be a constant every caller could collide on"
    );
}

#[test]
fn an_empty_string_session_id_is_treated_the_same_as_a_missing_one() {
    let payload = serde_json::json!({"session_id": ""});
    let a = resolve_session_id(&payload);
    let b = resolve_session_id(&payload);
    assert_ne!(a, b, "an empty string is not a real identity either, and must not become one shared bucket");
}

#[test]
fn a_non_string_session_id_falls_back_the_same_way() {
    let payload = serde_json::json!({"session_id": 12345});
    assert_ne!(resolve_session_id(&payload), "12345");
    assert_ne!(resolve_session_id(&payload), "hook");
}
