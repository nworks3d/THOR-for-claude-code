//! Tests of rules gated on the prompt, the list exemption and the overview allowance.

use super::*;

const PROMPT_GATED_RULEBOOK: &str = r#"[
      {"id":"ask-commit","tier":"warn","only_if_prompt_any_of":["commit","push"],
       "any_of":["zal ik committen"],"none_of":[],"reminder":"Do not bounce his request back."}
    ]"#;

#[test]
fn a_rule_gated_on_the_prompt_fires_only_when_the_owner_asked_for_that() {
    let reply = "Alles groen. Zal ik committen?";
    let asked = guard_verdict(Some(PROMPT_GATED_RULEBOOK), reply, "Commit maar en push naar dev", false, None);
    assert!(asked.warn_reason.is_some(), "he asked for it: asking back is bouncing it");
    let not_asked = guard_verdict(Some(PROMPT_GATED_RULEBOOK), reply, "Ja", false, None);
    assert!(not_asked.warn_reason.is_none(), "he never asked for a commit: asking first is the standing rule");
    let unreadable = guard_verdict(Some(PROMPT_GATED_RULEBOOK), reply, "", false, None);
    assert!(unreadable.warn_reason.is_some(), "no prompt to read: the rule keeps applying");
}

// One short hold when two rules fire

const TWO_FIRE_RULEBOOK: &str = r#"[
      {"id":"no-tldr","tier":"block","any_of":["gepusht"],"none_of":["tldr"],"min_chars":600,
       "reminder":"LONG-TLDR: open with a TLDR in plain human language, what happened, does it work, what it means, no jargon, detail below it, and keep the whole answer under 1000 characters because the length rule counts all of it.",
       "short_reminder":"SHORT-TLDR: open with a plain-language TLDR."},
      {"id":"too-long","tier":"block","any_of":[],"none_of":["```"],"min_chars":1000,
       "reminder":"LONG-LENGTH: this answer is over 1000 characters, shorten it to the outcome and keep every item his own prompt asked for. {owner_request} Say what happened, then stop.",
       "short_reminder":"SHORT-LENGTH: stay under 1000 characters, keep every item asked for. {owner_request}"}
    ]"#;

#[test]
fn two_firing_rules_say_each_requirement_once_in_their_short_form() {
    let msg = format!("gepusht {}", "x".repeat(1200));
    let v = guard_verdict(Some(TWO_FIRE_RULEBOOK), &msg, "Geef kort wat je veranderde.", false, None);
    let reason = v.block_reason.expect("both fire");
    assert!(reason.contains("SHORT-TLDR") && reason.contains("SHORT-LENGTH"), "{reason}");
    assert!(!reason.contains("LONG-"), "{reason}");
    assert!(reason.contains("Geef kort wat je veranderde."), "the quote still rides: {reason}");
    assert!(reason.contains("refused an edit"), "the note about a refused edit is kept on purpose: {reason}");
    assert_eq!(reason.matches("refused an edit").count(), 1, "{reason}");
}

#[test]
fn one_firing_rule_keeps_its_full_reminder() {
    let msg = "x".repeat(1200).to_string();
    let v = guard_verdict(Some(TWO_FIRE_RULEBOOK), &msg, "", false, None);
    let reason = v.block_reason.expect("length fires alone");
    assert!(reason.contains("LONG-LENGTH") && !reason.contains("SHORT-"), "{reason}");
    assert!(!reason.contains("refused an edit"), "{reason}");
}

// --------------------------------------------------- FALSE BLOCK A: lists
const LIST_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block",
       "any_of":[],
       "none_of":["\n> ","```"],
       "min_chars":1000,
       "list_request_any_of":["lijst","overzicht","opsomming","rapport","alle ","welke ","list","overview","report","all the"],
       "reminder":"This answer is over 1000 characters."}
    ]"#;

