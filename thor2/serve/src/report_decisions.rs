//! OWNER AGREEMENTS INSIDE A REPORT.
//!
//! A Report never fires, so an agreement the owner made that is written inside one never comes
//! back where it matters. After a Report is written, this module reads its sentences and, for
//! the ones that look like a lasting decision, appends one line to the reply of the write that
//! tells the assistant how to store each as a note bound to what it is about. It informs only:
//! nothing is refused and no turn is held.
//!
//! Two routes find a sentence. The capture rulebook (`capture::decide_capture`, the one that
//! reads a standing phrase) is run on each sentence; the rulebook beside the store wins over the
//! compiled default. The second route needs no word list: a sentence of at least `ECHO_MIN_WORDS`
//! words whose words mostly occur in one of the owner's recent messages of this session is the
//! owner's own agreement written down again.

use std::path::Path;

use crate::{capture, prompt_record};

/// The most sentences one reply proposes.
const MAX_PROPOSALS: usize = 3;
/// A sentence needs this many words to count as an echo of the owner's message.
const ECHO_MIN_WORDS: usize = 5;
/// The share of a sentence's distinct words that must occur in one owner message.
const ECHO_SHARE: f64 = 0.6;
/// A proposed sentence is shown cut to this many characters.
const SHOWN_CHARS: usize = 220;

/// Does the sentence ask something? A question is no agreement.
fn is_question(sentence: &str) -> bool {
    sentence.trim_end().ends_with('?')
}

/// Is `sentence` mostly made of words one of `messages` holds?
fn echoes_an_owner_message(sentence: &str, messages: &[String]) -> bool {
    let normalized = model::store::normalize_for_comparison(sentence);
    let words = model::store::word_set(&normalized);
    if words.len() < ECHO_MIN_WORDS {
        return false;
    }
    messages.iter().any(|message| {
        let message = model::store::normalize_for_comparison(message);
        let message_words = model::store::word_set(&message);
        words.intersection(&message_words).count() as f64 >= ECHO_SHARE * words.len() as f64
    })
}

/// The sentences of `new_text` that may be an owner agreement: the rulebook's hits first, the
/// owner-echo hits after, at most `MAX_PROPOSALS`. With `old_text` (a revise), only sentences
/// the old text did not already hold are read.
pub fn candidates(db: &Path, session: Option<&str>, new_text: &str, old_text: Option<&str>) -> Vec<String> {
    let rulebook = capture::resolve_rulebook_text(std::fs::read_to_string(capture::default_rulebook_path(db)).ok());
    let seen: std::collections::HashSet<String> = old_text
        .map(|old| capture::sentences(old).iter().map(|s| model::store::normalize_for_comparison(s)).collect())
        .unwrap_or_default();
    let mut fresh: Vec<String> = Vec::new();
    for sentence in capture::sentences(new_text) {
        let key = model::store::normalize_for_comparison(&sentence);
        if is_question(&sentence) || key.is_empty() || seen.contains(&key) || fresh.contains(&sentence) {
            continue;
        }
        fresh.push(sentence);
    }
    let (mut found, rest): (Vec<String>, Vec<String>) =
        fresh.into_iter().partition(|s| capture::decide_capture(Some(&rulebook), s).is_some());
    let messages = session.map(|s| prompt_record::recent_for_session(db, s)).unwrap_or_default();
    found.extend(rest.into_iter().filter(|s| echoes_an_owner_message(s, &messages)));
    found.truncate(MAX_PROPOSALS);
    found
}

fn shown(sentence: &str) -> String {
    let cut: String = sentence.chars().take(SHOWN_CHARS).collect();
    match cut.chars().count() < sentence.chars().count() {
        true => format!("{cut}..."),
        false => cut,
    }
}

