use super::*;

/// Whether `literal` occurs in `text` on token boundaries.
pub fn literal_at_boundary(text: &str, literal: &str) -> bool {
    find_at_boundary(text, literal).is_some()
}

/// `literal` with its whitespace collapsed to single spaces - the form it is
/// looked for in a segment's joined words.
fn collapsed(literal: &str) -> String {
    literal.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where `literal` sits in `seg`, on token boundaries: the text it was found
/// in (the unit's raw text, its joined words, or the joined head) and the
/// literal as found there. `None` when it is in none of them.
pub fn literal_site(seg: &Segment, literal: &str) -> Option<(String, String)> {
    // A `key=value` literal on a tool call names one input field: it is read
    // in the field tokens and nowhere else.
    if seg.tool && field_token(literal).is_some() {
        return literal_at_boundary(&seg.fields, literal).then(|| (seg.fields.clone(), literal.to_string()));
    }
    // A FLAG belongs to the command it is typed on (see `flag_of_another_command`).
    if flag_of_another_command(seg, literal) {
        return None;
    }
    // What a read-only search looks FOR (its pattern) is not looked at: it writes nothing.
    let (unit, command_len, unit_words) = match &seg.masked {
        Some(m) => (m.unit.as_str(), m.command_len, m.unit_words.as_str()),
        None => (seg.unit.as_str(), seg.command_len, seg.unit_words.as_str()),
    };
    if let Some(at) = find_at_boundary(unit, literal) {
        // Quote the part it sits in: the command text, or what follows it.
        let cut = command_len.min(unit.len());
        let part = if at < cut { unit.get(..cut) } else { unit.get(cut..) };
        let part = part.map(str::trim).filter(|p| literal_at_boundary(p, literal)).unwrap_or(unit);
        return Some((part.to_string(), literal.to_string()));
    }
    let short = collapsed(literal);
    if short.is_empty() {
        return None;
    }
    if literal_at_boundary(unit_words, &short) {
        return Some((unit_words.to_string(), short));
    }
    let head = match &seg.masked {
        Some(m) => m.head.join(" "),
        None => seg.head_text(),
    };
    literal_at_boundary(&head, &short).then_some((head, short))
}

/// A FLAG IS READ ON ITS OWN COMMAND. A literal that is one flag
/// (it starts with `-` and holds no whitespace) is not looked for in the whole unit like any other
/// literal, or a rule that forbids `-n` on `git commit` would refuse `git commit -m x 2>&1 | tail -n 3`
/// (the flag of another command of the pipeline), `git commit -m "first -n second"` (text of a
/// message) and a commit whose heredoc message holds the flag. A flag takes effect only as a
/// word of the command it is typed on, so it is looked for there: in the segment's own words,
/// a word that holds whitespace (a quoted text) left out.
///
/// `false` (the unit is read) whenever the flag could still reach this command from
/// elsewhere in the unit: a tool call, a word of the command that is expanded when it runs
/// (`$F`, a backtick, PowerShell's `@args`), or `xargs`/`parallel` anywhere in the unit, which
/// hand the command words from a pipe or a heredoc. `true` only when the literal is a flag and
/// no word of the command itself carries it: then it is not this command's flag, wherever else
/// in the unit it stands.
fn flag_of_another_command(seg: &Segment, literal: &str) -> bool {
    let flag = literal.trim();
    if seg.tool || flag.len() < 2 || !flag.starts_with('-') || flag.contains(char::is_whitespace) {
        return false;
    }
    let words: &[String] = match &seg.masked {
        Some(m) => &m.head,
        None => &seg.words,
    };
    let expanded = seg.words.iter().any(|w| w.contains('$') || w.contains('`') || w.starts_with('@'));
    let handed_over = ["xargs", "parallel"].iter().any(|carrier| literal_at_boundary(&seg.unit, carrier));
    if expanded || handed_over || words.is_empty() {
        return false;
    }
    !words.iter().filter(|w| !w.contains(char::is_whitespace)).any(|w| literal_at_boundary(w, flag))
}

/// Whether a forbidden `literal` is in `seg`'s unit (see this module's doc
/// comment, "THE UNIT").
pub fn literal_in(seg: &Segment, literal: &str) -> bool {
    literal_site(seg, literal).is_some()
}

/// Whether an inner `requires` trigger occurs in `unit`, on token
/// boundaries. A trigger ending in ONE `*` is a prefix: its stem must start
/// on a boundary, and anything may follow it (`/thor*` finds `/thor-probe`
/// and `/thor2`). A stem that starts with `/` is a slash-command family: its `/` must
/// start a word (`slash_starts_a_word`), so `build/thorough` and `/srv/thor-x` do not match.
/// A `/` literal without the `*` keeps the plain boundary rule.
pub fn trigger_in(unit: &str, when: &str) -> bool {
    let when = when.trim();
    match star_stem(when) {
        Some(stem) => prefix_at_boundary(unit, stem),
        None => !when.is_empty() && literal_at_boundary(unit, when),
    }
}

/// The stem of a trigger that ends in exactly one `*`.
pub fn star_stem(when: &str) -> Option<&str> {
    let stem = when.strip_suffix('*')?;
    (!stem.is_empty() && !stem.ends_with('*')).then_some(stem)
}

/// Whether a `/` that follows `before` starts a word: after whitespace, a quote, `(`, `=`, or a
/// command separator (`;`, `&`, `|`). A `/` after a word character is a path part.
fn slash_starts_a_word(before: char) -> bool {
    before.is_whitespace() || matches!(before, '"' | '\'' | '`' | '(' | '=' | ';' | '&' | '|')
}

fn prefix_at_boundary(text: &str, stem: &str) -> bool {
    let Some(first) = stem.chars().next() else { return false };
    let mut from = 0;
    let folded = fold_case_for(stem).then(|| (text.to_ascii_lowercase(), stem.to_ascii_lowercase()));
    let (hay, needle): (&str, &str) = match &folded {
        Some((h, n)) => (h, n),
        None => (text, stem),
    };
    while let Some(off) = hay.get(from..).and_then(|t| t.find(needle)) {
        let at = from + off;
        let before = text[..at].chars().next_back();
        let starts_here = if first == '/' { before.is_none_or(slash_starts_a_word) } else { !is_word_char(first) || before.is_none_or(is_boundary_char) };
        if starts_here {
            return true;
        }
        from = at + first.len_utf8();
    }
    false
}

/// Whether an inner `requires` trigger occurs in `seg`: in its unit, its
/// joined words or its joined head (the same three places `literal_in` reads,
/// so quoting a word never hides a trigger either).
pub fn trigger_in_segment(seg: &Segment, when: &str) -> bool {
    if trigger_in(&seg.unit, when) {
        return true;
    }
    let short = collapsed(when);
    trigger_in(&seg.unit_words, &short) || trigger_in(&seg.head_text(), &short)
}
