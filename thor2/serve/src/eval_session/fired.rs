use super::*;

/// The place a pinned standing rule is logged at when a session starts.
pub(crate) const SESSION_START_PLACE: &str = "session start";

/// The longest stretch of the owner's prompt a "(prompt) word" place carries.
pub const PROMPT_EXCERPT_CHARS: usize = 80;

/// A firing from a typed prompt is logged as "(prompt) word" only: the log
/// keeps none of the owner's text, and neither does any record built from it
/// (the start record and its frozen places included). After a context summary
/// the session then cannot tell whether the item belonged there. So, at
/// RENDER time only, a short excerpt of the prompt around the matched word is
/// read from the real-call record's replies (`corpus::ReplyRow::prompt`,
/// already passed through `deliver::redact_secrets` and pruned after 30 days)
/// of the same session. A place with no such prompt left on record shows
/// nothing extra.
pub fn prompt_excerpt_for_place(replies: &[crate::corpus::ReplyRow], session: &str, place: &str) -> Option<String> {
    let words = place.strip_prefix("(prompt) ")?;
    let session: String = session.chars().take(8).collect();
    replies.iter().rev().filter(|r| r.s == session).find_map(|r| {
        words.split(',').map(str::trim).filter(|w| !w.is_empty()).find_map(|w| prompt_excerpt(&r.prompt, w))
    })
}

/// Fill the never-stored `Firings::excerpts` of `start` for display.
pub fn fill_prompt_excerpts(store: &EventStore, start: &mut EvaluationStart) {
    let Some(db) = store.path() else { return };
    if !start.frozen.fired.values().any(|f| f.triggers.iter().any(|t| t.starts_with("(prompt) "))) {
        return;
    }
    let replies = crate::corpus::load_replies(&db, crate::time::now_unix());
    let session = start.frozen.session.clone();
    for firings in start.frozen.fired.values_mut() {
        // An item served in another session reads from THAT session's prompts.
        let sessions = firings.sessions.clone();
        firings.excerpts = firings
            .triggers
            .iter()
            .enumerate()
            .map(|(i, t)| prompt_excerpt_for_place(&replies, sessions.get(i).unwrap_or(&session), t))
            .collect();
    }
}

/// At most `PROMPT_EXCERPT_CHARS` characters of `prompt` around the first
/// (case-blind) `word`, on one line, with "..." where it was cut.
pub(crate) fn prompt_excerpt(prompt: &str, word: &str) -> Option<String> {
    let flat: Vec<char> = prompt.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let lower: Vec<char> = flat.iter().map(|c| c.to_ascii_lowercase()).collect();
    let needle: Vec<char> = word.chars().map(|c| c.to_ascii_lowercase()).collect();
    if needle.is_empty() || needle.len() > lower.len() {
        return None;
    }
    let at = (0..=lower.len() - needle.len()).find(|&i| lower[i..i + needle.len()] == needle[..])?;
    let room = PROMPT_EXCERPT_CHARS.saturating_sub(needle.len());
    let start = at.saturating_sub(room / 2);
    let end = (start + PROMPT_EXCERPT_CHARS).min(flat.len());
    let start = end.saturating_sub(PROMPT_EXCERPT_CHARS).min(start);
    let body: String = flat[start..end].iter().collect();
    Some(format!("{}{}{}", if start > 0 { "..." } else { "" }, body, if end < flat.len() { "..." } else { "" }))
}

/// Whether a recorded place reads as the NAME OF A TOOL (`Agent`, `Artifact`,
/// `mcp__thor__remember`): one word with no path or option marks, starting with
/// a capital letter or `mcp__`. A bare lower-case command word is not one.
pub(crate) fn looks_like_a_tool_name(place: &str) -> bool {
    let word = !place.is_empty() && place.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == ':');
    word && (place.starts_with("mcp__") || place.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
}

/// An excerpt of a call as it is shown: one line, secrets blanked, at most 120 characters.
pub(crate) fn call_excerpt(raw: &str) -> String {
    let one_line = crate::inventory::redact(&raw.split_whitespace().collect::<Vec<_>>().join(" "));
    match one_line.chars().count() > 120 {
        true => format!("{}...", one_line.chars().take(120).collect::<String>()),
        false => one_line,
    }
}

