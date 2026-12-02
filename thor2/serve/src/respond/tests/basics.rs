//! Tests of the plain rulebook: the floor, tiers, positions and the rulebook beside the store.

use super::*;

/// Why: a long technical answer with a commit hash and
/// no TLDR goes out unchallenged. It was true for a whole session.
#[test]
fn a_long_technical_answer_without_tldr_is_blocked() {
    let msg = long("the commit fsck run is done, all gepusht");
    let reason = block_reason(Some(RULEBOOK), &msg).expect("must fire");
    assert!(reason.contains("TLDR"), "{reason}");
}

#[test]
fn the_same_answer_with_a_tldr_passes() {
    let msg = long("TLDR: it works. the commit fsck run is done, all gepusht");
    assert!(block_reason(Some(RULEBOOK), &msg).is_none());
}

/// The min_chars floor: a two-line status note with one technical word is
/// not a report and must not be blocked
/// 230-char closing line blocked for the word "pushed").
#[test]
fn a_short_technical_note_is_below_the_floor_and_passes() {
    assert!(block_reason(Some(RULEBOOK), "commit done, gepusht").is_none());
}

/// The none_of escape: a message discussing the rule itself must not trip
/// it. "any_of" appears in every rule's own none_of exactly for this.
#[test]
fn discussing_the_rulebook_does_not_trip_a_rule() {
    let msg = long("the tldr rule has any_of [md5, commit ] and fires on a commit ");
    assert!(block_reason(Some(RULEBOOK), &msg).is_none());
}

#[test]
fn capability_amnesia_is_caught_regardless_of_length() {
    let reason = block_reason(Some(RULEBOOK), "kun je checken wat er in staat?").expect("must fire");
    assert!(reason.contains("yourself"), "{reason}");
}

/// Fail-open: a broken or absent rulebook blocks nothing.
#[test]
fn a_broken_or_absent_rulebook_blocks_nothing() {
    assert!(block_reason(None, &long("commit fsck gepusht")).is_none());
    assert!(block_reason(Some("{ not json"), &long("commit fsck gepusht")).is_none());
    assert!(block_reason(Some("[]"), &long("commit fsck gepusht")).is_none());
}

#[test]
fn the_rulebook_sits_beside_the_store() {
    let p = default_rulebook_path(Path::new("C:/Users/x/thor2/thor.db"));
    assert!(p.ends_with("guard-response-rulebook.json"));
    assert_eq!(p.parent(), Some(Path::new("C:/Users/x/thor2")));
}

// ---------------------------------------------------------- position
//
// Deliberately does NOT put the summary marker ("tldr"/"kort:") in
// `none_of` the way the live rulebook does: that would let the OLD,
// position-blind escape pass these tests for the wrong reason. Here the
// ONLY thing that can excuse a match is the NEW `before` field, so a
// passing test actually proves the positional check works.
const POSITIONED_RULEBOOK: &str = r#"[
      {"id":"tldr-positioned",
       "any_of":["commit ","fsck","gepusht"],
       "none_of":["any_of"],
       "before":["tldr","kort:"],
       "min_chars":600,
       "reminder":"open with a TLDR before the jargon"}
    ]"#;

fn long_prefix(marker: &str) -> String {
    format!("{marker} {}", "detail ".repeat(100))
}

fn long_suffix(marker: &str) -> String {
    format!("{} {marker}", "detail ".repeat(100))
}

/// Why: a summary that genuinely comes first, before
/// any jargon, still trips a summary-first rule - the shape of the b01
/// false block (RESPONSE-GUARD-BLIND.md), fixed here at the position
/// level instead of by growing the escape vocabulary.
#[test]
fn a_reply_that_opens_with_a_summary_then_jargon_does_not_trip_the_rule() {
    let msg = format!("TLDR: it works. {}", long_suffix("commit "));
    assert!(guard_verdict(Some(POSITIONED_RULEBOOK), &msg, "", false, None).block_reason.is_none());
}

/// Same words, reversed order: the jargon now comes first, so the rule
/// must fire - proves the check is genuinely about ORDER, not merely
/// presence of the summary marker somewhere in the text.
#[test]
fn the_same_words_in_the_other_order_trips_the_rule() {
    let msg = format!("{} TLDR: it works.", long_prefix("commit "));
    let reason = guard_verdict(Some(POSITIONED_RULEBOOK), &msg, "", false, None).block_reason.expect("must fire");
    assert!(reason.contains("before the jargon"), "{reason}");
}

