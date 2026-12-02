use super::*;

/// How many bytes of unit text reading one call may build for all its
/// segments together: sixteen times the call, plus 64 KiB.
pub(crate) fn unit_budget(len: usize) -> usize {
    len.saturating_mul(16).saturating_add(64 * 1024)
}

/// Every simple command `command` runs, in order, nested ones included - and,
/// when the call could not be read in full, the whole call read flat as one
/// more segment (see this module's doc comment, "WHERE READING STOPS").
pub fn segments(command: &str, dialect: Dialect) -> Vec<Segment> {
    let mut reading = Reading { out: Vec::new(), budget: unit_budget(command.len()), overflow: false };
    collect(command, dialect, 0, Place::default(), false, &mut reading);
    if reading.overflow {
        reading.out.push(flat_segment(command));
    }
    reading.out
}

/// The whole call read flat: every word of it, cut at whitespace and at every
/// shell separator, quotes taken out, whatever quoting or nesting it sits in.
/// Its unit is the whole call, and an anchor reaches it wherever its words
/// stand (`flat_rest`). Added only when the structure could not be read in
/// full, so a call too deep or too large to read is refused on what it holds
/// rather than let through on what could not be read.
pub(crate) fn flat_segment(command: &str) -> Segment {
    let is_cut = |c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '{' | '}' | '<' | '>' | '`');
    let words: Vec<String> = command
        .split(is_cut)
        .map(|w| w.chars().filter(|c| !matches!(c, '"' | '\'')).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect();
    let head: Vec<String> = words.iter().map(|w| base_lower(w)).collect();
    let unit_words = words.join(" ");
    Segment {
        words,
        head,
        program: String::new(),
        raw: command.to_string(),
        unit: command.to_string(),
        command_len: command.len(),
        unit_words,
        fields: String::new(),
        input: Vec::new(),
        dir: None,
        any_cd_dir: None,
        depth: 0,
        remote: false,
        redirects: Vec::new(),
        flat: true,
        tool: false,
        bounded: false,
        certain: false,
        masked: None,
    }
}

/// The one pseudo-segment of a tool call that carries no command (Agent,
/// Workflow, WebFetch, an MCP tool): the tool's own name is its head, and its
/// unit is the call's flattened input.
pub fn tool_segment(tool: &str, content: &str) -> Segment {
    tool_segment_with_fields(tool, content, "")
}

/// `tool_segment`, carrying the call's `key=value` field tokens (see `field_token`).
pub fn tool_segment_with_fields(tool: &str, content: &str, fields: &str) -> Segment {
    Segment {
        words: vec![tool.to_string()],
        head: vec![tool.to_string()],
        program: tool.to_lowercase(),
        raw: tool.to_string(),
        unit: content.to_string(),
        command_len: content.len(),
        unit_words: content.split_whitespace().collect::<Vec<_>>().join(" "),
        fields: fields.to_string(),
        input: Vec::new(),
        dir: None,
        any_cd_dir: None,
        depth: 0,
        remote: false,
        redirects: Vec::new(),
        flat: false,
        tool: true,
        bounded: false,
        certain: false,
        masked: None,
    }
}
