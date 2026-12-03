//! The memory footer format: a trailing one-line `[memory/<type> | tags: ... |
//! anchors: ... | project: ...]` that older notes carry in their body.
//!
//! The event store needs the format in one place: `append_mutate_checked`
//! calls `carry_over` so that a content-only revise does not drop the
//! previous head's footer (type, tags, fires-when, anchors). `strip`,
//! `anchors` and `fact_type` are readers that only tests use. Nothing here
//! writes a footer; items keep their metadata in typed fields.

#[cfg(test)]
use crate::repo::FactType;

/// Leading first-line markers that convention already uses in hand-written
/// bodies. Case-sensitive uppercase on purpose: prose ("the decision was...")
/// must not classify, a deliberate "DECISION:..." must. EN + NL.
#[cfg(test)]
const TYPE_MARKERS: &[(&str, FactType)] = &[
    ("GOTCHA", FactType::Gotcha),
    ("DECISION", FactType::Decision),
    ("BESLISSING", FactType::Decision),
    ("BESLUIT", FactType::Decision),
    ("PREFERENCE", FactType::Preference),
    ("VOORKEUR", FactType::Preference),
    ("WERKVOORKEUR", FactType::Preference),
    ("WERKWIJZE-VOORKEUR", FactType::Preference),
    ("HARDE REGEL", FactType::Preference),
    ("REGEL:", FactType::Preference),
    ("AFSPRAAK", FactType::Preference),
];

/// Classify a fact body: the `[memory/<type> ...]` footer wins, else a leading
/// uppercase marker on the first non-empty line. None for chunks, notes, and
/// everything untyped.
#[cfg(test)]
pub fn fact_type(body: &str) -> Option<FactType> {
    // Footer: the LAST line that starts with '[' and carries "memory/<type>".
    for line in body.lines().rev() {
        let line = line.trim();
        if !line.starts_with('[') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[memory/") {
            let ty: String = rest.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '-').collect();
            return match ty.as_str() {
                "gotcha" => Some(FactType::Gotcha),
                "decision" => Some(FactType::Decision),
                "preference" => Some(FactType::Preference),
                _ => None, // a typed footer of another class (note, insight, ...) is authoritative
            };
        }
    }
    // Leading marker on the first non-empty line.
    let first = body.lines().find(|l| !l.trim().is_empty())?.trim_start();
    TYPE_MARKERS
        .iter()
        .find(|(marker, _)| first.starts_with(marker))
        .map(|(_, ty)| *ty)
}

/// Strip a trailing single-line `[...]` metadata footer (separated by a blank line, one bracketed line, nothing after).
#[cfg(test)]
pub fn strip(body: &str) -> &str {
    let trimmed = body.trim_end();
    if !trimmed.ends_with(']') {
        return body;
    }
    match trimmed.rfind("\n\n[") {
        Some(i) if !trimmed[i + 2..].contains('\n') => &body[..i],
        _ => body,
    }
}

/// The trailing footer LINE itself (`[memory/... | project: X]`), or None when
/// the body has none. The inverse of [`strip`], which returns the content.
pub fn extract(body: &str) -> Option<&str> {
    let trimmed = body.trim_end();
    if !trimmed.ends_with(']') {
        return None;
    }
    match trimmed.rfind("\n\n[") {
        Some(i) if !trimmed[i + 2..].contains('\n') => Some(trimmed[i + 2..].trim()),
        _ => None,
    }
}

/// Does this trailing bracketed line actually LOOK like one of THOR's footers?
/// `extract` accepts any single bracketed line after a blank line, which is the
/// right rule for finding a footer that is known to be there and the wrong one
/// for deciding whether the caller MEANT to supply one. A body ending in an
/// ordinary bracketed remark (a dated status line, a citation, a checkbox) must
/// not count as a footer, or `carry_over` would let it win and drop the real
/// footer: type, tags, fires-when words and anchors, gone without a sign.
fn looks_like_footer(line: &str) -> bool {
    line.starts_with("[memory/") || line.starts_with("[repo file")
}

/// A revised body with the PREVIOUS head's footer re-attached, when the caller
/// dropped it. Returns None when nothing needs doing (the new body already
/// carries a footer, or the old head had none).
///
/// The footer is not a separate field, it is the body's tail, so a revise with
/// a rewritten body would silently drop the fact's type, tags, fires-when
/// vocabulary and the guard's anchors. The fact would stay findable (recall
/// reads the content) but never fire at the moment of action again, so the
/// metadata is carried across a content edit.
///
/// Deliberately not "always overwrite": a new body that brings its own footer
/// wins, so retyping / re-anchoring a fact stays possible in one call.
pub fn carry_over(new_body: &str, prev_body: &str) -> Option<String> {
    if extract(new_body).is_some_and(looks_like_footer) {
        return None; // the caller supplied a real footer - theirs wins
    }
    let prev_footer = extract(prev_body).filter(|f| looks_like_footer(f))?;
    Some(format!("{}\n\n{}", new_body.trim_end(), prev_footer))
}

/// Parse the footer's `| anchors: <a1, a2> |` field: the exact file paths /
/// command strings the guard matches verbatim. Empty when absent.
#[cfg(test)]
pub fn anchors(body: &str) -> Vec<String> {
    let Some(idx) = body.find("| anchors: ") else { return Vec::new() };
    let rest = &body[idx + "| anchors: ".len()..];
    let Some(field) = rest.split(" |").next() else { return Vec::new() };
    field
        .trim()
        .trim_end_matches(']')
        .split(',')
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect()
}