/// No jargon at all: `any_of` never matches, so the positional escape is
/// never even asked to decide anything - `before` must never fire a rule
/// on its own.
#[test]
fn a_reply_with_no_jargon_at_all_never_trips_the_position_aware_rule() {
    let msg = format!("TLDR: it works. {}", "detail ".repeat(100));
    assert!(guard_verdict(Some(POSITIONED_RULEBOOK), &msg, "", false, None).block_reason.is_none());
}

/// A rulebook that never mentions `before` at all - every rule the owner
/// has shipped so far - must evaluate through the new path exactly as it
/// did through the old one. Reuses the pre-existing
/// `RULEBOOK`/`long` fixtures of `tests/mod.rs` so the comparison is apples to apples.
#[test]
fn a_rulebook_without_the_before_field_behaves_exactly_as_before() {
    let blocked = long("the commit fsck run is done, all gepusht");
    assert_eq!(block_reason(Some(RULEBOOK), &blocked), guard_verdict(Some(RULEBOOK), &blocked, "", false, None).block_reason);

    let compliant = long("TLDR: it works. the commit fsck run is done, all gepusht");
    assert_eq!(
        block_reason(Some(RULEBOOK), &compliant),
        guard_verdict(Some(RULEBOOK), &compliant, "", false, None).block_reason
    );

    let short = "commit done, gepusht";
    assert_eq!(block_reason(Some(RULEBOOK), short), guard_verdict(Some(RULEBOOK), short, "", false, None).block_reason);
}

// ------------------------------------------------------------- tier
const TIERED_RULEBOOK: &str = r#"[
      {"id":"warn-example","tier":"warn","any_of":["ik zou liever"],"none_of":["any_of"],
       "reminder":"consider phrasing this as a preference, not a directive"},
      {"id":"block-example","tier":"block","any_of":["nooit meer doen"],"none_of":["any_of"],
       "reminder":"this is a hard rule, not a suggestion"},
      {"id":"untiered-example","any_of":["mystery phrase"],"none_of":["any_of"],
       "reminder":"no tier key at all - must still behave like block"},
      {"id":"bogus-tier-example","tier":"maybe","any_of":["bogus phrase"],"none_of":["any_of"],
       "reminder":"an unrecognized tier value - must still behave like block"}
    ]"#;

/// Why: a rule the owner has explicitly marked WARN
/// (SPEC-ENFORCEMENT.md 1.1 - "emit text, never stop the action") still
/// ends up stopping the reply, because `respond/opt_in.rs` parsed the tier and
/// then discarded it.
#[test]
fn a_warn_tier_rule_never_blocks() {
    let v = guard_verdict(Some(TIERED_RULEBOOK), "ik zou liever dit anders zien", "", false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
    let warn = v.warn_reason.expect("the warn tier must still say something");
    assert!(warn.contains("preference"), "{warn}");
}

#[test]
fn a_block_tier_rule_still_blocks() {
    let v = guard_verdict(Some(TIERED_RULEBOOK), "dat nooit meer doen, begrepen?", "", false, None);
    let reason = v.block_reason.expect("a block-tier match must still block");
    assert!(reason.contains("hard rule"), "{reason}");
}

/// Today, every rule in every shipped rulebook has no `tier` key at all
/// and blocks when it fires. A rule with no tier, or with a tier value
/// this parser does not recognise, must default to that SAME behaviour -
/// never silently downgrade to non-blocking just because the field is
/// absent or misspelled.
#[test]
fn an_unknown_or_missing_tier_defaults_to_block() {
    let missing = guard_verdict(Some(TIERED_RULEBOOK), "a mystery phrase appears here", "", false, None);
    assert!(missing.block_reason.is_some(), "no tier key at all must still block");

    let bogus = guard_verdict(Some(TIERED_RULEBOOK), "a bogus phrase appears here", "", false, None);
    assert!(bogus.block_reason.is_some(), "an unrecognised tier value must still block");
}

/// A message that trips both a block-tier and a warn-tier rule at once:
/// the warn's text must never leak into the block reason (SPEC-
/// ENFORCEMENT.md 1.1: BLOCK requires a conclusive, cited violation, not
/// one diluted with a merely-possible one) and vice versa.
#[test]
fn block_and_warn_reasons_never_mix() {
    let msg = "ik zou liever dit anders zien, en dat nooit meer doen, begrepen?";
    let v = guard_verdict(Some(TIERED_RULEBOOK), msg, "", false, None);
    let block = v.block_reason.expect("block-example must still fire");
    let warn = v.warn_reason.expect("warn-example must still fire");
    assert!(!block.contains("preference"), "{block}");
    assert!(warn.contains("preference"), "{warn}");
    assert!(!warn.contains("hard rule"), "{warn}");
    assert!(block.contains("hard rule"), "{block}");
}
