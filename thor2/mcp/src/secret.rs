use super::*;

/// A write call's arguments exactly as they arrived, cloned before
/// `Parameters<T>` takes them - so the schema stays generated from `T`, and
/// the digest is of what the client really sent (the transcript's
/// tool_use input digests to the same value, measured). Must come before
/// `Parameters<T>` in a handler's arguments.
#[derive(Debug, Clone, Default)]
pub struct RawArgs(pub serde_json::Value);

/// The arguments of a writing call that the write gate reads itself, as part of the note
/// (`model::gate`, ground 27): there a value the note already held is left alone, so a note
/// that carries an old token can still be maintained, and `replace_from` may name a token to
/// take it out.
pub(crate) const SECRET_SCAN_OF_THE_GATE: [&str; 12] = [
    "text",
    "falsifier",
    "append",
    "replace_from",
    "replace_to",
    "key",
    "tags",
    "targets",
    "check_literal",
    "check_literals",
    "check_exempt",
    "check_path",
];

/// A REAL SECRET IN WHAT A CALL SAYS BESIDE THE NOTE. A reason
/// (`because`, `reason`), a disputed call (`legitimate_calls`, `accept_refusing`), a place and
/// every other argument is kept in the log for good, exactly like the note's own text, so
/// each of them is read for a token. `Some(refusal)` when one holds a real secret token; the
/// call then writes and queues nothing. The value is never said back.
pub(crate) fn secret_in_arguments(raw: &RawArgs) -> Option<String> {
    fn walk(name: &str, value: &serde_json::Value, hits: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => {
                for found in model::secrets::find(text) {
                    let hint = found.hint(text).map(|h| format!(" ({h})")).unwrap_or_default();
                    hits.push(format!("`{name}` holds a {}{hint}", found.shape));
                }
            }
            serde_json::Value::Array(values) => values.iter().for_each(|v| walk(name, v, hits)),
            serde_json::Value::Object(fields) => fields.values().for_each(|v| walk(name, v, hits)),
            _ => {}
        }
    }
    let mut hits: Vec<String> = Vec::new();
    for (name, value) in raw.0.as_object()? {
        if !SECRET_SCAN_OF_THE_GATE.contains(&name.as_str()) {
            walk(name, value, &mut hits);
        }
    }
    let first = hits.first()?;
    let more = if hits.len() > 1 { format!(" (and {} more)", hits.len() - 1) } else { String::new() };
    let _ = CALL_FAILED.try_with(|failed| failed.set(true));
    Some(format!(
        "REFUSED: this call looks like it carries a real secret: {first}{more}. Nothing was written. Say WHERE the secret lives (the file or the variable name), never its value; and if this value was real, rotate it now, because the log keeps every argument of a write and the daily backup copies it, so a stored secret can never be removed. This is refused with no override."
    ))
}

/// The first step of every writing tool: return the refusal at once when the call carries a
/// real secret (`secret_in_arguments`).
macro_rules! refuse_a_secret {
    ($raw:expr) => {
        if let Some(refused) = secret_in_arguments(&$raw) {
            return refused;
        }
    };
}

impl<'a, S> FromContextPart<ToolCallContext<'a, S>> for RawArgs {
    fn from_context_part(context: &mut ToolCallContext<'a, S>) -> Result<Self, rmcp::ErrorData> {
        Ok(RawArgs(serde_json::Value::Object(context.arguments.clone().unwrap_or_default())))
    }
}
