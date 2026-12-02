pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn is_boundary_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, '"' | '\'' | ';' | '|' | '&' | '(' | ')' | '{' | '}' | '<' | '>' | '=' | ',' | ':' | '/' | '\\')
}

/// Whether the text right before a literal ends in an escaped whitespace -
/// `\n`, `\t`, `\r` (printf, `echo -e`) or PowerShell's `` `n ``, `` `t ``,
/// `` `r `` - which stands for the whitespace it writes: `printf
/// 'fix\n\nCo-Authored-By: C'` puts the trailer on a line of its own.
fn ends_in_escaped_space(before: &str) -> bool {
    let mut back = before.chars().rev();
    matches!((back.next(), back.next()), (Some('n' | 't' | 'r'), Some('\\' | '`')))
}

/// Whether the text right after a literal starts with PowerShell's escaped
/// whitespace (`` `n ``, `` `t ``, `` `r ``). The sh form (`\n`) needs no case of
/// its own: a backslash is a boundary.
fn starts_with_escaped_space(after: &str) -> bool {
    let mut fwd = after.chars();
    matches!((fwd.next(), fwd.next()), (Some('`'), Some('n' | 't' | 'r')))
}

/// A Windows-style switch: a slash and one or two letters or digits (`/it`,
/// `/f`, `/ru`). Longer ones (`/tmp`, `/etc/passwd`) name folders as readily
/// as flags and keep the plain boundary rule.
fn is_slash_flag(literal: &str) -> bool {
    literal.strip_prefix('/').is_some_and(|rest| (1..=2).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// A forbidden literal or a `requires` trigger of at least this many characters is matched
/// without regard to case (`--visibility PUBLIC` is `--visibility public`, `co-authored-by` is
/// `Co-Authored-By`); a shorter one (`-n` against `-N`) stays exact, since a short switch often
/// means a different thing in the other case.
pub const CASE_BLIND_MIN_CHARS: usize = 4;

/// Whether a literal is looked for without regard to case. A literal that holds a short switch
/// (a single dash and one to two letters: `git branch -D`, `tar -X`, `ssh -L`) stays exact,
/// because the case of such a switch changes what it does (`-D` forces, `-d` is the safe one).
pub fn fold_case_for(literal: &str) -> bool {
    literal.chars().count() >= CASE_BLIND_MIN_CHARS && !literal.split_whitespace().any(is_short_switch)
}

fn is_short_switch(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('-') else { return false };
    (1..=2).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_alphabetic())
}

/// The byte offset of the first occurrence of `literal` in `text`, with no regard to case when
/// the literal is `CASE_BLIND_MIN_CHARS` characters or longer (ASCII case only, so offsets stay
/// the same). No token boundaries: for a plain content search.
pub fn find_literal(text: &str, literal: &str) -> Option<usize> {
    if fold_case_for(literal) { text.to_ascii_lowercase().find(&literal.to_ascii_lowercase()) } else { text.find(literal) }
}

/// The byte offset of the first occurrence of `literal` in `text` that sits on
/// token boundaries (see this module's doc comment, "TOKEN BOUNDARIES"). An
/// escaped whitespace (`\n`, `` `n ``) next to the literal counts as the
/// whitespace it stands for. An empty literal is found at the start, as a
/// plain substring search finds it (the write gate never stores one).
pub fn find_at_boundary(text: &str, literal: &str) -> Option<usize> {
    find_exact_at_boundary(text, literal)
        .or_else(|| flag_value_spelling(literal).and_then(|alt| find_exact_at_boundary(text, &alt)))
        .or_else(|| find_in_flag_cluster(text, literal))
}

/// `--visibility public` and `--visibility=public` are the same flag: the other spelling of the
/// first long flag of a literal that names a value, or `None`. A value that starts with a dash is
/// another flag, not a value (two flags in a row stay as they are).
fn flag_value_spelling(literal: &str) -> Option<String> {
    let words: Vec<&str> = literal.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        if !w.starts_with("--") || w.len() < 3 {
            continue;
        }
        if let Some((name, value)) = w.split_once('=') {
            if name.len() > 2 && !value.is_empty() {
                let mut out: Vec<String> = words.iter().map(|w| w.to_string()).collect();
                out[i] = format!("{name} {value}");
                return Some(out.join(" "));
            }
            continue;
        }
        if let Some(next) = words.get(i + 1).filter(|n| !n.is_empty() && !n.starts_with('-')) {
            let mut out: Vec<String> = words[..i].iter().map(|w| w.to_string()).collect();
            out.push(format!("{w}={next}"));
            out.extend(words[i + 2..].iter().map(|w| w.to_string()));
            return Some(out.join(" "));
        }
    }
    None
}