/// The line under one judgement item: how often it fired in this session and
/// where, newest place first - at most `per_item` places.
pub fn fired_line(fired: Option<&model::store::Firings>, per_item: usize) -> String {
    match fired {
        Some(f) if f.elsewhere => {
            let when = f.last_date.as_deref().map(|d| format!(", last on {d}")).unwrap_or_default();
            let places = f
                .triggers
                .iter()
                .enumerate()
                .take(per_item)
                .map(|(i, t)| match f.excerpts.get(i).and_then(|e| e.as_deref()) {
                    Some(excerpt) => format!("'{t}' - \"{}\"", crate::inventory::redact(excerpt)),
                    None => format!("'{t}'"),
                })
                .collect::<Vec<_>>()
                .join(" | ");
            let shown = || f.triggers.iter().take(per_item);
            let advice = if shown().any(|t| t == SESSION_START_PLACE) {
                // A pinned standing rule is served at every session start: no
                // other session is needed to judge whether it belongs there.
                "That place is the session start: it was shown as a standing rule at the start of that session. The question is \
                 whether it still belongs at EVERY session start - judge that from its own text and the owner's rules, no other \
                 session is needed; mark it as noise if it should not be pinned"
                    .to_string()
            } else if let Some(words) = shown().find_map(|t| t.strip_prefix("(prompt) ")) {
                let excerpt = match f.excerpts.iter().take(per_item).flatten().next() {
                    Some(_) => "the owner's prompt around them is quoted above",
                    None => "the prompt itself is no longer on record",
                };
                format!(
                    "That place is a typed prompt of the owner: the words '{words}' of it reached this item ({excerpt}). Judge \
                     whether it belonged to a prompt about that; if that is not enough to judge it, skip it with the not-judgeable tag"
                )
            } else if let Some((at, tool)) = shown().enumerate().find(|(_, t)| looks_like_a_tool_name(t)) {
                // A tool call with no command and no file (an Agent or MCP
                // call) fired it by the tool's name: that name and the date are
                // all the serving record holds, plus an excerpt when it has one.
                let excerpt = f
                    .excerpts
                    .get(at)
                    .and_then(|e| e.as_deref())
                    .map(|e| format!(" and an excerpt of the call: \"{}\"", call_excerpt(e)))
                    .unwrap_or_else(|| ", and no excerpt of the call".to_string());
                format!(
                    "That place is a call of the tool '{tool}' that carried no command and no file: the serving record holds \
                     the tool's name{excerpt}, and the date above. Judge whether this item belongs at a call of that tool from \
                     its own text; if that is not enough to judge it, skip it with the not-judgeable tag"
                )
            } else if shown().any(|t| t == model::store::FIRED_WITHOUT_TRIGGER) {
                "That firing was recorded by an older build with no place at all: the record holds only the date above, neither \
                 a command, a file nor the tool's name. If that is not enough to judge it, skip it with the not-judgeable tag"
                    .to_string()
            } else {
                "If this place is not enough to judge it, skip it with the not-judgeable tag".to_string()
            };
            format!(
                "\n       fired only in another session of this project: {} time(s){when}; last at: {places}. {advice}",
                f.count
            )
        }
        Some(f) if !f.triggers.is_empty() => {
            let places = f
                .triggers
                .iter()
                .enumerate()
                .take(per_item)
                .map(|(i, t)| match f.excerpts.get(i).and_then(|e| e.as_deref()) {
                    Some(excerpt) => format!("'{t}' - \"{}\"", crate::inventory::redact(excerpt)),
                    None => format!("'{t}'"),
                })
                .collect::<Vec<_>>()
                .join(" | ");
            format!("\n       fired here {} time(s); last at: {places}", f.count)
        }
        Some(f) => format!("\n       fired here {} time(s)", f.count),
        None => "\n       where it fired was not recorded".to_string(),
    }
}

/// The compact line under one judgement item: how often it fired and the last
/// place, cut to 40 characters. Said the same way for a firing here and in
/// another session; what to do about an unclear place is said once for the list.
pub(crate) fn compact_fired_line(fired: Option<&model::store::Firings>) -> String {
    let place = |f: &model::store::Firings| match f.triggers.first() {
        Some(t) if t.chars().count() > 40 => format!(", last at '{}...'", t.chars().take(40).collect::<String>()),
        Some(t) => format!(", last at '{t}'"),
        None => String::new(),
    };
    match fired {
        Some(f) if f.elsewhere => format!(" - fired in another session {} time(s){}", f.count, place(f)),
        Some(f) => format!(" - fired here {} time(s){}", f.count, place(f)),
        None => " - where it fired was not recorded".to_string(),
    }
}

pub(crate) fn quoted(ids: &[String]) -> String {
    ids.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ")
}
