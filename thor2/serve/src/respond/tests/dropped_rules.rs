//! Rulebook entries the loaders leave out are returned with the reason.

use super::*;

const MIXED: &str = r#"[
  {"id":"fine","any_of":["x"],"reminder":"say it"},
  {"id":"no-reminder","any_of":["y"]},
  {"any_of":["z"],"reminder":7}
]"#;

#[test]
fn an_entry_without_a_reminder_is_returned_with_its_reason() {
    let (rules, dropped) = parse_rules_checked(MIXED);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "fine");
    assert_eq!(
        dropped,
        vec![
            DroppedRule { id: "no-reminder".to_string(), reason: DROPPED_NO_REMINDER },
            DroppedRule { id: "(no id)".to_string(), reason: DROPPED_NO_REMINDER },
        ]
    );
    assert_eq!(parse_rules(MIXED).len(), 1, "the plain loader still skips them");
}

#[test]
fn the_opt_in_loader_returns_the_same_dropped_entries() {
    let (rules, dropped) = parse_opt_in_rules_checked(MIXED);
    assert_eq!(rules.len(), 1);
    assert_eq!(dropped.len(), 2);
    assert_eq!(dropped[0].id, "no-reminder");
    assert_eq!(parse_opt_in_rules(MIXED).len(), 1);
}

#[test]
fn a_rulebook_that_is_not_a_list_drops_nothing_by_entry() {
    let (rules, dropped) = parse_rules_checked("not json");
    assert!(rules.is_empty() && dropped.is_empty());
}
