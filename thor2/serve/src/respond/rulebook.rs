//! The rulebook: a rule, where it sits beside the store, parsing it, and the text a rule reads.

use super::*;

/// One response rule, parsed from the rulebook JSON.
#[derive(Debug, Clone)]
pub struct Rule {
    pub id: String,
    pub all_of: Vec<String>,
    pub any_of: Vec<String>,
    /// If ANY of these is present the rule does NOT fire - the false-positive
    /// escape (e.g. "false positive", "als voorbeeld", "any_of" so the rule's
    /// own definition text never trips it).
    pub none_of: Vec<String>,
    /// Length floor in characters. 0 = no floor. The TLDR rule uses 600 so a
    /// short status line carrying one technical word is never blocked.
    pub min_chars: usize,
    pub reminder: String,
}

/// The rulebook next to the store, so the Stop hook needs no path argument.
/// Never a CWD-relative name: a project directory could plant one and inject
/// reminders. `db` is the store path; the rulebook sits beside it.
pub fn default_rulebook_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "guard-response-rulebook.json")
}

/// Read a JSON array field as a list of strings, dropping any non-string
/// entries silently (same fail-soft stance as everything else in this
/// parser). Shared by every rule shape this file parses (`Rule` and
/// `OptInRule` in `opt_in.rs`) so the field-reading logic exists exactly once.
pub(crate) fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// A rulebook entry the loader left out, and why. The guard never fails because of a bad entry,
/// so this is the only place the entry's owner can learn that it is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedRule {
    /// The entry's `id`, or `(no id)` when it has none.
    pub id: String,
    /// Why it is ignored, as a plain phrase that follows "because".
    pub reason: &'static str,
}

/// The reason of an entry with no `reminder` text.
pub const DROPPED_NO_REMINDER: &str = "it has no reminder text";
/// The reason of a capture entry whose `tier` is missing or is not `block` or `warn`.
pub const DROPPED_BAD_TIER: &str = "its tier is missing or is neither block nor warn";

/// The `id` of a rulebook entry, for a message about it.
pub(crate) fn entry_id(entry: &Value) -> String {
    entry.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).unwrap_or("(no id)").to_string()
}

/// Parse one rulebook entry into a `Rule`, or say why it is left out: `reminder` is the one field
/// every rule must carry, and it must be a string. `OptInRule` builds its base `Rule` through here
/// too, so the two never read an entry differently.
pub(crate) fn parse_one_rule(r: &Value) -> Result<Rule, DroppedRule> {
    let Some(reminder) = r.get("reminder").and_then(|v| v.as_str()) else {
        return Err(DroppedRule { id: entry_id(r), reason: DROPPED_NO_REMINDER });
    };
    Ok(Rule {
        id: r.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        all_of: str_list(r, "all_of"),
        any_of: str_list(r, "any_of"),
        none_of: str_list(r, "none_of"),
        min_chars: min_chars_of(r),
        reminder: reminder.to_string(),
    })
}

/// The `min_chars` floor of a rulebook entry: 0 when absent, the largest value when it does not
/// fit. Shared with the capture fallback rulebook.
pub(crate) fn min_chars_of(entry: &Value) -> usize {
    entry.get("min_chars").and_then(Value::as_u64).unwrap_or(0).try_into().unwrap_or(usize::MAX)
}

/// Parse the rulebook. Any malformed JSON yields no rules (fail-open): a broken
/// rulebook silences the guard, never errors.
pub fn parse_rules(text: &str) -> Vec<Rule> {
    parse_rules_checked(text).0
}

/// `parse_rules` that also returns the entries it left out, with the reason.
pub fn parse_rules_checked(text: &str) -> (Vec<Rule>, Vec<DroppedRule>) {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(text) else {
        return (vec![], vec![]);
    };
    let mut rules = Vec::new();
    let mut dropped = Vec::new();
    for entry in &arr {
        match parse_one_rule(entry) {
            Ok(rule) => rules.push(rule),
            Err(why) => dropped.push(why),
        }
    }
    (rules, dropped)
}

/// Normalise the assistant's message into one lowercase haystack: collapse
/// intra-line whitespace to a single space so multi-word terms ("git commit")
/// match regardless of extra spaces, but keep newlines so a term cannot span
/// two unrelated lines. Same shape as 1.0's `tool_input_text`.
pub fn haystack(message: &str) -> String {
    message
        .to_lowercase()
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}
