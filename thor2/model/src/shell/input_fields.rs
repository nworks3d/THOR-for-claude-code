use super::*;

/// The reserved `requires` answer that a real absolute path in the call
/// satisfies - a Windows drive path (`C:\x`, `C:/x`), a UNC path (`\\host\x`)
/// or a Unix path of two or more parts (`/tmp/x`) - so a rule can ask "name the
/// folder by its full path" without naming any one folder. See
/// `names_absolute_path`; AGENTS.md documents it for the owner.
pub const ABSOLUTE_PATH_ANSWER: &str = "<absolute-path>";

/// A `key=value` literal that addresses ONE top-level input field of a tool
/// call (`model=fable`), split into its key and value. The key is a plain
/// name (letters, digits, `_`, `.`, `-`, not starting with `-`, so a flag like
/// `--model=x` is not one) and the value is non-empty without whitespace -
/// the shape of the tokens `guard_verdict` adds to a tool call's content.
pub fn field_token(text: &str) -> Option<(&str, &str)> {
    let (key, value) = text.split_once('=')?;
    let key_ok = !key.is_empty()
        && !key.starts_with('-')
        && key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'));
    let value_ok = !value.is_empty() && !value.chars().any(char::is_whitespace);
    (key_ok && value_ok).then_some((key, value))
}

/// The reserved value of a field condition on a tool anchor: `SendMessage to=<helper>`
/// reaches a call of the tool only when the field `to` holds the id of a helper
/// agent this session started. See `helper_condition`.
pub const HELPER_ANSWER: &str = "<helper>";

/// A Command anchor that names a tool and carries ONE field condition
/// (`SendMessage to=<helper>`), split into the tool and the field. `None` for
/// every other anchor, a malformed condition included (`check_helper_condition`
/// says why that one is refused).
pub fn helper_condition(anchor: &str) -> Option<(&str, &str)> {
    let mut words = anchor.split_whitespace();
    let (tool, condition) = (words.next()?, words.next()?);
    if words.next().is_some() || !names_a_tool(tool) {
        return None;
    }
    let (field, value) = field_token(condition)?;
    (value == HELPER_ANSWER).then_some((tool, field))
}

/// The write-time judgement of a Command anchor: `Ok` for an anchor that is not
/// shaped like a field condition, and for a well-formed one; a plain reason for
/// a tool name followed by a `field=value` that is not exactly
/// `<field>=<helper>`. `has_check` is whether the item carries a check: a check
/// refuses on every call the anchor reaches, and a condition would be ignored
/// there, so the two never go together.
pub fn check_helper_condition(anchor: &str, has_check: bool) -> Result<(), String> {
    let words: Vec<&str> = anchor.split_whitespace().collect();
    let attempt = words.len() >= 2 && names_a_tool(words[0]) && words[1..].iter().any(|w| w.contains('='));
    if !attempt {
        return Ok(());
    }
    if helper_condition(anchor).is_none() {
        return Err(format!(
            "the anchor '{}' names a tool with a field condition, but the only condition there is is `<tool> <field>=<helper>` (one field, the value {HELPER_ANSWER}), for example `SendMessage to={HELPER_ANSWER}`",
            anchor.trim()
        ));
    }
    if has_check {
        return Err(format!(
            "the anchor '{}' carries a field condition, but this item has a check, and a check refuses on every call of the tool whatever the condition says",
            anchor.trim()
        ));
    }
    Ok(())
}

/// What one top-level input field of a tool call holds, for a `requires`
/// exemption (`exempt_call`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputField {
    /// The values it gives: a string is one, an array of strings is its
    /// elements, null is none.
    Values(Vec<String>),
    /// An object, a nested array, a number or a boolean: never exempt.
    Unreadable,
}

/// Every top-level input field of a tool call with what it holds.
pub fn input_fields(input: &serde_json::Value) -> Vec<(String, InputField)> {
    use serde_json::Value;
    let Value::Object(map) = input else { return Vec::new() };
    map.iter()
        .map(|(key, value)| {
            let field = match value {
                Value::Null => InputField::Values(Vec::new()),
                Value::String(s) => InputField::Values(vec![s.clone()]),
                Value::Array(items) => {
                    let strings: Vec<String> = items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
                    if strings.len() == items.len() { InputField::Values(strings) } else { InputField::Unreadable }
                }
                _ => InputField::Unreadable,
            };
            (key.clone(), field)
        })
        .collect()
}

