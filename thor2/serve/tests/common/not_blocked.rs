//! The assertions on whether a hook answer is a block decision.
#![allow(dead_code)]

/// `out` must not be a block decision. This is not the same as "must be empty":
/// a touched file may carry the same item as an ordinary path binding, which the
/// informational surface renders as context on every touch whatever the guard
/// under test does. Only a real `{"decision":"block", ...}` counts as a block.
pub fn assert_not_blocked(out: &str) {
    if out.trim().is_empty() {
        return;
    }
    let v: serde_json::Value =
        serde_json::from_str(out).unwrap_or_else(|e| panic!("expected valid JSON or empty output, got a parse error {e}: {out}"));
    assert_ne!(v.get("decision"), Some(&serde_json::Value::String("block".to_string())), "must not be a block decision: {out}");
}

/// True when `out` is a `{"decision":"block", ...}` hook answer; empty or unparsable output is not a block.
pub fn blocked(out: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(out.trim()).ok().and_then(|v| v.get("decision").cloned()) == Some(serde_json::json!("block"))
}
