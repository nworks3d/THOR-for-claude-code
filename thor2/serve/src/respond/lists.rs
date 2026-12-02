//! The list exemption and the first-session list.

use super::*;

// --------------------------------------------------------- list exemption
//
// FALSE BLOCK A, reported by the owner from other sessions, fixed
// `answer-is-too-long` blocked a reply that was a list the owner
// had explicitly asked for - its only two escapes (a quoted blockquote, a
// code fence) have nothing to do with an ordinary markdown list, so a long,
// entirely compliant list had no way to pass. The fix is deliberately
// narrower than "never block a list": it stands the rule aside only when
// BOTH (a) the owner's own last prompt asked for one (`list_request_any_of`,
// matched the same case-insensitive substring way as every other term list
// in this file - a small explicit word list, never fuzzy, so a rulebook
// author can see exactly what triggers it) AND (b) the reply itself actually
// reads as a list. Requiring both matters: the exemption is for the LIST,
// not for a long prose answer that merely follows a prompt that happened to
// ask for one - that answer failed to do what was asked and must still be
// challenged for its length, same as before this field existed.

/// Whether trimmed line `line` opens with a list marker: a bullet (`-`, `*`, `+`) followed by a
/// space (or nothing but the bullet itself), or an ordered marker (one or more digits then `.` or
/// `)`, or one or two digits then `:`) followed by a space or nothing, or a glossary entry
/// (`**term**: description` or `**term:** description`). A markdown table row (a line that opens
/// with `|` and holds a second `|`) is a list line too: a table is the list an owner asks for when
/// he says "per wallet" or "what do these hold".
pub(crate) fn is_list_line(line: &str) -> bool {
    let t = line.trim();
    if let Some(row) = t.strip_prefix('|') {
        return row.contains('|');
    }
    let mut chars = t.chars();
    match chars.next() {
        Some('-') | Some('*') | Some('+') => return matches!(chars.next(), Some(' ') | None) || is_glossary_entry(t),
        _ => {}
    }
    let after_digits = t.trim_start_matches(|c: char| c.is_ascii_digit());
    if after_digits.len() == t.len() {
        return false; // no leading digit at all
    }
    // A colon closes a step number (`1:`, `12:`), not a year or an amount (`2026: the year`).
    let digits = t.len() - after_digits.len();
    let closers: &[char] = if digits <= 2 { &['.', ')', ':'] } else { &['.', ')'] };
    if let Some(rest) = after_digits.strip_prefix(closers) {
        return rest.starts_with(' ') || rest.is_empty();
    }
    false
}

/// A glossary entry: `**term**: description` or `**term:** description`, with a term and a
/// description after it.
fn is_glossary_entry(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("**") else { return false };
    let Some(close) = rest.find("**") else { return false };
    let (term, after) = (&rest[..close], &rest[close + 2..]);
    let described = |text: &str| text.strip_prefix(' ').is_some_and(|d| !d.trim().is_empty());
    !term.trim().is_empty() && (after.strip_prefix(':').is_some_and(described) || (term.ends_with(':') && described(after)))
}

/// Whether `haystack_lower` reads as a LIST: at least three non-blank lines
/// are list lines (`is_list_line`), and they are the MAJORITY of the
/// non-blank lines - never fooled by one bullet buried in five paragraphs of
/// prose, which is presence, not shape. Blank lines are not counted either
/// way (a blank line between list items is normal list formatting, not
/// prose diluting it).
pub(crate) fn is_mostly_list_lines(haystack_lower: &str) -> bool {
    let mut list_lines = 0usize;
    let mut total = 0usize;
    for line in haystack_lower.lines() {
        if line.trim().is_empty() {
            continue;
        }
        total += 1;
        if is_list_line(line) {
            list_lines += 1;
        }
    }
    list_lines >= 3 && list_lines * 2 >= total
}

/// Whether `rule.list_request_any_of` exempts this match: the prompt asked
/// for a list (a term is present in `prompt_lower`) AND the reply itself is
/// mostly list lines. `list_request_any_of` empty, or no prompt text at all
/// (`prompt_lower` empty - the transcript could not be read, see
/// `last_user_prompt`'s own doc comment), both mean the constraint never
/// applies - never an escape, exactly as if the field did not exist.
pub(crate) fn list_exempted(rule: &OptInRule, prompt_lower: &str, haystack_lower: &str) -> bool {
    if rule.list_request_any_of.is_empty() || prompt_lower.is_empty() {
        return false;
    }
    let asked_for_a_list = rule.list_request_any_of.iter().any(|t| prompt_lower.contains(&t.to_lowercase()));
    asked_for_a_list && is_mostly_list_lines(haystack_lower)
}

/// Whether the owner's prompt explicitly asked for a summary or an overview
/// (`overview_request_any_of`) and the reply is still within the longer
/// allowance that earns (`overview_max_chars`). by the
/// answer-guard sweep: the owner asked "Kan je eens samenvatten wat de nieuwe
/// gebruiker te zien krijgt", and the reply WAS that overview, about 1,100
/// characters of structured prose; the length rule held it because
/// "samenvatten" was no request word and the reply was not list-shaped. No
/// prompt text at all, an empty term list or a zero allowance never exempts.
pub(crate) fn overview_allowed(rule: &OptInRule, prompt_lower: &str, haystack_lower: &str) -> bool {
    if rule.overview_request_any_of.is_empty() || rule.overview_max_chars == 0 || prompt_lower.is_empty() {
        return false;
    }
    rule.overview_request_any_of.iter().any(|t| prompt_lower.contains(&t.to_lowercase()))
        && visible_chars(haystack_lower) <= rule.overview_max_chars
}

// ------------------------------------------------- the first-session list
//
// Why:
// The first reply of a new install MUST show the numbered list of everything the
// install arranged (`ops::questionnaire::render_list`, twelve lines, about 2,900
// characters). The user did not ask for an overview, so the style rules about the
// owner's own reading (`owner_reading_only`: the length rule, the summary-first
// rule) would hold the very first reply the memory ever gives.
//
// The reply is recognised by SHAPE, in any language, because the assistant shows
// the list in the user's own language: numbered lines 1 to
// `SETUP_LIST_MIN_ITEMS`, and the one item a translation keeps verbatim
// (the `CHANGELOG.md` file of item 12).
// A test in `ops` renders the real list and holds that it is recognised.
// Capped at `SETUP_LIST_MAX_CHARS`, so the exemption is for the list reply and
// not for an essay that happens to contain one. It stands aside for
// `owner_reading_only` rules only: the honesty rules keep reading it.

/// How many numbered lines (1, 2, 3, ...) the first-session list reply must carry.
pub const SETUP_LIST_MIN_ITEMS: usize = 10;

/// The longest reply that still counts as the first-session list reply.
pub const SETUP_LIST_MAX_CHARS: usize = 6000;

/// Whether `haystack_lower` (see `haystack`) is the first-session list reply.
pub fn is_setup_list_reply(haystack_lower: &str) -> bool {
    if haystack_lower.chars().count() > SETUP_LIST_MAX_CHARS
        || !haystack_lower.contains("changelog.md")
    {
        return false;
    }
    let mut next = 1usize;
    for line in haystack_lower.lines() {
        let item = line.trim_start_matches(['*', '_', '#', '-', ' ']);
        let number = format!("{next}");
        let numbered = item
            .strip_prefix(number.as_str())
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with(')'));
        if numbered {
            next += 1;
        }
    }
    next > SETUP_LIST_MIN_ITEMS
}
