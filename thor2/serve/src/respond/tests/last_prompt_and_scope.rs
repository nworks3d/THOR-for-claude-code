//! Tests of the last user prompt, the reader scope and negated claims.

use super::*;

// --------------------------------------------------- last_user_prompt

#[test]
fn last_user_prompt_reads_a_plain_string_content_turn() {
    let jsonl = r#"{"type":"user","message":{"role":"user","content":"eerste vraag"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"antwoord"}]}}
{"type":"user","message":{"role":"user","content":"tweede vraag, de echte"}}"#;
    assert_eq!(last_user_prompt(jsonl).as_deref(), Some("tweede vraag, de echte"));
}

/// A tool result is ALSO written as a `"type":"user"` turn by Claude
/// Code (the Anthropic Messages API shape: a tool result is a "user"
/// message). That is not the owner speaking, so it must be skipped in
/// favour of the real prompt further back.
#[test]
fn last_user_prompt_skips_a_pure_tool_result_turn() {
    let jsonl = r#"{"type":"user","message":{"role":"user","content":"echte vraag van de eigenaar"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash"}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":[{"type":"text","text":"stdout hier"}]}]}}"#;
    assert_eq!(last_user_prompt(jsonl).as_deref(), Some("echte vraag van de eigenaar"));
}

/// An array-shaped `content` that DOES carry a plain text block (a prompt that
/// also attached an image, say) is read that far.
#[test]
fn last_user_prompt_reads_the_text_block_of_an_array_shaped_turn() {
    let jsonl = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"wat staat er op deze foto?"},{"type":"image","source":{}}]}}"#;
    assert_eq!(last_user_prompt(jsonl).as_deref(), Some("wat staat er op deze foto?"));
}

/// A background task's notification is written as a user-role entry after the
/// owner's real prompt, and it is never quoted as "his words". A harness wrapper
/// is skipped, as a whole entry and as one block beside a block he typed.
#[test]
fn last_user_prompt_skips_a_task_notification_and_a_system_reminder_entry() {
    let jsonl = r#"{"type":"user","message":{"role":"user","content":"controleer de build en zeg wat er stuk is"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"ik start een taak"}]}}
{"type":"user","message":{"role":"user","content":"<task-notification><task-id>t1</task-id><summary>Build finished</summary></task-notification>"}}
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>fixture reminder</system-reminder>"}]}}"#;
    assert_eq!(last_user_prompt(jsonl).as_deref(), Some("controleer de build en zeg wat er stuk is"));

    let mixed = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>fixture</system-reminder>"},{"type":"text","text":"en nu de tweede vraag"}]}}"#;
    assert_eq!(last_user_prompt(mixed).as_deref(), Some("en nu de tweede vraag"));

    // Only a wrapper in the whole transcript: no owner prompt at all.
    let only = r#"{"type":"user","message":{"role":"user","content":"<task-notification>x</task-notification>"}}"#;
    assert_eq!(last_user_prompt(only), None);
}

/// The summary a compaction leaves is a user-role entry, and it is not the owner typing: its
/// words ("summarized", "list", "report") opened the length rule's overview and list
/// exemptions for a 1237-character reply that was then never recorded as a breach.
#[test]
fn last_user_prompt_skips_the_summary_a_compaction_leaves() {
    let flagged = r#"{"type":"user","message":{"role":"user","content":"ga door alle mails"}}
{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"The summarized conversation holds a list and a report."}}"#;
    assert_eq!(last_user_prompt(flagged).as_deref(), Some("ga door alle mails"));
    // The same text without the flag is still recognised by how it opens.
    for opening in [
        "<artifact-content-authored-by-others/>\nThe summarized conversation included a list",
        "This session is being continued from a previous conversation that ran out of context.",
    ] {
        let bare = format!(
            "{}\n{}",
            r#"{"type":"user","message":{"role":"user","content":"ga door alle mails"}}"#,
            serde_json::json!({"type": "user", "message": {"role": "user", "content": opening}})
        );
        assert_eq!(last_user_prompt(&bare).as_deref(), Some("ga door alle mails"), "{opening}");
    }
    // A line written for another origin than a human is not typing either.
    let other = r#"{"type":"user","message":{"role":"user","content":"echte vraag"}}
{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"klaar met de taak"}}"#;
    assert_eq!(last_user_prompt(other).as_deref(), Some("echte vraag"));
}