/// One `field=value` token of a requires exemption: the field and the value,
/// which may be empty (`draftId=` means the field must be absent or empty).
pub fn exempt_token(token: &str) -> Option<(&str, &str)> {
    let (field, value) = token.split_once('=')?;
    let field = field.trim();
    let name_ok = !field.is_empty()
        && !field.starts_with('-')
        && field.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'));
    name_ok.then_some((field, value.trim()))
}

/// Whether a TOOL call is exempt from a `requires` rule by its `exempt` list
/// of `field=value` tokens. A shell command never is. The call is exempt when
/// (a) every value it gives for every field the list names is one of that
/// field's listed values (a field listed only with an empty value must be
/// absent or empty), and (b) at least one field with a non-empty listed value
/// holds at least one value. Values compare trimmed, without regard to case,
/// whole value only. A field the list does not name is ignored.
pub fn exempt_call(segment: &Segment, exempt: &[String]) -> bool {
    if !segment.tool || exempt.is_empty() {
        return false;
    }
    let mut listed: Vec<(&str, Vec<String>)> = Vec::new();
    for token in exempt {
        let Some((field, value)) = exempt_token(token) else { return false };
        let at = match listed.iter().position(|(f, _)| *f == field) {
            Some(at) => at,
            None => {
                listed.push((field, Vec::new()));
                listed.len() - 1
            }
        };
        if !value.is_empty() {
            listed[at].1.push(value.to_lowercase());
        }
    }
    let mut some_present = false;
    for (field, allowed) in &listed {
        let held = segment.input.iter().find(|(f, _)| f == field).map(|(_, v)| v);
        let values: Vec<String> = match held {
            None => Vec::new(),
            Some(InputField::Unreadable) => return false,
            Some(InputField::Values(v)) => v.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
        };
        if values.iter().any(|v| !allowed.contains(v)) {
            return false;
        }
        if !allowed.is_empty() && !values.is_empty() {
            some_present = true;
        }
    }
    some_present
}

/// A required answer in the form a trial writes into its clean call: the
/// answer itself, or for `ABSOLUTE_PATH_ANSWER` a path that satisfies it.
pub fn sample_answer(answer: &str) -> &str {
    if answer == ABSOLUTE_PATH_ANSWER { "C:/thor-trial/work" } else { answer }
}

/// Whether `text` holds a real absolute path (see `ABSOLUTE_PATH_ANSWER`). A
/// path starts a word: after the start, whitespace, a quote or an opening or
/// separating mark - so the `//host/x` of a URL, `and/or/x` and `3/4/5` are not
/// paths. A lone `/tmp` or `cmd /c` is a word, not a path.
pub fn names_absolute_path(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let starts_word = |k: usize| {
        k.checked_sub(1).and_then(|p| chars.get(p)).is_none_or(|p| p.is_whitespace() || matches!(p, '"' | '\'' | '`' | '(' | '[' | '{' | '=' | ',' | ';'))
    };
    let at = |k: usize| chars.get(k).copied();
    (0..chars.len()).any(|k| {
        let c = chars[k];
        if c.is_ascii_alphabetic() && at(k + 1) == Some(':') && matches!(at(k + 2), Some('\\' | '/')) {
            return starts_word(k) && at(k + 3).is_some_and(|n| !n.is_whitespace() && !matches!(n, '"' | '\''));
        }
        if c == '\\' && at(k + 1) == Some('\\') {
            return starts_word(k) && at(k + 2).is_some_and(char::is_alphanumeric);
        }
        if c == '/' && starts_word(k) && at(k + 1).is_some_and(|n| n.is_alphanumeric() || matches!(n, '.' | '_' | '~')) {
            let token: String = chars[k + 1..].iter().take_while(|x| !x.is_whitespace() && !matches!(x, '"' | '\'' | '`' | ')' | ']' | '}' | ',' | ';')).collect();
            return token.split_once('/').is_some_and(|(_, rest)| rest.chars().next().is_some_and(char::is_alphanumeric));
        }
        false
    })
}

/// `text` with every hyphen that stands between two letters taken out
/// (`sub-agents` is `subagents`), the form a plain required word is also
/// looked for in. A hyphen next to a space, a digit or the start (a flag, a
/// range) stays.
pub fn without_word_hyphens(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .enumerate()
        .filter(|&(k, &c)| {
            !(c == '-'
                && k > 0
                && chars[k - 1].is_alphabetic()
                && chars.get(k + 1).is_some_and(|n| n.is_alphabetic()))
        })
        .map(|(_, &c)| c)
        .collect()
}
