//! `SendMessage to=<helper>`: a note bound to a tool only when a field of the call
//! names a helper agent THIS session started (`model::shell::helper_condition`).
//!
//! The helpers a session started are the `"agentId":"<id>"` keys of its own
//! transcript. The transcript is read at most once per hook call, and only when
//! a candidate note actually carries such a condition, so every other call pays
//! nothing. Without a transcript, or when it cannot be read, no field names a
//! helper: the note stays silent rather than fire wrongly.

use model::shell::{input_fields, InputField};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

/// What a tool call says about who it is for, and where to look the helpers up.
#[derive(Debug, Clone, Default)]
pub struct HelperRecipient {
    transcript: Option<PathBuf>,
    fields: Vec<(String, InputField)>,
    /// A probe (doctor, a recorded verdict) has no real call: it stands for a call
    /// to a helper, so a note with the condition counts as a place of the tool.
    assumed: bool,
    ids: OnceLock<HashSet<String>>,
}

impl HelperRecipient {
    /// The call's own input fields.
    pub fn of_call(tool_input: &serde_json::Value) -> Self {
        HelperRecipient { fields: input_fields(tool_input), ..Default::default() }
    }

    /// A stand-in for a call to a helper, for a caller that has no real call.
    pub fn assumed() -> Self {
        HelperRecipient { assumed: true, ..Default::default() }
    }

    /// The transcript of the session this call belongs to.
    pub fn with_transcript(mut self, transcript: Option<PathBuf>) -> Self {
        self.transcript = transcript;
        self
    }

    /// Whether the top-level string field `field` of the call holds the id of a
    /// helper this session started.
    pub fn names_a_helper(&self, field: &str) -> bool {
        if self.assumed {
            return true;
        }
        let Some((_, InputField::Values(values))) = self.fields.iter().find(|(name, _)| name == field) else { return false };
        if values.is_empty() {
            return false;
        }
        let helpers = self.ids.get_or_init(|| self.transcript.as_deref().map(helpers_in_file).unwrap_or_default());
        values.iter().any(|v| helpers.contains(v.trim()))
    }
}

/// Every helper id the transcript at `path` holds; empty when it cannot be read.
fn helpers_in_file(path: &std::path::Path) -> HashSet<String> {
    std::fs::read(path).map(|bytes| helpers_in(&bytes)).unwrap_or_default()
}

/// Every `"agentId":"<id>"` in `bytes`. A raw scan, not a parse: inside a JSON
/// string every quote is escaped, so an unescaped `"agentId":"` is a real key.
pub fn helpers_in(bytes: &[u8]) -> HashSet<String> {
    const KEY: &[u8] = b"\"agentId\":\"";
    let mut found = HashSet::new();
    let mut at = 0;
    while let Some(offset) = bytes[at..].windows(KEY.len()).position(|w| w == KEY) {
        let start = at + offset + KEY.len();
        let len = bytes[start..].iter().position(|&b| b == b'"').unwrap_or(bytes.len() - start);
        if len > 0 {
            found.insert(String::from_utf8_lossy(&bytes[start..start + len]).into_owned());
        }
        at = start + len;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_every_agent_id_and_nothing_escaped() {
        let text = br#"{"a":1,"agentId":"a527cf075bca57a99"}
{"content":"quoted \"agentId\":\"fake\" text"}
{"toolUseResult":{"agentId":"b1"}}"#;
        let found = helpers_in(text);
        assert_eq!(found.len(), 2);
        assert!(found.contains("a527cf075bca57a99") && found.contains("b1"));
    }

    #[test]
    fn no_transcript_names_no_helper() {
        let call = HelperRecipient::of_call(&json!({"to": "a527cf075bca57a99"}));
        assert!(!call.names_a_helper("to"));
        let gone = HelperRecipient::of_call(&json!({"to": "a1"})).with_transcript(Some(PathBuf::from("Z:/no/such/file.jsonl")));
        assert!(!gone.names_a_helper("to"));
    }

    #[test]
    fn a_probe_stands_for_a_helper() {
        assert!(HelperRecipient::assumed().names_a_helper("to"));
    }
}