/// With a summary taken as his prompt the long reply escaped; read from his own prompt it is a breach.
#[test]
fn a_long_reply_after_a_compaction_is_still_a_breach_of_the_length_rule() {
    let rulebook = r#"[{"id":"answer-is-too-long","tier":"block","on_break":"next_prompt","owner_reading_only":true,
      "any_of":[],"none_of":["```"],"min_chars":1000,
      "list_request_any_of":["list","report"],"overview_request_any_of":["summar","list"],"overview_max_chars":2500,
      "reminder":"Over 1000 characters."}]"#;
    let reply = format!("{}\n- a\n- b\n- c", "x".repeat(1100));
    let transcript = r#"{"type":"user","message":{"role":"user","content":"ga door alle mails"}}
{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"The summarized conversation holds a list and a report."}}"#;
    let prompt = last_user_prompt(transcript).unwrap_or_default();
    let verdict = guard_verdict_in_turn(Some(rulebook), &reply, &prompt, false, None, &[]);
    assert!(verdict.next_prompt_reason.is_some(), "recorded as a breach: {verdict:?}");
}

#[test]
fn last_user_prompt_skips_malformed_lines_rather_than_giving_up() {
    let jsonl = "{ not json at all\n{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"nog steeds leesbaar\"}}";
    assert_eq!(last_user_prompt(jsonl).as_deref(), Some("nog steeds leesbaar"));
}

#[test]
fn last_user_prompt_is_none_for_an_empty_or_userless_transcript() {
    assert_eq!(last_user_prompt(""), None);
    assert_eq!(
        last_user_prompt(r#"{"type":"assistant","message":{"role":"assistant","content":"hoi"}}"#),
        None
    );
}

// ------------------------------------------------------- reader scope
//
// `owner_reading_only`: proves the matcher-level contract
// `respond/verdict.rs`'s own "reader scope" doc comment (above `evaluate_opt_in`)
// states, independent of the hook wiring - `serve/tests/
// response_guard_subagent_gate.rs` and `serve/tests/
// response_guard_warn_stop_hook.rs` prove the same contract end to end
// through the compiled binary.

const READER_SCOPE_RULEBOOK: &str = r#"[
      {"id":"owner-reading-rule","owner_reading_only":true,
       "any_of":["te formeel geschreven"],"none_of":["any_of"],
       "reminder":"this rule is about the owner's own reading"},
      {"id":"unmarked-rule",
       "any_of":["ik kon dit niet bereiken"],"none_of":["any_of"],
       "reminder":"this rule carries no owner_reading_only key at all"}
    ]"#;

/// A rule the owner has explicitly marked as being about his own reading of a reply
/// does not catch a subagent: the field does what it says, not merely exists.
#[test]
fn a_rule_marked_owner_reading_only_is_skipped_for_a_subagent() {
    let v = guard_verdict(Some(READER_SCOPE_RULEBOOK), "dit was te formeel geschreven voor mijn smaak", "", true, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// Scoped, not a kill switch: the SAME rule and the SAME message still
/// fire for the owner's own main session (`is_subagent: false`).
#[test]
fn the_same_owner_reading_only_rule_still_fires_for_the_main_session() {
    let v = guard_verdict(Some(READER_SCOPE_RULEBOOK), "dit was te formeel geschreven voor mijn smaak", "", false, None);
    let reason = v.block_reason.expect("must still fire for the owner's own reading");
    assert!(reason.contains("own reading"), "{reason}");
}

/// THE DEFAULT MATTERS: a rule that declares no `owner_reading_only` key
/// at all is NOT exempt for a subagent - it keeps applying to everyone,
/// the fail-safe direction `respond/verdict.rs`'s own "reader scope" doc comment
/// argues for (a gate going quiet is the worst failure class here).
#[test]
fn an_unmarked_rule_still_fires_for_a_subagent() {
    let v = guard_verdict(Some(READER_SCOPE_RULEBOOK), "ik kon dit niet bereiken vanaf hier", "", true, None);
    let reason = v.block_reason.expect("an unmarked rule must still catch a subagent");
    assert!(reason.contains("no owner_reading_only key"), "{reason}");
}

/// A malformed `owner_reading_only` (a JSON string, not a bool) must
/// neither crash `parse_opt_in_rules` nor drop the rule - it must be
/// read as `false`, the SAME value the field's total absence already
/// produces (`respond/verdict.rs`'s own "reader scope" doc comment). Checked at TWO
/// levels: the parsed struct field directly, and the end-to-end matcher
/// still catching a subagent on it.
#[test]
fn a_malformed_owner_reading_only_value_is_read_as_not_marked() {
    const MALFORMED_RULEBOOK: &str = r#"[
          {"id":"malformed-owner-reading","owner_reading_only":"yes please",
           "any_of":["deze regel heeft een kapotte waarde"],"none_of":["any_of"],
           "reminder":"owner_reading_only is a string here, not a bool"}
        ]"#;

    let parsed = parse_opt_in_rules(MALFORMED_RULEBOOK);
    assert_eq!(parsed.len(), 1, "a malformed owner_reading_only must not drop the whole rule");
    assert!(!parsed[0].owner_reading_only, "a non-bool value must read as false, not panic or default true");

    let v = guard_verdict(Some(MALFORMED_RULEBOOK), "deze regel heeft een kapotte waarde erin", "", true, None);
    assert!(v.block_reason.is_some(), "a malformed value must be treated as not-marked, so it still catches a subagent");
}

// ------------------------------------------------- negated claims

const VERSION_RULE: &str = r#"[{"id":"no-version-number-on-ship","tier":"block","affirmative_only":true,
        "any_of":["gepusht","gedeployed","pushed","deployed"],"none_of":["versie","version"],
        "reminder":"name the version"}]"#;

