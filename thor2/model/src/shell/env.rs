use super::*;

/// The environment variables the segments before segment `before` set for
/// every later one: `NAME=value` alone, `export NAME=value`, PowerShell's
/// `$name = value` and `$env:NAME = value`. Only a segment that certainly
/// ran in the top-level shell counts (`Segment::certain`, depth 0, not over
/// `ssh`); the last assignment of a name wins, and an operator assignment
/// (`$x += ...`) leaves the name unknown. `NAME=value command` sets the name
/// for that command only and is not here.
pub fn env_before(segments: &[Segment], before: usize) -> HashMap<String, String> {
    let mut env = HashMap::new();
    for seg in segments.iter().take(before) {
        if !seg.certain || seg.depth != 0 || seg.remote || seg.flat || seg.tool {
            continue;
        }
        let words = &seg.words;
        let Some(first) = words.first() else { continue };
        if let Some(rest) = first.strip_prefix('$') {
            // PowerShell: `$name=value`, `$env:NAME=value`, `$name = value`.
            let spaced = words.get(1).map(String::as_str) == Some("=");
            let (name, value) = match rest.find('=') {
                Some(eq) if is_ps_assignment(first) => (&rest[..eq], words_join(&rest[eq + 1..], &words[1..])),
                None if spaced => (rest, words[2..].join(" ")),
                _ => continue,
            };
            let plain = name.trim_end_matches(['+', '-', '*', '/', '%']);
            let key = strip_env_prefix(plain).to_string();
            if plain.len() == name.len() {
                env.insert(key, value);
            } else {
                env.remove(&key);
            }
            continue;
        }
        let program = base_lower(first);
        let exports = program == "export" || program == "readonly";
        if !exports && !words.iter().all(|w| is_assignment(w)) {
            continue;
        }
        for w in words.iter().filter(|w| is_assignment(w)) {
            if let Some((name, value)) = w.split_once('=') {
                env.insert(name.to_string(), value.to_string());
            }
        }
    }
    env
}

/// `rest` (the text after the `=` of a first word) followed by `more` words.
fn words_join(rest: &str, more: &[String]) -> String {
    std::iter::once(rest).chain(more.iter().map(String::as_str)).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `name` without a leading PowerShell `env:` (any case).
fn strip_env_prefix(name: &str) -> &str {
    match name.get(..4) {
        Some(head) if head.eq_ignore_ascii_case("env:") => &name[4..],
        _ => name,
    }
}

/// `text` with every `$name`, `${name}` and `$env:name` that `vars` holds
/// replaced by its value. A name `vars` does not hold stays as typed, so a
/// text that still holds a `$` afterwards is one no reader resolves.
pub fn expand_vars(text: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, used) = if let Some(braced) = after.strip_prefix('{') {
            match braced.find('}') {
                Some(end) => (&braced[..end], end + 2),
                None => ("", 0),
            }
        } else {
            let skip = if after.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("env:")) { 4 } else { 0 };
            let len = after[skip..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len() - skip);
            (&after[skip..skip + len], skip + len)
        };
        match vars.get(name).filter(|_| !name.is_empty()) {
            Some(value) => {
                out.push_str(value);
                rest = &after[used..];
            }
            None => {
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
