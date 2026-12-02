//! Another party's words and negated claims: when a trigger in a reply is not the assistant's own claim.

use super::*;

// -------------------------------------------------------- reported speech
//
// Why: The rule
// that demands "verify before claiming you cannot" held an answer in which the
// assistant QUOTED what another model had said ("het model meldde geen toegang
// te hebben") and claimed nothing itself. Its trigger is a plain substring, so
// it cannot tell the assistant's own "I cannot" from a report of someone
// else's.
//
// A rule opts in with `own_claims_only: true` (no rule changes by itself: a
// rule about the SHAPE of a reply, such as the summary or the length rule,
// still reads every word, whoever said it). For such a rule, one occurrence of
// a trigger term does not count when it sits in another party's words:
// - REPORTED: earlier in the same sentence a reporting word ("meldde", "zei",
//   "volgens", "said", "reported", "according to", ...) introduces it, with no
//   clause boundary (a comma, a semicolon, "en", "maar", "and", "but", ...)
//   between that word and the trigger, and no first-person word ("ik", "we",
//   "I", "my", ...) in the clause of the reporting word - nor in the trigger
//   itself, unless a colon after the reporting word has opened the other
//   party's own words ("the agent said: I don't have access");
// - QUOTED: it sits inside quotation marks, inline code, a blockquote or a
//   fenced block, and the words framing the quote (the clause before it, or an
//   attribution right after it such as '"...", zei ik') carry no first-person
//   word.
// Everything else is the assistant's own voice, and the rule fires on it as
// before. The rule fires when at least one occurrence is in the assistant's
// own voice, so a report next to a real claim still fires.
//
// Deliberately biased toward firing: a first-person word anywhere in the
// frame keeps the occurrence the assistant's own, even where a person would
// read it as a report ("het model zei dat ik geen toegang had"), and a
// reporting word cut off by a comma no longer governs what follows. A false
// block costs a rewrite; a real "I cannot" slipping through is what the rule
// exists to stop. One gap the other way, also deliberate: a quotation with no
// frame at all ('de NAS gaf "geen toegang"') counts as a quote, because a
// quotation mark is itself the sign of a mention.

/// The marks a quote is opened and closed with: straight and curly double
/// quotes, the low opening quote, guillemets, and a backtick.
const QUOTE_MARKS: &[char] = &['"', '\u{201c}', '\u{201d}', '\u{201e}', '\u{ab}', '\u{bb}', '`'];

/// Words that make the speaker the assistant itself (or a group it is in).
const FIRST_PERSON: &[&str] =
    &["ik", "mij", "me", "mijn", "m'n", "wij", "we", "ons", "onze", "i", "i'm", "i've", "i'd", "i'll", "my", "mine", "us", "our"];

/// One-word reporting words: another party's words follow.
const REPORTING_WORDS: &[&str] = &[
    "meldde", "meldden", "meldt", "melden", "vermeldde", "vermeldt", "zei", "zeiden", "zegt", "zeggen", "schreef",
    "schreven", "schrijft", "antwoordde", "antwoordden", "antwoordt", "beweerde", "beweerden", "beweert", "claimde",
    "claimt", "rapporteerde", "rapporteert", "verklaarde", "verklaart", "volgens", "aldus", "concludeerde",
    "concludeert", "dacht", "denkt", "klaagde", "waarschuwde", "said", "says", "reported", "reports", "claimed",
    "claims", "wrote", "writes", "replied", "replies", "answered", "answers", "stated", "states", "told", "tells",
    "concluded", "concludes", "thought", "thinks", "believed", "believes", "complained", "insisted", "responded",
    "responds", "mentioned", "mentions", "warned",
];

/// Two-word reporting phrases.
const REPORTING_PHRASES: &[(&str, &str)] =
    &[("gaf", "aan"), ("geeft", "aan"), ("liet", "weten"), ("laat", "weten"), ("according", "to")];

/// Reporting words that open an attribution phrase, closed by a comma that is
/// no clause boundary ("Volgens de agent, ...", "According to the log, ...").
const ATTRIBUTION_WORDS: &[&str] = &["volgens", "aldus", "according"];

/// Words that open a new clause, cutting a reporting word off from what follows.
const CLAUSE_WORDS: &[&str] = &["en", "maar", "want", "dus", "and", "but", "so"];

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}'
}

