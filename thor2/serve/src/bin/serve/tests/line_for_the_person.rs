use super::*;

fn block(reason: &str) -> Option<HookOutput> {
    Some(HookOutput::block(reason))
}

fn line_of(out: Option<HookOutput>) -> String {
    match out {
        Some(HookOutput::Decision(v)) => v["systemMessage"].as_str().unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

#[test]
fn every_kind_of_block_gets_one_plain_line_and_keeps_its_reason() {
    let cases = [
        ("Stop", "[THOR] The evaluation of 'x' is still open"),
        ("Stop", "[THOR] The owner may have just stated a NEW durable decision"),
        ("Stop", "[THOR] a reply rule fired"),
        ("Stop", "[THOR] Script file(s) were written outside any git repository during this session\n\nThe evaluation of 'x' is still open"),
    ];
    for (event, reason) in cases {
        let out = with_line_for_the_person(event, block(reason), None);
        let Some(HookOutput::Decision(v)) = &out else { panic!("{event}: lost the block") };
        assert_eq!(v["reason"], reason, "the assistant's own text is untouched");
        assert_eq!(v["decision"], "block");
        let line = line_of(out);
        assert!(line.contains("You do not need to do anything") || line.contains("is needed from you"), "{event}: {line}");
        for jargon in ["falsifier", "scope", "hook", "retract", "teeth", "evaluation", "A4"] {
            assert!(!line.contains(jargon), "{event}: the plain line must not use {jargon:?}: {line}");
        }
    }
}

#[test]
fn the_leftover_script_hold_is_described_as_itself_even_with_an_evaluation_ask_beside_it() {
    let out = with_line_for_the_person(
        "Stop",
        block("[THOR] Script file(s) were written outside any git repository during this session\n\nThe evaluation of 'x' is still open"),
        None,
    );
    let line = line_of(out);
    assert!(line.contains("small helper files"), "{line}");
    assert!(!line.contains("memory"), "it is not the evaluation sentence: {line}");
}

#[test]
fn a_tool_call_refusal_gets_a_plain_line_and_keeps_its_reason() {
    let reason = "[THOR] rule r1 forbids this text";
    let out = with_line_for_the_person("PreToolUse", block(reason), None);
    let Some(HookOutput::Decision(v)) = &out else { panic!("lost the block") };
    assert_eq!(v["reason"], reason, "the assistant's own text is untouched");
    let line = line_of(out);
    assert!(line.contains("stopped one step") && line.contains("You do not need to do anything"), "{line}");
    let approval = line_of(with_line_for_the_person("PreToolUse", block("[THOR] rule r2 applies here: this call needs the owner's explicit go"), None));
    assert!(approval.contains("needs your OK first"), "{approval}");
}

#[test]
fn the_setup_and_notes_out_of_date_holds_get_their_own_sentence() {
    let setup = line_of(with_line_for_the_person("Stop", block("[THOR] ... has not been walked through setup yet"), None));
    assert_eq!(setup, serve::person_line::line(serve::person_line::Hold::Setup, None));
    assert!(line_of(with_line_for_the_person("Stop", block("[THOR] These rules could not prove themselves while work was going on"), None)).contains("out of date"));
}

/// The line follows the language recorded with `install --set-language`, and
/// a hold that matches no kind gets a sentence that is true for any hold,
/// never the old "rewrite an answer that is too long".
#[test]
fn the_line_follows_the_chosen_language_and_the_fall_through_is_neutral() {
    let order = "[THOR] order-earlier-work: one last setup step is still owed";
    let nl = line_of(with_line_for_the_person("Stop", block(order), Some("nl")));
    assert!(nl.contains("laatste stap"), "{nl}");
    let en = line_of(with_line_for_the_person("Stop", block(order), None));
    assert!(en.contains("last setup step"), "{en}");
    let unknown = line_of(with_line_for_the_person("Stop", block("[THOR] something new"), Some("de")));
    assert!(unknown.contains("Kleinigkeit") && !unknown.contains("too long"), "{unknown}");
    let neutral = line_of(with_line_for_the_person("Stop", block("[THOR] something new"), None));
    assert_eq!(neutral, "THOR asks your assistant to finish one small thing first. Nothing is needed from you.");
}

/// The hold for a note on a full place: short, three steps with their exact
/// calls, the names of the notes on the place, and no leftover jargon.
#[test]
fn the_crowded_place_hold_is_short_and_names_the_calls() {
    let names: Vec<String> = ["run-tests-before-commit", "commit-hygiene", "never-commit-a-secret"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let text = crowded_hold_text("my-first-rule", "the moment 'commit'", &names);
    // The hold is meant to fit a short screen: 700 characters is the budget this test pins.
    assert!(text.chars().count() <= 700, "{} chars: {text}", text.chars().count());
    for call in ["revise(id: 'my-first-rule', targets:", "retract(id: 'my-first-rule'", "crowded-on-purpose"] {
        assert!(text.contains(call), "{call}: {text}");
    }
    assert!(text.contains("commit-hygiene") && text.contains("(1)") && text.contains("(2)") && text.contains("(3)"), "{text}");
    for old in ["FOLD", "RE-ANCHOR", "LEAVE IT", "DESCRIPTIONS"] {
        assert!(!text.contains(old), "{old}");
    }
    assert_eq!(serve::person_line::classify("Stop", &text), serve::person_line::Hold::Crowded);
}

#[test]
fn a_clause_that_starts_a_sentence_gets_a_capital() {
    assert_eq!(capitalised("the person answered: if they accepted"), "The person answered: if they accepted");
    assert_eq!(capitalised(""), "");
}

#[test]
fn only_a_block_gets_a_line() {
    let warn = with_line_for_the_person("Stop", Some(HookOutput::Warn { text: "x".to_string() }), None);
    assert!(matches!(warn, Some(HookOutput::Warn { .. })));
    assert!(with_line_for_the_person("Stop", None, None).is_none());
    let already = Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": "r", "systemMessage": "mine" })));
    assert_eq!(line_of(with_line_for_the_person("Stop", already, None)), "mine");
}