/// A long, genuinely list-shaped reply: one intro line, forty bullet
/// lines. Well past `min_chars`.
fn long_list_reply() -> String {
    let mut s = String::from("Hier is de lijst met alle stappen:\n");
    for i in 1..=40 {
        s.push_str(&format!("- stap {i}: doe iets nuttigs met dit onderdeel van de taak\n"));
    }
    s
}

/// A long reply with NO list shape at all - plain running prose, also
/// well past `min_chars`, proves the exemption is for the LIST,
/// not merely for "a reply that follows a list-asking prompt".
fn long_prose_reply() -> String {
    format!(
        "Dit is een lang antwoord zonder enige lijst erin. {}",
        "Nog wat extra uitleg in doorlopende tekst zonder opsomming. ".repeat(20)
    )
}

/// A table is the list the owner asked for: one intro line and a markdown
/// table of forty rows passes after a prompt that asked for an overview,
/// and is still held after a prompt that asked for none.
#[test]
fn a_long_table_after_a_prompt_that_asked_for_an_overview_is_not_blocked() {
    let mut table = String::from("Per wallet:\n| wallet | resultaat | opmerking |\n|---|---|---|\n");
    for i in 1..=40 {
        table.push_str(&format!("| wallet {i} | plus {i} procent | geen bijzonderheden deze week |\n"));
    }
    assert!(table.chars().count() > 1000);
    let asked = guard_verdict(Some(LIST_RULEBOOK), &table, "Geef een overzicht per wallet", false, None);
    assert!(asked.block_reason.is_none(), "{:?}", asked.block_reason);
    let not_asked = guard_verdict(Some(LIST_RULEBOOK), &table, "Hoe ging het vandaag?", false, None);
    assert!(not_asked.block_reason.is_some(), "a table nobody asked for is still held for its length");
    assert!(!is_list_line("a | b"), "a pipe inside a sentence is no table row");
    assert!(!is_list_line("| alone"), "one pipe is no row");
}

/// A glossary entry and a numbered marker that closes with a colon are list lines; a bold
/// phrase inside a sentence, a bold line with no description and a bare number are not.
#[test]
fn a_glossary_entry_and_a_colon_numbered_marker_are_list_lines() {
    for line in ["**wallet**: the account that holds the coins", "**wallet:** the account that holds the coins", "  **Wallet**: x", "1: first step", "12) second step", "3. third step"] {
        assert!(is_list_line(line), "{line}");
    }
    for line in ["**wallet** is the account that holds the coins", "**wallet**:", "**wallet**: ", "****: nothing", "2026: the year", "1:2", "1", "plain prose: with a colon"] {
        assert!(!is_list_line(line), "{line}");
    }
}

