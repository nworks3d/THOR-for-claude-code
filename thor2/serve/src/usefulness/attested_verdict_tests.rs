#![cfg(test)]

use super::*;
use crate::attest::fixture::{attested_mark, attested_mark_unverified, SESSION};

fn declare_rule(store: &mut EventStore, id: &str) {
    let item = model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: "Run git status before a commit to see what is staged.".to_string(),
        bindings: vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "git status".to_string(),
        }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("A commit made without git status never staged the wrong file.".to_string()),
        check: None,
    };
    model::store::declare(store, "s", "l", "a", &item).unwrap();
}

fn fired(store: &mut EventStore, id: &str, times: usize) {
    for i in 0..times {
        let at = format!("2026-09-28T00:{:02}:{:02}Z", i / 60, i % 60);
        crate::deliver::record_delivery(store, &crate::deliver::nth_session(SESSION, i), SESSION, ASSISTANT_DELIVERY_ACTOR, &at, &[id.to_string()]);
    }
}

/// R12.5: a verdict from the command line (no stamp) and one from a
/// second client (stamped, but with no tool call id) are written, verified
/// at the Stop as unattested, and clear nothing.
#[test]
fn an_unattested_verdict_clears_no_debt() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    declare_rule(&mut store, "fx-rule");
    fired(&mut store, "fx-rule", 41);
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&41));
    crate::mark::record_useful(&mut store, "cli", "cli", "cli", "2026-09-28T01:00:00Z", "fx-rule", None).unwrap();
    let side = model::store::Att { args_sha256: "0".repeat(64), ..Default::default() };
    crate::mark::record_useful(&mut store, SESSION, "mcp", "mcp", "2026-09-28T01:00:01Z", "fx-rule", Some(&side))
        .unwrap();
    crate::attest::record_write_verifications_in(&mut store, SESSION, Some(root.path()));
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&41), "no unattested verdict resets the count");
    assert_eq!(unattested_verdicts(&store).unwrap(), 2);
    assert_eq!(model::store::judgement_debt_in_project(&store, None).unwrap(), vec!["fx-rule".to_string()], "the model mirror agrees");
}

/// G12.4: an attested verdict clears the debt - from the Stop that
/// verifies it, not before - and firings after it count again.
#[test]
fn an_attested_verdict_clears_it_from_the_verifying_stop() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    fired(&mut store, "fx-rule", 41);
    attested_mark_unverified(&mut store, root.path(), SESSION, "fx-rule", false, "toolu_V1");
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&41), "not verified yet");
    assert_eq!(unattested_verdicts(&store).unwrap(), 1);
    crate::attest::record_write_verifications_in(&mut store, SESSION, Some(root.path()));
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&0), "cleared from the verifying Stop");
    assert_eq!(unattested_verdicts(&store).unwrap(), 0);
    fired(&mut store, "fx-rule", 3);
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&3));
    attested_mark(&mut store, root.path(), SESSION, "fx-rule", true, "toolu_V2");
    assert_eq!(served_since_last_verdict(&store).unwrap().get("fx-rule"), Some(&0), "a noise verdict clears it the same way");
}
