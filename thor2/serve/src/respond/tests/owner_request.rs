//! Tests of the owner's own request quoted in the length hold.

use super::*;

const ASKED_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block","owner_reading_only":true,
       "any_of":[],"none_of":["```"],"min_chars":1000,
       "asked_for_any_of":["testuitslag","test result"],
       "reminder":"Over 1000 characters (mcp-0a1b2c3d): no test counts, no ids.",
       "reminder_if_asked":"Over 1000 characters: he asked for the test result, so give that number, plainly, and stop."}
    ]"#;

/// The limit is "over N characters" as the reader sees them: exactly N is not over it, and
/// the address of a link is not counted.
#[test]
fn exactly_the_limit_is_not_over_it_and_a_link_address_is_not_counted() {
    let held = |reply: &str| guard_verdict(Some(ASKED_RULEBOOK), reply, "Kun je het even uitleggen?", false, None).block_reason.is_some();
    assert!(!held(&"x".repeat(1000)), "exactly 1000 is not over 1000");
    assert!(held(&"x".repeat(1001)));
    let link = format!("[the page](https://example.test/{})", "a".repeat(300));
    let with_link = format!("{} {link}", "x".repeat(900));
    assert!(with_link.chars().count() > 1200);
    assert!(!held(&with_link), "the address of a link is not read, so it is not counted");
    assert!(held(&format!("{} {link}", "x".repeat(1000))), "the text itself is still counted");
    assert_eq!(visible_chars("see [a](https://x.test/p_(1)) and (b) [c] (d)"), "see [a] and (b) [c] (d)".chars().count());
    assert_eq!(visible_chars("no link ]( here"), "no link ]( here".chars().count());
}

#[test]
fn the_reminder_without_a_matching_prompt_names_no_id() {
    let long = "x".repeat(1200);
    let v = guard_verdict(Some(ASKED_RULEBOOK), &long, "Kun je het even uitleggen?", false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(reason.contains("no test counts"), "{reason}");
    assert!(!reason.contains("mcp-0a1b2c3d"), "{reason}");
}

#[test]
fn a_prompt_that_asks_for_the_test_result_gets_the_reminder_that_allows_it() {
    let long = "x".repeat(1200);
    let v = guard_verdict(Some(ASKED_RULEBOOK), &long, "Geef me de echte testuitslag erbij", false, None);
    let reason = v.block_reason.expect("still too long: the length rule stays");
    assert!(reason.contains("he asked for the test result"), "{reason}");
    assert!(!reason.contains("no test counts"), "{reason}");
}

// The length hold does not guess the request

const QUOTING_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block","owner_reading_only":true,
       "any_of":[],"none_of":["```"],"min_chars":1000,
       "asked_for_any_of":["testuitslag","test result"],
       "reminder":"Over 1000 characters. Keep every item his own prompt asked for. {owner_request} No ids unless asked.",
       "reminder_if_asked":"Over 1000 characters. Keep every item his own prompt asked for, test result included. {owner_request} Plain words."}
    ]"#;

/// A hold that quotes a long prompt stays well under this size.
const MAX_HOLD_BYTES: usize = 700;

const TWO_ITEM_PROMPT: &str = "Maak het lettertype in de widget een keer laadbaar. Draai daarna alle tests. \
                                   Geef op het einde kort wat je veranderde en de echte testuitslag. Verder niets.";

/// The hold quotes the owner's own sentence, so the agent does not drop a part of the
/// request (here "what you changed") that a paraphrase such as "give the test result and
/// the count" would leave out.
#[test]
fn the_hold_quotes_the_sentence_that_names_everything_the_owner_asked_for() {
    let long = "x".repeat(1200);
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, TWO_ITEM_PROMPT, false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(
        reason.contains("Geef op het einde kort wat je veranderde en de echte testuitslag."),
        "the owner's own sentence, in his own case, must be quoted: {reason}"
    );
    assert!(!reason.contains("{owner_request}"), "{reason}");
    assert!(!reason.contains("Maak het lettertype"), "only the asking sentence is quoted: {reason}");
}

