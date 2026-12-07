//! Tests that a reply's length is judged on the assistant's own words: quoted lines and
//! code blocks are left out, and no single quote or fence exempts the whole reply.

use super::*;

const NEW_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block","owner_reading_only":true,
       "any_of":[],"none_of":[],"min_chars":1000,"reminder":"Over 1000 characters."}
    ]"#;

/// A rulebook written before this change: it still carries the two whole-reply escapes.
const OLD_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block","owner_reading_only":true,
       "any_of":[],"none_of":["\n> ","```"],"min_chars":1000,"reminder":"Over 1000 characters."}
    ]"#;

fn held(rulebook: &str, reply: &str) -> bool {
    guard_verdict(Some(rulebook), reply, "Kun je het even uitleggen?", false, None).block_reason.is_some()
}

fn words(n: usize) -> String {
    "x".repeat(n)
}

#[test]
fn one_quoted_line_no_longer_exempts_a_long_reply() {
    let reply = format!("{}\n> one quoted line\n{}", words(900), words(300));
    assert!(held(NEW_RULEBOOK, &reply));
    assert!(held(OLD_RULEBOOK, &reply), "an old rulebook's escape is not honoured");
}

#[test]
fn one_code_fence_no_longer_exempts_a_long_reply() {
    let reply = format!("{}\n```\nlet a = 1;\n```\n{}", words(900), words(300));
    assert!(held(NEW_RULEBOOK, &reply));
    assert!(held(OLD_RULEBOOK, &reply), "an old rulebook's escape is not honoured");
}

#[test]
fn a_long_blockquote_with_short_own_words_passes() {
    let quote = format!("> {}\n> {}", words(900), words(900));
    let reply = format!("Short intro.\n{quote}\nShort outro.");
    assert!(!held(NEW_RULEBOOK, &reply));
    assert!(!held(OLD_RULEBOOK, &reply));
    let indented = format!("Intro.\n   > {}", words(2000));
    assert!(!held(NEW_RULEBOOK, &indented), "an indented quote line is a quote too");
}

#[test]
fn a_long_code_fence_with_short_own_words_passes() {
    let reply = format!("Here it is.\n```rust\n{}\n```\nDone.", words(3000));
    assert!(!held(NEW_RULEBOOK, &reply));
    assert!(!held(OLD_RULEBOOK, &reply));
    let tilde = format!("Here it is.\n~~~\n{}\n~~~\nDone.", words(3000));
    assert!(!held(NEW_RULEBOOK, &tilde));
}

#[test]
fn an_unclosed_fence_runs_to_the_end() {
    let reply = format!("Short.\n```\n{}", words(3000));
    assert!(!held(NEW_RULEBOOK, &reply), "the code runs to the end, so none of it is the assistant's words");
    let own_after = format!("```\ncode\n```\n{}", words(1200));
    assert!(held(NEW_RULEBOOK, &own_after), "words after a closed fence still count");
    assert_eq!(visible_chars("a\n```\nb\n~~~\nc"), 1, "a ~~~ line inside a ``` fence does not close it");
}

#[test]
fn link_addresses_stay_uncounted_and_own_words_are_counted_as_written() {
    let link = format!("[the page](https://example.test/{})", "a".repeat(300));
    assert!(!held(NEW_RULEBOOK, &format!("{} {link}", words(900))));
    assert!(held(NEW_RULEBOOK, &words(1001)));
    assert!(!held(NEW_RULEBOOK, &words(1000)));
    assert_eq!(own_words("a\n> q\nb\n```\nc\n```\nd"), "a\nb\nd");
}

#[test]
fn the_retired_escapes_still_work_in_a_rule_without_a_length_limit() {
    let rulebook = r#"[{"id":"some-other","any_of":["gepusht"],"none_of":["```"],"reminder":"r"}]"#;
    assert!(held(rulebook, "ik heb gepusht"));
    assert!(!held(rulebook, "ik heb gepusht\n```\ncode\n```"), "a rule with no min_chars keeps its fence escape");
}