/// The line appended to the reply of a write of `written` (`before` is the item a revise
/// changed), or `None` when it is no plain Report (an evaluation report is THOR's own filing) or
/// no sentence of it may be an owner agreement.
pub fn proposal_line(db: &Path, session: Option<&str>, written: &model::item::Item, before: Option<&model::item::Item>) -> Option<String> {
    if written.kind != model::item::Kind::Report || model::gate::is_evaluation_report(written) {
        return None;
    }
    let project = written.project.as_deref();
    let found = candidates(db, session, &written.text, before.map(|b| b.text.as_str()));
    if found.is_empty() {
        return None;
    }
    let sentences: Vec<String> = found.iter().enumerate().map(|(i, s)| format!("{}) \"{}\"", i + 1, shown(s))).collect();
    Some(format!(
        "[THOR] This Report holds {} sentence(s) that may be an owner agreement; a Report never fires, so it will not come back where it matters. \
         For each one that is a lasting decision, lookup first, then: remember(id:\"<slug>\", kind:\"rule\"|\"orientation\", project:\"{}\", \
         text:\"<the sentence, self-contained>\", targets:[<FILL: the host, file, command or tool it is about>], \
         falsifier:\"<what the owner would say to undo it>\"). Done when each is stored or you judge it no decision. Sentences: {}",
        found.len(),
        project.unwrap_or("<this project>"),
        sentences.join(" ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_in(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join("thor.db")
    }

    fn owner_typed(db: &Path, session: &str, text: &str) {
        prompt_record::record(db, session, text, 1_000);
    }

    #[test]
    fn a_standing_phrase_sentence_is_proposed() {
        let dir = tempfile::tempdir().unwrap();
        let found = candidates(&store_in(&dir), None, "We looked at plans. From now on invoices go out on Friday.", None);
        assert_eq!(found, vec!["From now on invoices go out on Friday.".to_string()]);
    }

    #[test]
    fn a_question_is_not() {
        let dir = tempfile::tempdir().unwrap();
        assert!(candidates(&store_in(&dir), None, "From now on should invoices go out on Friday?", None).is_empty());
    }

    #[test]
    fn a_sentence_the_owner_typed_is_proposed_without_a_trigger_word() {
        let dir = tempfile::tempdir().unwrap();
        let db = store_in(&dir);
        owner_typed(&db, "s1", "Linking to the bank is not needed for the Mobile Vikings page.");
        let text = "Mobile Vikings sends one invoice a month. Linking to the bank is not needed here. The plan costs a fixed amount.";
        let found = candidates(&db, Some("s1"), text, None);
        assert_eq!(found, vec!["Linking to the bank is not needed here.".to_string()]);
        assert!(candidates(&db, Some("other"), text, None).is_empty());
    }

    #[test]
    fn revise_proposes_only_new_sentences() {
        let dir = tempfile::tempdir().unwrap();
        let old = "From now on invoices go out on Friday.";
        let new = "From now on invoices go out on Friday. Never again send a reminder before the due date.";
        let found = candidates(&store_in(&dir), None, new, Some(old));
        assert_eq!(found, vec!["Never again send a reminder before the due date.".to_string()]);
    }

    #[test]
    fn no_rulebook_file_falls_back_to_the_compiled_default() {
        let dir = tempfile::tempdir().unwrap();
        let db = store_in(&dir);
        assert!(!capture::default_rulebook_path(&db).exists());
        assert_eq!(candidates(&db, None, "Voortaan gaat de factuur op vrijdag uit.", None).len(), 1);
        std::fs::write(capture::default_rulebook_path(&db), "[]").unwrap();
        assert!(candidates(&db, None, "Voortaan gaat de factuur op vrijdag uit.", None).is_empty());
    }

    fn report(text: &str, tags: &[&str]) -> model::item::Item {
        model::item::Item {
            id: "r1".to_string(),
            kind: model::item::Kind::Report,
            text: text.to_string(),
            bindings: vec![],
            severity: None,
            project: Some("shop".to_string()),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        }
    }

    #[test]
    fn evaluation_reports_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let db = store_in(&dir);
        let text = "From now on invoices go out on Friday.";
        assert!(proposal_line(&db, None, &report(text, &["evaluation-report"]), None).is_none());
        assert!(proposal_line(&db, None, &report(text, &[]), None).is_some());
        let mut rule = report(text, &[]);
        rule.kind = model::item::Kind::Rule;
        assert!(proposal_line(&db, None, &rule, None).is_none());
    }

    #[test]
    fn the_line_names_the_project_and_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let line = proposal_line(&store_in(&dir), None, &report("From now on invoices go out on Friday.", &[]), None).unwrap();
        assert!(line.starts_with("[THOR] This Report holds 1 sentence(s)"), "{line}");
        assert!(line.contains("project:\"shop\""), "{line}");
    }

    #[test]
    fn at_most_three_sentences_are_proposed() {
        let dir = tempfile::tempdir().unwrap();
        let text = (1..=MAX_PROPOSALS + 2).map(|n| format!("From now on invoice batch {n} goes out on Friday.")).collect::<Vec<_>>().join(" ");
        let found = candidates(&store_in(&dir), None, &text, None);
        assert_eq!(found.len(), MAX_PROPOSALS);
        assert_eq!(found[0], "From now on invoice batch 1 goes out on Friday.", "the first ones are kept");
    }

    #[test]
    fn a_long_sentence_is_shown_cut_and_a_sentence_at_the_limit_whole() {
        let at_limit = "a".repeat(SHOWN_CHARS);
        assert_eq!(shown(&at_limit), at_limit);
        let over = "a".repeat(SHOWN_CHARS + 1);
        assert_eq!(shown(&over), format!("{}...", "a".repeat(SHOWN_CHARS)));
    }

    #[test]
    fn a_report_without_a_project_names_this_project_in_the_template() {
        let dir = tempfile::tempdir().unwrap();
        let mut item = report("From now on invoices go out on Friday.", &[]);
        item.project = None;
        let line = proposal_line(&store_in(&dir), None, &item, None).unwrap();
        assert!(line.contains("project:\"<this project>\""), "{line}");
    }

    #[test]
    fn a_sentence_echoes_a_message_from_the_share_of_its_words_on_up() {
        let messages = vec!["alpha beta gamma zeta eta theta".to_string()];
        // Three of five words are in the message: exactly the share.
        assert!(echoes_an_owner_message("alpha beta gamma delta epsilon.", &messages));
        // Two of five are not enough.
        assert!(!echoes_an_owner_message("alpha beta delta epsilon iota.", &messages));
        // Fewer than the minimum number of words never echoes, however well they match.
        assert!(!echoes_an_owner_message("alpha beta gamma zeta.", &messages));
    }
}
