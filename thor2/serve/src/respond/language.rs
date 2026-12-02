//! The reply language checks: clearly English prose, and the language the owner chose.

use super::*;

// ----------------------------------------------------------- reply language
//
// FOUND IN A REAL EVALUATION: the closing
// messages of a session came out in English for an owner who writes Dutch, and
// nothing in the guard looked at the language at all.
//
// A rule opts in with `expected_language: "nl"` (also "de", "fr", "es"). It
// then fires only when ALL of this holds, and stays silent on any doubt:
//   - the reply's plain prose is at least `LANGUAGE_MIN_PROSE_CHARS` long
//     (fenced code, inline code, blockquotes and quoted text are left out);
//   - that prose clearly reads as English: at least a fifth of its words are
//     English function words that are no word of the expected language, and
//     the expected language's own words are rare in it;
//   - the owner's last prompt shows the expected language: at least two of its
//     words, and more than it has English ones. A prompt that is short, in
//     English, mixed or unreadable never fires the rule, so an owner who
//     switches to English for a moment is never answered with a reminder.
// A language with no word list (or "en") never fires. Words, not guesses: a
// reply is judged on function-word counts only, so a wrong verdict needs a
// reply that is mostly English function words inside a conversation the owner
// holds in the other language.

/// The least plain prose, in characters, a reply needs before its language is
/// read at all.
const LANGUAGE_MIN_PROSE_CHARS: usize = 200;

/// The least words of prose a reply needs, so a few long words never decide.
const LANGUAGE_MIN_WORDS: usize = 30;

/// English function words that are not words of Dutch, German, French or
/// Spanish ("of", "is", "in", "on", "was", "had", "been", "we", "me" and "he"
/// are left out: Dutch or German use them).
const ENGLISH_WORDS: &[&str] = &[
    "the", "and", "to", "that", "with", "this", "are", "for", "it", "you", "not", "have", "from", "but", "which", "will", "be", "or",
    "they", "there", "would", "can", "has", "its", "what", "when", "then", "than", "your", "our", "their", "all", "also", "only",
    "if", "were", "should", "could", "these", "those", "into", "about", "because", "them", "some", "any", "more", "my", "do",
    "does", "did", "by", "at", "i",
];

const DUTCH_WORDS: &[&str] = &[
    "de", "het", "een", "en", "van", "dat", "niet", "die", "ik", "je", "op", "te", "met", "voor", "zijn", "er", "maar", "ook",
    "als", "dan", "nog", "wel", "naar", "bij", "aan", "om", "dit", "deze", "kan", "wordt", "heb", "heeft", "uit", "over", "zo",
    "hij", "ons", "mijn", "wat", "hoe", "waar", "dus", "nu", "alles", "doe", "kun", "graag", "ja", "nee", "is", "in", "of", "was",
    "we", "ze", "zou", "moet", "gaat", "geen", "tot", "worden",
];

const GERMAN_WORDS: &[&str] = &[
    "ich", "und", "der", "die", "das", "nicht", "ist", "ein", "eine", "zu", "mit", "f\u{fc}r", "auf", "dass", "auch", "den", "dem",
    "von", "sie", "wir", "es", "im", "aber", "wie", "was", "kann", "bitte", "ja", "nein", "noch", "nur", "wenn", "oder", "bei",
    "sind", "wird", "habe", "hat",
];

const FRENCH_WORDS: &[&str] = &[
    "le", "la", "les", "un", "une", "des", "et", "est", "que", "qui", "pas", "pour", "dans", "avec", "je", "tu", "il", "nous",
    "vous", "ce", "cette", "sur", "mais", "ou", "au", "du", "ne", "plus", "tr\u{e8}s", "merci", "oui", "non", "sont", "fait",
];

const SPANISH_WORDS: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "y", "es", "que", "no", "por", "para", "con", "en", "se", "mi", "lo", "como", "pero",
    "m\u{e1}s", "muy", "gracias", "hola", "este", "esta", "del", "al", "son", "est\u{e1}",
];

/// The function words of a language the guard can read, or `None`.
fn language_words(code: &str) -> Option<&'static [&'static str]> {
    match code {
        "nl" => Some(DUTCH_WORDS),
        "de" => Some(GERMAN_WORDS),
        "fr" => Some(FRENCH_WORDS),
        "es" => Some(SPANISH_WORDS),
        _ => None,
    }
}

/// The plain prose of a text (already lowercased): without fenced code
/// blocks, blockquote lines, inline code and quoted text. Quoted words are
/// reading material, not the language the writer writes in.
fn plain_prose(lower: &str) -> String {
    let mut in_fence = false;
    let mut kept: Vec<String> = Vec::new();
    for line in lower.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.starts_with('>') {
            continue;
        }
        kept.push(blank_closed_quotes(line));
    }
    kept.join("\n")
}

/// How many of `text`'s words are in each of two word lists, and how many
/// words (anything with a letter) there are.
fn word_hits(text: &str, first: &[&str], second: &[&str]) -> (usize, usize, usize) {
    let (mut a, mut b, mut total) = (0, 0, 0);
    for (_, _, word) in words(text) {
        if !word.chars().any(char::is_alphabetic) {
            continue;
        }
        total += 1;
        a += usize::from(first.contains(&word.as_str()));
        b += usize::from(second.contains(&word.as_str()));
    }
    (a, b, total)
}