/// The words of `text` with their byte offsets (start, end), a curly
/// apostrophe read as a straight one.
pub(crate) fn words(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        match (is_word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i, text[s..i].replace('\u{2019}', "'")));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len(), text[s..].replace('\u{2019}', "'")));
    }
    out
}

fn has_first_person(text: &str) -> bool {
    words(text).iter().any(|(_, _, w)| FIRST_PERSON.contains(&w.as_str()))
}

/// The byte span of the LAST reporting word or phrase in `text`.
fn last_reporting_word(text: &str) -> Option<(usize, usize)> {
    let ws = words(text);
    let mut found = None;
    for (i, (start, end, w)) in ws.iter().enumerate() {
        if REPORTING_WORDS.contains(&w.as_str()) {
            found = Some((*start, *end));
        }
        if let Some((_, next_end, next)) = ws.get(i + 1) {
            if REPORTING_PHRASES.iter().any(|(a, b)| a == w && b == next) {
                found = Some((*start, *next_end));
            }
        }
    }
    found
}

fn starts_with_reporting_word(text: &str) -> bool {
    let ws = words(text);
    match ws.first() {
        Some((_, _, w)) if REPORTING_WORDS.contains(&w.as_str()) => true,
        Some((_, _, w)) => {
            ws.get(1).is_some_and(|(_, _, next)| REPORTING_PHRASES.iter().any(|(a, b)| a == w && b == next))
        }
        None => false,
    }
}

/// The byte offset just past the last clause boundary in `text` (a comma, a
/// semicolon, or a clause word), or 0.
fn last_clause_start(text: &str) -> usize {
    let punct = text.rfind([',', ';']).map_or(0, |i| i + 1);
    let word =
        words(text).iter().rev().find(|(_, _, w)| CLAUSE_WORDS.contains(&w.as_str())).map_or(0, |(_, end, _)| *end);
    punct.max(word)
}

fn has_clause_boundary(text: &str) -> bool {
    text.contains([',', ';']) || words(text).iter().any(|(_, _, w)| CLAUSE_WORDS.contains(&w.as_str()))
}

/// The frame the last reporting word in `lead` opens: the words from the start
/// of its clause up to where the other party's words begin, and whether a
/// colon opened them. `None` when there is no reporting word, or a clause
/// boundary after it cuts it off from the end of `lead` - except the one comma
/// that closes an attribution phrase ("According to the agent, ...").
fn reporting_frame(lead: &str) -> Option<(&str, bool)> {
    let (word_start, word_end) = last_reporting_word(lead)?;
    let after_word = &lead[word_end..];
    let opens_attribution = words(&lead[word_start..word_end])
        .first()
        .is_some_and(|(_, _, w)| ATTRIBUTION_WORDS.contains(&w.as_str()));
    let cut_off =
        if opens_attribution { has_clause_boundary(&after_word.replacen(',', " ", 1)) } else { has_clause_boundary(after_word) };
    if cut_off {
        return None;
    }
    let clause_start = last_clause_start(&lead[..word_start]);
    Some(match after_word.find(':') {
        Some(colon) => (&lead[clause_start..word_end + colon], true),
        None => (&lead[clause_start..], false),
    })
}

/// Whether a reporting word in `lead` (the sentence up to the trigger) hands
/// `trigger` to another party - see this section's own comment.
fn reported_by_another_party(lead: &str, trigger: &str) -> bool {
    match reporting_frame(lead) {
        Some((frame, speech_opened)) => !has_first_person(frame) && (speech_opened || !has_first_person(trigger)),
        None => false,
    }
}

/// Whether the words framing a quote leave it another party's: no
/// first-person word in the clause before it (from the reporting word's clause
/// when there is one), and no first-person word in an attribution right after
/// it ('"...", zei ik').
fn quote_frame_is_another_party(before: &str, after: &str) -> bool {
    let frame = reporting_frame(before).map_or(&before[last_clause_start(before)..], |(frame, _)| frame);
    if has_first_person(frame) {
        return false;
    }
    let attribution = after.trim_start_matches(|c: char| c.is_whitespace() || ",.:;!?".contains(c));
    let attribution = &attribution[..attribution.find([',', ';', '.', '!', '?', '\n']).unwrap_or(attribution.len())];
    !(starts_with_reporting_word(attribution) && has_first_person(attribution))
}

