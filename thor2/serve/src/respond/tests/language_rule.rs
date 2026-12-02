//! Tests of the reply language rules.

use super::*;

const LANGUAGE_RULEBOOK: &str = r#"[
      {"id":"reply-language","tier":"warn","owner_reading_only":true,"expected_language":"nl",
       "reminder":"Answer in Dutch."}
    ]"#;

const DUTCH_PROMPT: &str = "Kan je dit even voor mij afronden en de resultaten laten zien?";

const ENGLISH_REPLY: &str = "I finished the review and found that the tests were passing for all of the changes in this branch. \
        There are two things that you should know about: the build is slower than it was, and the cache will not be used when \
        the files are not in the same folder. If you want, I can look into them next, because they would be easy to fix.";

const DUTCH_REPLY: &str = "Ik ben klaar met de review en heb gezien dat alle tests van de wijzigingen in deze branch slagen. \
        Er zijn twee dingen die je moet weten: de build is trager dan hij was, en de cache wordt niet gebruikt als de bestanden \
        niet in dezelfde map staan. Als je wilt, kijk ik daar daarna naar, want het is een kleine aanpassing en dan is het klaar.";

fn language_fires(reply: &str, prompt: &str) -> bool {
    guard_verdict_in_turn(Some(LANGUAGE_RULEBOOK), reply, prompt, false, None, &[]).warn_reason.is_some()
}

#[test]
fn an_english_reply_to_a_dutch_prompt_fires_the_language_rule_and_a_dutch_one_does_not() {
    assert!(language_fires(ENGLISH_REPLY, DUTCH_PROMPT));
    assert!(!language_fires(DUTCH_REPLY, DUTCH_PROMPT));
}

#[test]
fn the_language_rule_is_silent_without_proof_that_the_owner_wrote_dutch() {
    assert!(!language_fires(ENGLISH_REPLY, ""), "no prompt could be read");
    assert!(!language_fires(ENGLISH_REPLY, "ok"), "a prompt too short to tell");
    assert!(!language_fires(ENGLISH_REPLY, "yes, please do that and show me the results"), "an English prompt");
    assert!(
        !language_fires(ENGLISH_REPLY, "Kan je dit fixen? The log says: the build has failed because the cache is not there and it will not be used"),
        "a mixed prompt with more English than Dutch"
    );
    assert!(language_fires(ENGLISH_REPLY, "ja doe maar"), "two Dutch words and no English one");
}

#[test]
fn the_language_rule_reads_only_plain_prose_of_enough_length() {
    let short = "I finished the review and the tests are passing for all of the changes.";
    assert!(!language_fires(short, DUTCH_PROMPT), "under 200 characters of prose");
    let dutch_with_code = format!(
        "{DUTCH_REPLY}\n```\nthe build is slower than it was and the cache will not be used when all of the files are there\n```\n\
             > the log says that you should not be using the cache because it would not be there for all of them\n\
             Het commando was `if the file is not there then do the thing that you have been asked`."
    );
    assert!(!language_fires(&dutch_with_code, DUTCH_PROMPT), "code, a blockquote and inline code are not prose");
    let dutch_with_quote = format!(
        "{DUTCH_REPLY} De fout was \"the build has failed because the cache could not be used for all of the files that were there\"."
    );
    assert!(!language_fires(&dutch_with_quote, DUTCH_PROMPT), "quoted text is not prose");
    let english_around_code = format!("{ENGLISH_REPLY}\n```\nde build is trager dan hij was\n```\n");
    assert!(language_fires(&english_around_code, DUTCH_PROMPT), "a fence does not hide English prose around it");
}

#[test]
fn a_dutch_reply_full_of_english_terms_is_not_english() {
    let reply = "De commit staat op de branch en de pull request is open. De CI draait de unit tests, de linter en de build, \
            en de release notes zijn gemaakt. Het cache-probleem is opgelost: de runner pakt nu de lockfile mee, en de deploy \
            naar staging gaat daarna automatisch. Jij hoeft niets te doen, ik meld het als de merge klaar is en de tag staat.";
    assert!(!language_fires(reply, DUTCH_PROMPT));
}