/// Whether the owner's prompt shows `expected` words: two or more of them, and
/// more than English ones.
fn prompt_shows_language(prompt_lower: &str, expected: &[&str]) -> bool {
    let (own, english, _) = word_hits(&plain_prose(prompt_lower), expected, ENGLISH_WORDS);
    own >= 2 && own > english
}

/// Whether the prose clearly reads as English and not as `expected`.
fn prose_is_clearly_english(prose: &str, expected: &[&str]) -> bool {
    if prose.chars().count() < LANGUAGE_MIN_PROSE_CHARS {
        return false;
    }
    let (english, own, total) = word_hits(prose, ENGLISH_WORDS, expected);
    total >= LANGUAGE_MIN_WORDS && english * 5 >= total && own * 4 < english
}

// ------------------------------------------------- the language the owner chose
//
// `install --set-language <code>` writes the owner's choice beside the store
// (`plan::reply_language`). With no choice nothing below runs at all. With one,
// `rulebook_with_language` adds a blocking rule for the owner's own reading, and
// a reply is sent back once when its plain prose clearly reads as another
// supported language. The prompt is not consulted: the failure this exists for is
// a reply that drifts into English right after an English MACHINE message (a
// helper's report, a hook note, a summary), when the last prompt proves nothing.
// Same word-count reading as above, silent on any doubt.

/// The languages the owner can choose and the detector can tell apart:
/// (code, English name).
pub const CHOOSABLE_LANGUAGES: &[(&str, &str)] =
    &[("nl", "Dutch"), ("en", "English"), ("de", "German"), ("fr", "French"), ("es", "Spanish")];

/// The English name of a choosable language code, or `None`.
pub fn language_name(code: &str) -> Option<&'static str> {
    CHOOSABLE_LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

fn chosen_words(code: &str) -> Option<&'static [&'static str]> {
    if code == "en" {
        Some(ENGLISH_WORDS)
    } else {
        language_words(code)
    }
}

/// Words that sit in another language's list and are also plain English, so
/// they count as evidence for neither side.
const SHARED_WITH_ENGLISH: &[&str] = &["is", "in", "of", "was", "we", "me", "he", "on", "an", "as", "so", "am", "over", "even", "had"];

/// `text` without the tokens that are paths, addresses or mail addresses.
fn without_paths(text: &str) -> String {
    let keep = |t: &&str| !(t.contains('/') || t.contains('\\') || t.contains('@'));
    text.lines().map(|l| l.split_whitespace().filter(keep).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

/// Whether plain `prose` clearly reads as a supported language other than
/// `expected`: long enough, and one other language's own function words (the
/// ones the expected language does not share) make up at least a fifth of all
/// words while the expected language's words stay under a quarter of those.
fn prose_is_clearly_other_language(prose: &str, expected: &str) -> bool {
    let Some(own_list) = chosen_words(expected) else { return false };
    if prose.chars().count() < LANGUAGE_MIN_PROSE_CHARS {
        return false;
    }
    let mut total = 0;
    let mut own = 0;
    let mut other: Vec<usize> = vec![0; CHOOSABLE_LANGUAGES.len()];
    for (_, _, word) in words(prose) {
        if !word.chars().any(char::is_alphabetic) {
            continue;
        }
        total += 1;
        if SHARED_WITH_ENGLISH.contains(&word.as_str()) {
            continue; // reads as the same word in English: proves nothing either way
        }
        if own_list.contains(&word.as_str()) {
            own += 1;
            continue;
        }
        for (i, (code, _)) in CHOOSABLE_LANGUAGES.iter().enumerate() {
            if *code != expected && chosen_words(code).is_some_and(|l| l.contains(&word.as_str())) {
                other[i] += 1;
            }
        }
    }
    total >= LANGUAGE_MIN_WORDS && other.iter().any(|&hits| hits * 5 >= total && own * 4 < hits)
}

/// The rulebook text with the owner's chosen-language rule added, or the
/// rulebook unchanged when no language was chosen. An unreadable rulebook is
/// replaced by just that one rule: the choice must hold on its own.
pub fn rulebook_with_language(rulebook_text: Option<String>, language: Option<&str>) -> Option<String> {
    let Some(code) = language else { return rulebook_text };
    let Some(name) = language_name(code) else { return rulebook_text };
    let mut rules = match rulebook_text.as_deref().map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Array(a))) => a,
        _ => vec![],
    };
    rules.push(serde_json::json!({
        "id": "reply-language-chosen",
        "tier": "block",
        "owner_reading_only": true,
        "expected_language": code,
        "language_chosen": true,
        "reminder": format!(
            "This reply is for the owner, who chose {name} as the language you talk in, but it reads as another language. Rewrite it in {name}. This holds also right after a machine message (a helper's report, a hook note, a summary): the owner reads {name}. Code, file names and quoted text may stay as they are."
        ),
    }));
    Some(Value::Array(rules).to_string())
}

/// The language gate of a rule: `true` when the rule has no
/// `expected_language` (nothing to gate), else only for an English reply to a
/// prompt in the expected language (see this section's comment).
pub(crate) fn language_gate_open(rule: &OptInRule, haystack_lower: &str, prompt_lower: &str) -> bool {
    let Some(code) = rule.expected_language.as_deref() else { return true };
    if rule.language_chosen {
        return prose_is_clearly_other_language(&without_paths(&plain_prose(haystack_lower)), code);
    }
    let Some(expected) = language_words(code) else { return false };
    if prompt_lower.is_empty() || !prompt_shows_language(prompt_lower, expected) {
        return false;
    }
    prose_is_clearly_english(&plain_prose(haystack_lower), expected)
}