/// `text` with the inside of every closed quote left out, so a quote's own
/// words are never read as its frame's.
pub(crate) fn blank_closed_quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open: Option<usize> = None;
    for c in text.chars() {
        if QUOTE_MARKS.contains(&c) {
            match open {
                None => {
                    out.push(c);
                    open = Some(out.len());
                }
                Some(at) => {
                    out.truncate(at);
                    out.push(c);
                    open = None;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The start of the sentence byte `at` sits in, never before `floor`.
fn sentence_start(hay: &str, floor: usize, at: usize) -> usize {
    ["! ", "? ", ". "]
        .iter()
        .filter_map(|end| hay[floor..at].rfind(end).map(|i| floor + i + end.len()))
        .max()
        .unwrap_or(floor)
}

/// Whether the occurrence of a trigger term at byte `at` (length `len`) in
/// `hay` sits in another party's words - see this section's own comment.
fn occurrence_is_another_partys(hay: &str, at: usize, len: usize) -> bool {
    // A fenced block, or a blockquote line: its frame is the last plain line
    // before it.
    let mut in_fence = false;
    let mut fence_frame = "";
    let mut plain_before = "";
    let mut offset = 0usize;
    for line in hay.split('\n') {
        let end = offset + line.len();
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```");
        if at >= offset && at <= end {
            if in_fence && !is_fence {
                return quote_frame_is_another_party(fence_frame, "");
            }
            if trimmed.starts_with('>') {
                return quote_frame_is_another_party(plain_before, "");
            }
            break;
        }
        if is_fence {
            if !in_fence {
                fence_frame = plain_before;
            }
            in_fence = !in_fence;
        } else if !in_fence && !trimmed.is_empty() && !trimmed.starts_with('>') {
            plain_before = line;
        }
        offset = end + 1;
    }
    let line_start = hay[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = hay[at..].find('\n').map_or(hay.len(), |i| at + i);
    let quote_marks_before: Vec<usize> =
        hay[line_start..at].char_indices().filter(|(_, c)| QUOTE_MARKS.contains(c)).map(|(i, _)| line_start + i).collect();
    if quote_marks_before.len() % 2 == 1 {
        let open_at = *quote_marks_before.last().expect("an odd count is at least one");
        let before = blank_closed_quotes(&hay[sentence_start(hay, line_start, open_at)..open_at]);
        let rest = &hay[at + len..line_end];
        let after = rest.char_indices().find(|(_, c)| QUOTE_MARKS.contains(c)).map_or("", |(i, c)| &rest[i + c.len_utf8()..]);
        return quote_frame_is_another_party(&before, after);
    }
    let lead = blank_closed_quotes(&hay[sentence_start(hay, line_start, at)..at]);
    reported_by_another_party(&lead, &hay[at..at + len])
}

/// The trigger side of a rule (`trigger_holds`) with `own_claims_only`
/// honoured.
pub(crate) fn trigger_fires(rule: &OptInRule, haystack_lower: &str) -> bool {
    let scopes = !rule.hedge_words_before.is_empty() || !rule.scope_words_after.is_empty() || rule.list_label_scopes;
    if rule.own_claims_only || rule.affirmative_only || rule.word_start || rule.quotes_exempt || rule.fenced_only_exempt || scopes {
        trigger_holds(&rule.base, haystack_lower, &|term| occurs_as_claimed(haystack_lower, term, rule))
    } else {
        trigger_holds(&rule.base, haystack_lower, &|term| haystack_lower.contains(term))
    }
}

// -------------------------------------------------------- negated claims
//
// Why: The rule that demands
// "name the VERSION whenever you say something is pushed, deployed or now
// running" held a reply that said "niets gecommit, gepusht of gedeployd" - a
// plain substring match cannot tell the claim from its opposite.
//
// A rule opts in with `affirmative_only: true`. One occurrence of a trigger
// term then does not count when a negation word ("niet", "niets", "geen",
// "nooit", "not", "never", "without", ...) stands within the six words before
// it in the same sentence, with no contrast word ("maar", "but", "wel", ...)
// between them. A comma does not end the reach: "niets gecommit, gepusht of
// gedeployd" negates all three. "no" alone is not a negation word here: it
// opens too many harmless sentences ("No problem, pushed to dev").
//
// Biased like the reported-speech reading: a negation further back than six
// words, or cut off by a full stop, leaves the claim a claim.

/// How many words before a trigger term a negation can reach.
const NEGATION_REACH: usize = 6;

/// Whether the words just before byte `at` of `hay` negate what follows.
fn negated_before(hay: &str, at: usize) -> bool {
    let lead = &hay[sentence_start(hay, 0, at)..at];
    let before = words(lead);
    for (_, _, word) in before.iter().rev().take(NEGATION_REACH) {
        let word = word.to_lowercase();
        if crate::prompt::CONTRASTS.contains(&word.as_str()) {
            return false;
        }
        if word != "no" && crate::prompt::NEGATORS.contains(&word.as_str()) {
            return true;
        }
    }
    false
}

/// Whether `term_lower` occurs in `hay` at least once as the assistant's
/// claim: in its own voice when the rule asks for that, not negated when the
/// rule is affirmative-only, outside quotes when quotes are exempt, and not
/// hedged or scoped by the words around it (`occurrence_is_scoped`).
pub(crate) fn occurs_as_claimed(hay: &str, term_lower: &str, rule: &OptInRule) -> bool {
    if term_lower.is_empty() {
        return true;
    }
    hay.match_indices(term_lower).any(|(at, t)| {
        (!rule.own_claims_only || !occurrence_is_another_partys(hay, at, t.len()))
            && (!rule.affirmative_only || !negated_before(hay, at))
            && (!rule.word_start || !hay[..at].chars().next_back().is_some_and(char::is_alphanumeric))
            && (!rule.quotes_exempt || !inside_quotes(hay, at))
            && (!rule.fenced_only_exempt || !inside_fence(hay, at))
            && !occurrence_is_scoped(rule, hay, at, t.len())
    })
}

/// Whether the words around the occurrence at byte `at` (length `len`) make it
/// something other than an absolute claim: a hedge word earlier in its
/// sentence ("zodra", "of", "once"), a scope word later in its clause ("op",
/// "behalve", "except"), or - on a list line - a label and colon before it.
fn occurrence_is_scoped(rule: &OptInRule, hay: &str, at: usize, len: usize) -> bool {
    let line_start = hay[..at].rfind('\n').map_or(0, |i| i + 1);
    let has_word = |text: &str, list: &[String]| {
        words(text).iter().any(|(_, _, w)| list.iter().any(|l| l.to_lowercase() == *w))
    };
    if !rule.hedge_words_before.is_empty() {
        let lead = &hay[sentence_start(hay, line_start, at)..at];
        if has_word(lead, &rule.hedge_words_before) {
            return true;
        }
    }
    if !rule.scope_words_after.is_empty() {
        let tail = &hay[at + len..];
        let end = [". ", "! ", "? ", ": ", "; ", "\n"].iter().filter_map(|stop| tail.find(stop)).min().unwrap_or(tail.len());
        if has_word(&tail[..end], &rule.scope_words_after) {
            return true;
        }
    }
    let line = &hay[line_start..at];
    rule.list_label_scopes && is_list_line(line) && line.contains(':')
}

/// Whether byte `at` of `hay` sits on a line inside a fenced code block
/// (between two lines that start with three backticks).
fn inside_fence(hay: &str, at: usize) -> bool {
    let mut in_fence = false;
    let mut offset = 0usize;
    for line in hay.split('\n') {
        let end = offset + line.len();
        let is_fence = line.trim_start().starts_with("```");
        if at >= offset && at <= end {
            return in_fence && !is_fence;
        }
        if is_fence {
            in_fence = !in_fence;
        }
        offset = end + 1;
    }
    false
}

/// Whether byte `at` of `hay` sits inside quotation marks or inline code: an
/// odd number of quote marks before it on its line.
fn inside_quotes(hay: &str, at: usize) -> bool {
    let line_start = hay[..at].rfind('\n').map_or(0, |i| i + 1);
    hay[line_start..at].chars().filter(|c| QUOTE_MARKS.contains(c)).count() % 2 == 1
}