#[test]
fn the_language_rule_needs_the_field_a_known_language_and_a_main_session() {
    let without = LANGUAGE_RULEBOOK.replace("\"expected_language\":\"nl\",", "");
    assert!(
        guard_verdict_in_turn(Some(&without), ENGLISH_REPLY, DUTCH_PROMPT, false, None, &[]).warn_reason.is_some(),
        "a rule without the field is an ordinary rule with no trigger and keeps firing"
    );
    let unknown = LANGUAGE_RULEBOOK.replace("\"nl\"", "\"xx\"");
    assert!(guard_verdict_in_turn(Some(&unknown), ENGLISH_REPLY, DUTCH_PROMPT, false, None, &[]).warn_reason.is_none());
    let english = LANGUAGE_RULEBOOK.replace("\"nl\"", "\"en\"");
    assert!(guard_verdict_in_turn(Some(&english), ENGLISH_REPLY, DUTCH_PROMPT, false, None, &[]).warn_reason.is_none());
    let not_a_string = LANGUAGE_RULEBOOK.replace("\"nl\"", "7");
    assert!(
        guard_verdict_in_turn(Some(&not_a_string), ENGLISH_REPLY, DUTCH_PROMPT, false, None, &[]).warn_reason.is_none(),
        "a malformed value never fires: the rule has no other trigger"
    );
    assert!(guard_verdict_in_turn(Some(&not_a_string), DUTCH_REPLY, DUTCH_PROMPT, false, None, &[]).warn_reason.is_none());
    assert!(
        guard_verdict_in_turn(Some(LANGUAGE_RULEBOOK), ENGLISH_REPLY, DUTCH_PROMPT, true, None, &[]).warn_reason.is_none(),
        "a helper agent's report is not the owner's reading"
    );
}

#[test]
fn the_language_rule_reads_the_other_listed_languages_too() {
    let rule = |code: &str| LANGUAGE_RULEBOOK.replace("\"nl\"", &format!("\"{code}\""));
    let fires = |code: &str, prompt: &str| {
        guard_verdict_in_turn(Some(&rule(code)), ENGLISH_REPLY, prompt, false, None, &[]).warn_reason.is_some()
    };
    assert!(fires("de", "Kannst du bitte noch die Ergebnisse zeigen und das nicht vergessen?"));
    assert!(fires("fr", "Peux-tu me montrer les r\u{e9}sultats, et ne pas oublier le test avec une explication ?"));
    assert!(fires("es", "Puedes mostrarme los resultados y no olvidar la prueba con una explicaci\u{f3}n?"));
    assert!(!fires("de", DUTCH_PROMPT), "a Dutch prompt is no German one");
}

#[test]
fn the_language_rule_combines_with_the_ordinary_triggers() {
    let rulebook = r#"[{"id":"nl-and-long","tier":"warn","expected_language":"nl","min_chars":900,"reminder":"x"}]"#;
    let verdict = |reply: &str| guard_verdict_in_turn(Some(rulebook), reply, DUTCH_PROMPT, false, None, &[]).warn_reason.is_some();
    assert!(!verdict(ENGLISH_REPLY), "min_chars still applies");
    assert!(verdict(&format!("{ENGLISH_REPLY} {ENGLISH_REPLY} {ENGLISH_REPLY}")));
}

// ------------------------------------------------ the language the owner chose

const MACHINE_PROMPT: &str = "<task-notification> The helper finished the task and the tests are passing for all of the changes.";

/// Whether a reply is sent back with the owner's chosen language set to `code`.
fn chosen_fires(code: Option<&str>, reply: &str, prompt: &str, is_subagent: bool) -> bool {
    let rulebook = rulebook_with_language(None, code);
    guard_verdict_in_turn(rulebook.as_deref(), reply, prompt, is_subagent, None, &[]).block_reason.is_some()
}

#[test]
fn a_clearly_english_reply_is_sent_back_when_dutch_is_chosen_whatever_the_last_prompt_was() {
    assert!(chosen_fires(Some("nl"), ENGLISH_REPLY, DUTCH_PROMPT, false));
    assert!(chosen_fires(Some("nl"), ENGLISH_REPLY, "", false), "no prompt at all");
    assert!(chosen_fires(Some("nl"), ENGLISH_REPLY, MACHINE_PROMPT, false), "right after an English machine message");
    let reason = guard_verdict_in_turn(rulebook_with_language(None, Some("nl")).as_deref(), ENGLISH_REPLY, "", false, None, &[])
        .block_reason
        .unwrap();
    assert!(reason.contains("Rewrite it in Dutch") && reason.contains("machine message"), "{reason}");
}

