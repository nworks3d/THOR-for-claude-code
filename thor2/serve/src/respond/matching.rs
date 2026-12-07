//! Matching a plain rule against a reply, and the reason a block gives.

use super::*;

/// The paragraphs of `lower` that carry one of the rule's trigger terms, with
/// the one before each (what the claim is about is usually said there) and the
/// one after (a claim "Gecontroleerd:" is followed by its list). The whole
/// reply when no paragraph carries a term.
fn claim_text(lower: &str, triggers: &[String]) -> String {
    let paragraphs: Vec<&str> = lower.split("\n\n").collect();
    let triggers: Vec<String> = triggers.iter().map(|t| t.to_lowercase()).collect();
    let hits: Vec<usize> =
        paragraphs.iter().enumerate().filter(|(_, p)| triggers.iter().any(|t| p.contains(t.as_str()))).map(|(i, _)| i).collect();
    if hits.is_empty() {
        return lower.to_string();
    }
    let keep = |i: usize| hits.iter().any(|h| i + 1 >= *h && i <= h + 1);
    paragraphs.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, p)| *p).collect::<Vec<_>>().join(" ")
}

/// Whether what the turn looked at is what a claim of checking is about (the
/// rules marked `backed_by_turn_tools`): some call of the turn - a command, a
/// read, a search, a page - shares a naming word with the claim (its file name,
/// its command words, its address). A call that has nothing to do with the claim
/// does not back it.
/// The trigger words of the rule themselves do not count as naming anything.
pub(crate) fn turn_backs_claim(rule: &Rule, haystack_lower: &str, turn_commands: &[String]) -> bool {
    let skip: HashSet<String> = rule
        .any_of
        .iter()
        .chain(&rule.all_of)
        .flat_map(|t| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_string).collect::<Vec<_>>())
        .collect();
    let claim = naming_words(&claim_text(haystack_lower, &rule.any_of), &skip);
    turn_commands.iter().any(|call| {
        // A marker is "[tool] Name <target>": the tool's name names nothing.
        let call = match (call.strip_prefix("[tool] "), call.strip_prefix("[desc] ")) {
            (Some(marker), _) => marker.split_once(' ').map_or("", |(_, target)| target),
            (None, Some(why)) => why,
            (None, None) => call,
        };
        !naming_words(call, &skip).is_disjoint(&claim)
    })
}

/// Whether `rule`'s AND/OR/NOT/min_chars conditions hold against this
/// haystack - the whole non-positional matcher, built from the two halves
/// below so `evaluate_opt_in_checked` (in `verdict.rs`) reuses them rather than
/// reimplementing AND/OR/NOT next to a second copy that could drift from
/// this one.
pub(crate) fn rule_matches(rule: &Rule, haystack_lower: &str) -> bool {
    trigger_holds(rule, haystack_lower, &|term| haystack_lower.contains(term)) && !none_of_escaped(rule, haystack_lower)
}

/// The assistant's own words: the text without blockquote lines (optional
/// indentation, then `>`) and without fenced code blocks (``` or ~~~, closed by the
/// same marker, or running to the end when never closed). Quoted material and code
/// are not the writer's own words, so they do not count toward a length.
pub fn own_words(text: &str) -> String {
    let mut fence: Option<&str> = None;
    let mut kept: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
        } else if trimmed.starts_with("~~~") {
            fence = Some("~~~");
        } else if !trimmed.starts_with('>') {
            kept.push(line);
        }
    }
    kept.join("\n")
}

/// The length of a reply as its reader sees it, in the assistant's OWN words (see
/// `own_words`: quoted lines and code blocks are left out). The ADDRESS of a markdown link
/// (`[label](address)`) is not read either, so it is not counted - the label and one bracket are.
/// A reply that is under the limit once those are left out is not held for
/// length. An address is what stands
/// between `](` and its closing bracket with no white space in it (one pair of brackets inside
/// it allowed); anything else is counted as written.
pub fn visible_chars(text: &str) -> usize {
    let chars: Vec<char> = own_words(text).chars().collect();
    let (mut count, mut i) = (0usize, 0usize);
    while i < chars.len() {
        if chars[i] == ']' && chars.get(i + 1) == Some(&'(') {
            let (mut j, mut depth) = (i + 2, 1usize);
            while j < chars.len() && !chars[j].is_whitespace() {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
                j += 1;
            }
            if depth == 0 {
                count += 1;
                i = j + 1;
                continue;
            }
        }
        count += 1;
        i += 1;
    }
    count
}

/// The trigger side: `min_chars`, then every `all_of` term and (when there
/// are any) one `any_of` term present, where `present` answers for one
/// lowercased term - a plain substring test, or `occurs_as_claimed` for a rule
/// that counts only the assistant's own claims (see "reported speech").
pub(crate) fn trigger_holds(rule: &Rule, haystack_lower: &str, present: &dyn Fn(&str) -> bool) -> bool {
    // LONGER than the limit: a reply of exactly 1000 characters was held with "this answer is
    // over 1000 characters".
    if rule.min_chars > 0 && visible_chars(haystack_lower) <= rule.min_chars {
        return false;
    }
    if !rule.all_of.iter().all(|s| present(&s.to_lowercase())) {
        return false;
    }
    rule.any_of.is_empty() || rule.any_of.iter().any(|s| present(&s.to_lowercase()))
}

/// A `none_of` entry that would exempt a WHOLE reply from a length rule: a blockquote
/// line or a code fence. A rule with `min_chars` does not honour these (the length is
/// counted in the assistant's own words, so quoted material is already left out); a
/// rulebook that still lists them keeps working, the two entries are just ignored there.
pub(crate) fn is_retired_length_escape(rule: &Rule, term: &str) -> bool {
    rule.min_chars > 0 && matches!(term.to_lowercase().as_str(), "\n> " | "```")
}

/// The `none_of` side: any escape term present in `text`.
pub(crate) fn none_of_escaped(rule: &Rule, text: &str) -> bool {
    rule.none_of.iter().filter(|s| !is_retired_length_escape(rule, s)).any(|s| text.contains(&s.to_lowercase()))
}

/// The pure matcher: every rule's reminder that fires for this haystack, in
/// rulebook order.
pub fn evaluate(rules: &[Rule], haystack_lower: &str) -> Vec<String> {
    rules.iter().filter(|r| rule_matches(r, haystack_lower)).map(|r| r.reminder.clone()).collect()
}

/// The block reason for an assistant message, or `None` if nothing fires.
/// `rulebook_text` is the raw rulebook file contents (or None if it could not
/// be read - then nothing fires, fail-open).
pub fn block_reason(rulebook_text: Option<&str>, message: &str) -> Option<String> {
    let rules = rulebook_text.map(parse_rules).unwrap_or_default();
    if rules.is_empty() {
        return None;
    }
    let fired = evaluate(&rules, &haystack(message));
    if fired.is_empty() {
        None
    } else {
        Some(format!("[THOR] {}", fired.join("  ||  ")))
    }
}
