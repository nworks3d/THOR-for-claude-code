//! Rust source text without its comments, for the tests that count what the
//! code does and must not be satisfied by a comment that mentions it.

/// `source` with every `//` line comment and `/* */` block comment removed. A
/// comment marker inside a string or character literal is left alone, and the
/// line breaks stay, so a line number in the result is the line number in the file.
pub fn without_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match (c, next) {
            ('/', Some('/')) => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
            }
            ('/', Some('*')) => {
                let mut depth = 0;
                while at < chars.len() {
                    match (chars[at], chars.get(at + 1).copied()) {
                        ('/', Some('*')) => {
                            depth += 1;
                            at += 2;
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            at += 2;
                            if depth == 0 {
                                break;
                            }
                        }
                        ('\n', _) => {
                            out.push('\n');
                            at += 1;
                        }
                        _ => at += 1,
                    }
                }
            }
            ('"', _) => at = copy_string(&chars, at, &mut out),
            ('\'', _) => at = copy_char_literal(&chars, at, &mut out),
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    out
}

/// Copies the string literal that starts at `at` (a plain one, with escapes) and returns where it ends.
fn copy_string(chars: &[char], mut at: usize, out: &mut String) -> usize {
    out.push('"');
    at += 1;
    while at < chars.len() {
        let c = chars[at];
        out.push(c);
        at += 1;
        if c == '\\' && at < chars.len() {
            out.push(chars[at]);
            at += 1;
        } else if c == '"' {
            break;
        }
    }
    at
}

/// Copies a character literal such as `'"'` or `'\n'`; a lifetime (`'a`) is just a quote and a name.
fn copy_char_literal(chars: &[char], at: usize, out: &mut String) -> usize {
    let closes_at = if chars.get(at + 1) == Some(&'\\') { at + 3 } else { at + 2 };
    if chars.get(closes_at) == Some(&'\'') {
        out.extend(&chars[at..=closes_at]);
        closes_at + 1
    } else {
        out.push('\'');
        at + 1
    }
}