#[test]
fn a_dutch_reply_passes_when_dutch_is_chosen() {
    assert!(!chosen_fires(Some("nl"), DUTCH_REPLY, MACHINE_PROMPT, false));
    let mixed = "De commit staat op de branch en de pull request is open. De CI draait de unit tests, de linter en de build, \
            en de release notes zijn gemaakt. Het cache-probleem is opgelost: de runner pakt nu de lockfile mee, en de deploy \
            naar staging gaat daarna automatisch. Jij hoeft niets te doen, ik meld het als de merge klaar is en de tag staat.";
    assert!(!chosen_fires(Some("nl"), mixed, MACHINE_PROMPT, false), "Dutch full of English terms is Dutch");
}

#[test]
fn with_no_language_chosen_nothing_is_checked_and_the_rulebook_is_untouched() {
    assert!(!chosen_fires(None, ENGLISH_REPLY, DUTCH_PROMPT, false));
    let book = Some(RULEBOOK.to_string());
    assert_eq!(rulebook_with_language(book.clone(), None), book);
    assert_eq!(rulebook_with_language(book.clone(), Some("xx")), book, "an unknown code adds nothing");
    assert_eq!(rulebook_with_language(None, None), None);
}

#[test]
fn the_chosen_language_rule_joins_an_existing_rulebook_and_survives_a_broken_one() {
    let joined = rulebook_with_language(Some(RULEBOOK.to_string()), Some("nl")).unwrap();
    assert_eq!(parse_opt_in_rules(&joined).len(), parse_opt_in_rules(RULEBOOK).len() + 1);
    let alone = rulebook_with_language(Some("{ not json".to_string()), Some("nl")).unwrap();
    assert_eq!(parse_opt_in_rules(&alone).len(), 1);
    assert!(guard_verdict_in_turn(Some(&alone), ENGLISH_REPLY, "", false, None, &[]).block_reason.is_some());
}

#[test]
fn a_reply_for_an_agent_or_too_short_or_only_code_or_quoted_is_left_alone() {
    assert!(!chosen_fires(Some("nl"), ENGLISH_REPLY, "", true), "a helper's report is not the owner's reading");
    let short = "I finished the review and the tests are passing for all of the changes.";
    assert!(!chosen_fires(Some("nl"), short, "", false), "too short to judge");
    let code_heavy = format!(
        "{DUTCH_REPLY}\n```\nthe build is slower than it was and the cache will not be used when all of the files are there\n\
             and this is what you should see if it would be working for all of them\n```\n\
             > the log says that you should not be using the cache because it would not be there for all of them\n\
             Het commando was `if the file is not there then do the thing that you have been asked`."
    );
    assert!(!chosen_fires(Some("nl"), &code_heavy, "", false), "code, a blockquote and inline code are not prose");
    let quoted = format!(
        "{DUTCH_REPLY} De fout was \"the build has failed because the cache could not be used for all of the files that were there\"."
    );
    assert!(!chosen_fires(Some("nl"), &quoted, "", false), "quoted foreign text is not the language of the reply");
    let paths = format!("{DUTCH_REPLY} C:/work/the/build/and/cache/that/will/not/be/used/for/all/of/them.txt https://example.com/the/and/for");
    assert!(!chosen_fires(Some("nl"), &paths, "", false), "paths and addresses are not prose");
    let english_around_code = format!("{ENGLISH_REPLY}\n```\nde build is trager dan hij was\n```\n");
    assert!(chosen_fires(Some("nl"), &english_around_code, "", false), "a fence does not hide English prose around it");
}

#[test]
fn a_half_and_half_reply_is_not_clearly_another_language() {
    let mixed = format!("{DUTCH_REPLY} {}", &ENGLISH_REPLY[..ENGLISH_REPLY.len() / 2]);
    assert!(!chosen_fires(Some("nl"), &mixed, "", false));
}

#[test]
fn the_other_choosable_languages_work_both_ways() {
    let german = "Ich habe die \u{dc}berpr\u{fc}fung beendet und gesehen, dass alle Tests f\u{fc}r die \u{c4}nderungen in diesem Zweig bestanden sind. \
            Es gibt zwei Dinge, die Sie wissen sollten: der Build ist langsamer als er war, und der Cache wird nicht benutzt, wenn die Dateien \
            nicht im gleichen Ordner sind. Wenn Sie wollen, kann ich das danach pr\u{fc}fen, denn es ist nur eine kleine Anpassung und dann ist es fertig.";
    assert!(chosen_fires(Some("de"), ENGLISH_REPLY, "", false));
    assert!(!chosen_fires(Some("de"), german, "", false));
    assert!(chosen_fires(Some("nl"), german, "", false), "German is another language than Dutch");
    assert!(chosen_fires(Some("en"), DUTCH_REPLY, "", false));
    assert!(!chosen_fires(Some("en"), ENGLISH_REPLY, "", false));
}
