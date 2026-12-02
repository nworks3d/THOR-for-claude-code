//! Fixtures shared by the two-tracks tests (`two_tracks_at_the_write`,
//! `two_tracks_receipt_and_revise`).

#![allow(dead_code)]

use serde_json::json;

/// Every dispute carries its reason (a dispute without one is refused).
pub const WHY: &str = "refusing these calls is the intent here, and the rule stays true as written";

pub fn heavy(v: serde_json::Value) -> serde_json::Value {
    let mut v = v;
    v["severity"] = json!("irreversible");
    v
}

pub fn command_target(value: &str) -> serde_json::Value {
    json!([{ "kind": "command", "value": value }])
}