/// Why: (FALSE BLOCK A): a list the owner explicitly
/// asked for was blocked purely for its length. Prompt asks for one
/// ("lijst", "alle"), reply genuinely is one - must pass.
#[test]
fn a_long_list_reply_after_a_prompt_that_asked_for_one_is_not_blocked() {
    let v = guard_verdict(Some(LIST_RULEBOOK), &long_list_reply(), "Kun je een lijst geven van alle stappen?", false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// Same long list reply, but the prompt never asked for one - the
/// exemption must not fire just because the reply happens to be
/// list-shaped; it needs the owner to have asked.
#[test]
fn the_same_long_list_reply_still_blocks_when_the_prompt_never_asked_for_one() {
    let v = guard_verdict(Some(LIST_RULEBOOK), &long_list_reply(), "Hoe los ik dit probleem op?", false, None);
    assert!(v.block_reason.is_some(), "no list was ever requested, so the length rule must still apply");
}

/// The prompt DID ask for an overview, but the reply is long prose, not
/// a list - the exemption is for the list, so this must still block.
/// This is the fixture that proves the check is genuinely about the
/// reply's SHAPE, not just about what the prompt said.
#[test]
fn a_long_prose_reply_still_blocks_even_when_the_prompt_asked_for_an_overview() {
    let v = guard_verdict(Some(LIST_RULEBOOK), &long_prose_reply(), "Geef je me nog een overzicht van de opties?", false, None);
    assert!(v.block_reason.is_some(), "the reply is prose, not a list, so it must still block");
}

// ------------------------------------- an explicit summary or overview
const OVERVIEW_RULEBOOK: &str = r#"[
      {"id":"answer-is-too-long","tier":"block",
       "any_of":[],
       "none_of":["\n> ","```"],
       "min_chars":1000,
       "overview_request_any_of":["samenvat","summar","overzicht","overview","lijst","list","opsomming"],
       "overview_max_chars":2500,
       "reminder":"This answer is over 1000 characters."}
    ]"#;

fn prose_of(chars: usize) -> String {
    let mut s = String::from("Dit is de samenvatting in lopende tekst. ");
    while s.chars().count() < chars {
        s.push_str("Nog een zin die uitlegt wat de gebruiker te zien krijgt. ");
    }
    s.chars().take(chars).collect()
}

/// THE CASE "Kan je eens samenvatten..." answered with a
/// ~1,100 character overview in prose. It was held; it must pass.
#[test]
fn an_overview_the_owner_asked_to_have_summarised_may_run_longer() {
    let prompt = "Kan je eens samenvatten wat de nieuwe gebruiker te zien krijgt?";
    let v = guard_verdict(Some(OVERVIEW_RULEBOOK), &prose_of(1100), prompt, false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
    for ask in ["Geef me een overzicht van de opties", "Please summarize the change", "Give me an overview", "Maak een lijst van de stappen", "list the options"] {
        let v = guard_verdict(Some(OVERVIEW_RULEBOOK), &prose_of(1800), ask, false, None);
        assert!(v.block_reason.is_none(), "{ask}: {:?}", v.block_reason);
    }
}

/// Longer is not endless: past the allowance the rule applies again.
#[test]
fn an_overview_past_the_allowance_is_still_held() {
    let prompt = "Kan je eens samenvatten wat de nieuwe gebruiker te zien krijgt?";
    let v = guard_verdict(Some(OVERVIEW_RULEBOOK), &prose_of(2600), prompt, false, None);
    assert!(v.block_reason.is_some(), "2600 characters is beyond the 2500 allowance");
}

/// The same 1,100 characters after a prompt that asked for no summary or
/// overview, or with no prompt text at all, are held as before.
#[test]
fn without_an_explicit_request_the_length_rule_is_unchanged() {
    let v = guard_verdict(Some(OVERVIEW_RULEBOOK), &prose_of(1100), "Hoe los ik dit probleem op?", false, None);
    assert!(v.block_reason.is_some());
    let v = guard_verdict(Some(OVERVIEW_RULEBOOK), &prose_of(1100), "", false, None);
    assert!(v.block_reason.is_some(), "an unreadable prompt never grants the allowance");
}

/// A rulebook from before the field existed behaves exactly as it did.
#[test]
fn a_rulebook_without_the_overview_fields_is_unchanged() {
    let v = guard_verdict(Some(LIST_RULEBOOK), &prose_of(1100), "Kan je eens samenvatten wat de nieuwe gebruiker te zien krijgt?", false, None);
    assert!(v.block_reason.is_some());
}

/// Fail-open direction: an empty last prompt (transcript unreadable) is
/// treated exactly like "did not ask for a list", never as a match -
/// same behaviour this rule had before the field existed.
#[test]
fn an_empty_last_prompt_never_grants_the_list_exemption() {
    let v = guard_verdict(Some(LIST_RULEBOOK), &long_list_reply(), "", false, None);
    assert!(v.block_reason.is_some());
}

#[test]
fn is_mostly_list_lines_requires_a_genuine_majority_not_mere_presence() {
    assert!(is_mostly_list_lines(&long_list_reply().to_lowercase()));
    assert!(!is_mostly_list_lines(&long_prose_reply().to_lowercase()));
    // One bullet buried in otherwise-prose lines: presence, not shape.
    let mixed = format!("- one lonely bullet\n{}", "just an ordinary prose line here.\n".repeat(10));
    assert!(!is_mostly_list_lines(&mixed));
}