const VERSION_RULE_OLD: &str = r#"[{"id":"no-version-number-on-ship","tier":"block",
        "any_of":["gepusht","gedeployed","pushed","deployed"],"none_of":["versie","version"],
        "reminder":"name the version"}]"#;

const WORD_START_RULE: &str = r#"[{"id":"no-tldr","tier":"block","word_start":true,"affirmative_only":true,
        "any_of":["commit ","gepusht"],"none_of":["tldr"],"reminder":"open with a summary"}]"#;

/// The summary rule must not fire on "commit " inside "gecommit" and "ongecommit".
/// With `word_start` a term counts only where a word begins; the real marker still
/// fires, and without the field a term matches anywhere.
#[test]
fn a_trigger_inside_a_longer_word_does_not_count_with_word_start() {
    for msg in ["Alles is gecommit en staat klaar.", "Er staat nog ongecommit werk in de map.", "Er is niets gecommit of uitgerold."] {
        assert!(!blocks(WORD_START_RULE, msg), "{msg}");
    }
    for msg in ["De fix staat in commit 3ab9c1.", "Zie commit 77 voor de wijziging.", "Het is gepusht naar dev."] {
        assert!(blocks(WORD_START_RULE, msg), "{msg}");
    }
    let anywhere = WORD_START_RULE.replace("\"word_start\":true,\"affirmative_only\":true,", "");
    assert!(blocks(&anywhere, "Alles is gecommit en staat klaar."), "without the field a term matches anywhere");
}

/// "niets gecommit, gepusht of gedeployd" is the opposite of
/// a claim that something was pushed.
#[test]
fn a_negated_ship_claim_does_not_trip_the_version_rule() {
    for msg in [
        "Klaar. Niets gecommit, gepusht of gedeployd.",
        "Nothing was pushed or deployed.",
        "Het is niet gepusht naar dev.",
        "Zonder iets te deployed te hebben.",
    ] {
        assert!(!blocks(VERSION_RULE, msg), "{msg}");
    }
}

#[test]
fn an_affirmative_ship_claim_still_trips_it() {
    for msg in [
        "Alles is gepusht naar dev.",
        "Het is gepusht, niet gedeployed.",
        "No problem, pushed to dev.",
        "We hebben niet gewacht. Alles is gedeployed.",
    ] {
        assert!(blocks(VERSION_RULE, msg), "{msg}");
    }
}

#[test]
fn a_rule_without_the_field_reads_every_occurrence_as_before() {
    assert!(blocks(VERSION_RULE_OLD, "Klaar. Niets gecommit, gepusht of gedeployd."));
}

#[test]
fn a_negation_further_back_than_its_reach_leaves_the_claim_a_claim() {
    let msg = "Niet alles ging goed, maar daarna is het uiteindelijk toch allemaal netjes gepusht.";
    assert!(blocks(VERSION_RULE, msg), "{msg}");
}