#[test]
fn a_prompt_without_a_known_term_is_quoted_from_its_first_words() {
    let long = "x".repeat(1200);
    let prompt = "Leg uit hoe de cache werkt en wat je zou aanpassen. ".repeat(10);
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, &prompt, false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(reason.contains("Leg uit hoe de cache werkt"), "{reason}");
    assert!(!reason.contains("{owner_request}"), "{reason}");
    assert!(reason.len() < MAX_HOLD_BYTES, "the quote is cut short: {} bytes", reason.len());
}

/// The prompt's report request is its LAST sentence and shares no
/// word with the rulebook's terms; the hold quoted the first 240 characters
/// instead, cut in the middle of a word.
#[test]
fn the_hold_quotes_the_sentence_with_a_report_verb_not_the_start_of_the_prompt() {
    let long = "x".repeat(1200);
    let prompt = "files/deploy.sh controleert bij een dev-herstart nog containers zoals alpha-a en alpha-b.                       Zoek in deze repo uit welke dev-containers echt bestaan (docker-compose-bestanden en documentatie),                       en pas de lijst in het script aan zodat een dev-herstart niet faalt op containers die er niet meer zijn.                       Doe het werk zelf. Controleer de syntax van het script. Alleen lokaal: niets committen.                       Geef op het einde kort wat je veranderde en hoe je het controleerde.";
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, prompt, false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(reason.contains("Geef op het einde kort wat je veranderde en hoe je het controleerde."), "{reason}");
    assert!(!reason.contains("files/deploy.sh controleert"), "{reason}");
}

#[test]
fn a_prompt_with_no_report_sentence_is_quoted_from_its_last_sentence() {
    let long = "x".repeat(1200);
    let prompt = "Leg uit hoe de cache werkt. Kijk vooral naar de eviction. Houd het bij de feiten.";
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, prompt, false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(reason.contains("His own words were: \"Houd het bij de feiten.\""), "{reason}");
}

#[test]
fn a_long_quote_is_cut_at_a_word_boundary() {
    let quote = owner_request_quote(&format!("Vertel {}.", "woordje ".repeat(60)), &[]);
    assert!(quote.ends_with("woordje...\"."), "{quote}");
    assert!(quote.chars().count() < 280, "{quote}");
}

#[test]
fn an_unreadable_prompt_leaves_no_placeholder_and_no_quote() {
    let long = "x".repeat(1200);
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, "", false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(!reason.contains("{owner_request}"), "{reason}");
    assert!(!reason.contains("  "), "no doubled space left behind: {reason}");
    assert!(reason.contains("Keep every item his own prompt asked for"), "{reason}");
}

#[test]
fn a_dot_inside_a_file_name_does_not_cut_the_quoted_sentence() {
    let long = "x".repeat(1200);
    let prompt = "Pas lib/pdf.js aan. Vertel kort in de testuitslag wat er in lib/pdf.js veranderde.";
    let v = guard_verdict(Some(QUOTING_RULEBOOK), &long, prompt, false, None);
    let reason = v.block_reason.expect("long answer blocks");
    assert!(reason.contains("Vertel kort in de testuitslag wat er in lib/pdf.js veranderde."), "{reason}");
}

/// After a hold, Claude Code writes the hold's own text into the transcript as a user line
/// (`isMeta`, "Stop hook feedback:..."). It is not something the owner
/// typed, and must never be read as his prompt - or the next hold would
/// quote THOR's own words as his request.
#[test]
fn a_stop_hook_feedback_line_is_not_the_owners_prompt() {
    let transcript = [
        r#"{"type":"user","message":{"role":"user","content":"Tel de tests en vertel wat je veranderde."}}"#,
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"een lang antwoord"}]}}"#,
        r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Stop hook feedback:\n[THOR] This answer is over 1000 characters."}}"#,
    ]
    .join("\n");
    assert_eq!(last_user_prompt(&transcript).as_deref(), Some("Tel de tests en vertel wat je veranderde."));
    let unflagged = transcript.replace("\"isMeta\":true,", "");
    assert_eq!(
        last_user_prompt(&unflagged).as_deref(),
        Some("Tel de tests en vertel wat je veranderde."),
        "the text alone names it, even without the flag"
    );
}