/// A literal that is one single-letter short flag (`-D`, or a command ending in one) is also
/// found inside a cluster of letters after one dash (`-Df`, `-fD`): every flag of a cluster is
/// in force. Only a cluster of two or three letters that stands alone as a word counts - not
/// `-n5`, `--Df`, `-Dfoo.bar`, nor a longer single-dash word such as `-eval` or `-name`. (`-D=x` is
/// not a cluster, but the flag `-D` itself with a value: the plain literal match finds it.)
fn find_in_flag_cluster(text: &str, literal: &str) -> Option<usize> {
    let (prefix, flag) = match literal.rsplit_once(' ') {
        Some((p, f)) => (Some(p.trim_end()), f),
        None => (None, literal),
    };
    let letter = flag.strip_prefix('-').filter(|l| l.len() == 1 && l.chars().all(|c| c.is_ascii_alphabetic()))?;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let starts_word = bytes[i] == b'-'
            && text[..i].chars().next_back().is_none_or(|b| b.is_whitespace() || matches!(b, '"' | '\'' | ';' | '|' | '&' | '('));
        if !starts_word {
            i += 1;
            continue;
        }
        let run = text[i + 1..].bytes().take_while(u8::is_ascii_alphabetic).count();
        let end = i + 1 + run;
        let closes = text[end..].chars().next().is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | ')'));
        if (2..=3).contains(&run) && closes && text[i + 1..end].contains(letter) {
            let before_ok = match prefix {
                None => true,
                Some(p) => {
                    let head = text[..i].trim_end();
                    head.ends_with(p) && text[..head.len() - p.len()].chars().next_back().is_none_or(is_boundary_char)
                }
            };
            if before_ok {
                return Some(i);
            }
        }
        i = end.max(i + 1);
    }
    None
}

fn find_exact_at_boundary(text: &str, literal: &str) -> Option<usize> {
    let (Some(first), Some(last)) = (literal.chars().next(), literal.chars().next_back()) else {
        return Some(0);
    };
    let mut from = 0;
    let folded = fold_case_for(literal).then(|| (text.to_ascii_lowercase(), literal.to_ascii_lowercase()));
    let (hay, needle): (&str, &str) = match &folded {
        Some((h, n)) => (h, n),
        None => (text, literal),
    };
    while let Some(off) = hay.get(from..).and_then(|t| t.find(needle)) {
        let at = from + off;
        let before = text[..at].chars().next_back();
        let rest = &text[at + literal.len()..];
        let mut after = rest.chars();
        let left_ok = if is_slash_flag(literal) {
            // A short flag (`/it`, `/f`) is a flag only where a word starts:
            // right after `C:`, `/` or a letter it is a folder of a path.
            before.is_none_or(|b| !(is_word_char(b) || matches!(b, ':' | '/' | '\\' | '.')))
        } else {
            !is_word_char(first) || before.is_none_or(is_boundary_char) || ends_in_escaped_space(&text[..at])
        };
        let right_ok = !is_word_char(last)
            || starts_with_escaped_space(rest)
            || match after.next() {
                None => true,
                Some('.') => after.next().is_none_or(|c| !is_word_char(c)),
                Some(c) => is_boundary_char(c),
            };
        if left_ok && right_ok {
            return Some(at);
        }
        from = at + first.len_utf8();
    }
    None
}
