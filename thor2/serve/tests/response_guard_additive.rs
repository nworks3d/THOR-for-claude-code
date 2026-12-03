//! The capabilities of `respond.rs` - a positional escape via `before`, a
//! `tier` that can resolve to WARN instead of BLOCK, a structural
//! `none_of_patterns` escape (commit shas, `path:line` citations) and a
//! `list_request_any_of` exemption gated on the owner's own prompt - are
//! additive: a rulebook that carries none of these fields parses and
//! evaluates the same through the plain path and the opt-in path.
//!
//! The tests run on a fixture, never on a rulebook file of the machine, so a
//! result never depends on a configuration a person is free to edit.

use serve::respond;

/// A rulebook in the shape every deployment had before `before`/`tier`
/// existed: two rules, neither carrying either field.
const RULEBOOK_WITHOUT_THE_NEW_FIELDS: &str = r#"[
  {
    "id": "ask-user-to-commit-push",
    "any_of": ["zal ik pushen", "zal ik committen"],
    "none_of": ["vals alarm", "any_of"],
    "reminder": "Do it rather than asking."
  },
  {
    "id": "no-plain-language-tldr",
    "any_of": ["md5", "gepusht"],
    "none_of": ["tldr", "any_of"],
    "min_chars": 600,
    "reminder": "Open with a plain summary."
  }
]"#;

/// Both parsers see the same number of rules in a rulebook without the opt-in fields.
#[test]
fn a_rulebook_without_the_new_fields_parses_to_the_same_count_through_both_paths() {
    let old = respond::parse_rules(RULEBOOK_WITHOUT_THE_NEW_FIELDS);
    let new = respond::parse_opt_in_rules(RULEBOOK_WITHOUT_THE_NEW_FIELDS);
    assert_eq!(old.len(), new.len(), "both parsers must see the same number of rules");
    assert_eq!(old.len(), 2, "the fixture must actually parse, or this test proves nothing");
}

/// A rule that asks for none of the opt-in fields must get every default: no
/// positional constraint, BLOCK, no structural escape, no list exemption.
/// Anything else would change what an existing deployment does the moment
/// the code lands under it.
#[test]
fn a_rule_asking_for_neither_field_defaults_to_no_position_and_block() {
    let rules = respond::parse_opt_in_rules(RULEBOOK_WITHOUT_THE_NEW_FIELDS);
    assert!(!rules.is_empty());
    for rule in rules {
        assert!(rule.before.is_empty(), "rule '{}' must default to no positional constraint", rule.base.id);
        assert_eq!(rule.tier, respond::Tier::Block, "rule '{}' must default to Block", rule.base.id);
        assert!(rule.none_of_patterns.is_empty(), "rule '{}' must default to no pattern escape", rule.base.id);
        assert!(rule.list_request_any_of.is_empty(), "rule '{}' must default to no list exemption", rule.base.id);
    }
}

/// A rulebook without the opt-in fields blocks the same replies through both
/// paths. For a battery built from the
/// fixture's own trigger vocabulary plus a compliant reply, an empty reply
/// and a below-the-floor reply, the old path and the new path must agree
/// exactly, and the new path must never produce a WARN, since nothing in
/// this fixture asks for one.
#[test]
fn an_untouched_rulebook_blocks_identically_through_the_new_path() {
    let text = RULEBOOK_WITHOUT_THE_NEW_FIELDS;
    let long = |s: &str| format!("{s} {}", "detail ".repeat(100));

    let messages = [
        String::new(),
        "gepusht".to_string(),
        "zal ik pushen naar main?".to_string(),
        long("the md5 came back clean."),
        long("TLDR: het werkt. the md5 came back clean."),
    ];

    let mut fired = 0usize;
    for msg in &messages {
        let old = respond::block_reason(Some(text), msg);
        let verdict = respond::guard_verdict(Some(text), msg, "", false, None);
        assert_eq!(old, verdict.block_reason, "block verdict diverged for: {msg:?}");
        assert!(verdict.warn_reason.is_none(), "nothing here asks for a warn: {msg:?}");
        if old.is_some() {
            fired += 1;
        }
    }
    assert!(fired >= 2, "the battery must exercise real fires, not just agree on silence; got {fired}");
}
