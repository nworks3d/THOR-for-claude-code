use super::*;
use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

fn ranked(id: &str, check: Option<Check>, severity: Option<Severity>) -> RankedItem {
    RankedItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: some fact"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
            severity,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check,
        },
        via: None,
    }
}

/// Why: a program reading `--json` is the "door" the
/// task's own instructions name - its shape has to be boring and stable.
/// Proves the exact key SET the task documents, both ways: a prohibition
/// row carries `matched_literal`, an advice row does not carry the key AT
/// ALL (not `null` - an absent key), `severity` is always present, `null`
/// only when the item carries none, and `shown` is always present - a
/// plain bool, `true` when the id is in `shown_ids`, `false` when it is
/// not, never skipped either way (unlike `matched_literal`, this key is
/// not optional: a reader must be able to tell "not shown" from "field
/// omitted").
#[test]
fn json_rows_carry_exactly_the_documented_keys() {
    let prohibited = ranked(
        "p1",
        Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
        Some(Severity::Irreversible),
    );
    let advice = ranked("a1", None, None);
    let shown_ids: std::collections::HashSet<&str> = ["p1"].into_iter().collect();
    let rows = check_rows(&[prohibited, advice], &shown_ids, "git push --force", None);
    let json = serde_json::to_value(&rows).unwrap();
    let arr = json.as_array().expect("must be a JSON array");
    assert_eq!(arr.len(), 2);

    let p = arr[0].as_object().expect("row must be a JSON object");
    let mut p_keys: Vec<&str> = p.keys().map(String::as_str).collect();
    p_keys.sort_unstable();
    assert_eq!(p_keys, vec!["id", "kind", "matched_literal", "severity", "shown", "text", "verdict"]);
    assert_eq!(p["id"], "p1");
    assert_eq!(p["kind"], "rule");
    assert_eq!(p["severity"], "irreversible");
    assert_eq!(p["verdict"], "prohibition");
    assert_eq!(p["matched_literal"], "--force");
    assert_eq!(p["shown"], true, "p1 is in shown_ids");

    let a = arr[1].as_object().expect("row must be a JSON object");
    let mut a_keys: Vec<&str> = a.keys().map(String::as_str).collect();
    a_keys.sort_unstable();
    assert_eq!(
        a_keys,
        vec!["id", "kind", "severity", "shown", "text", "verdict"],
        "matched_literal must be ABSENT for advice, not merely null - shown stays present either way"
    );
    assert_eq!(a["severity"], serde_json::Value::Null, "a missing severity serialises as null, never omitted");
    assert_eq!(a["verdict"], "advice");
    assert_eq!(a["shown"], false, "a1 is not in shown_ids");
}

/// `check --json` and `why --json` must build rows through the identical
/// function - proven here by exercising `check_rows` directly against a
/// SET (`served.all` in production, marked against `served.selection.
/// shown`), never against a single hand-picked item, so an ordering bug
/// in the zip-based construction (`check_rows`'s own `.zip(verdicts)`)
/// would show up as a wrong id/verdict pairing rather than passing by
/// luck.
#[test]
fn rows_stay_paired_with_the_right_item_across_several_at_once() {
    let items = vec![
        ranked("i0", None, None),
        ranked("i1", Some(Check::Forbidden { literals: vec!["bad".to_string()] }), None),
        ranked("i2", None, Some(Severity::HouseStyle)),
    ];
    let shown_ids: std::collections::HashSet<&str> = ["i0", "i2"].into_iter().collect();
    // A command the fixtures' own anchor ("git push") reaches: a
    // Command-bound check is classified in the unit of a segment its
    // anchor reaches, exactly as the command guard reads it.
    let rows = check_rows(&items, &shown_ids, "git push this is bad", None);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].id, "i0");
    assert_eq!(rows[0].verdict, "advice");
    assert!(rows[0].shown, "i0 is in shown_ids");
    assert_eq!(rows[1].id, "i1");
    assert_eq!(rows[1].verdict, "prohibition");
    assert_eq!(rows[1].matched_literal.as_deref(), Some("bad"));
    assert!(!rows[1].shown, "i1 is NOT in shown_ids - a prohibition can be unshown too");
    assert_eq!(rows[2].id, "i2");
    assert_eq!(rows[2].verdict, "advice");
    assert!(rows[2].shown, "i2 is in shown_ids");
}
