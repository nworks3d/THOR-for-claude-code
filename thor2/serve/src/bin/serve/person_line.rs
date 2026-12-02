use super::*;

/// `serve::person_line` applied to a block, once, as `systemMessage`: at STOP
/// (the turn that will not end) and at PRE-TOOL-USE (an action that was
/// refused), in the language recorded with `install --set-language` (English
/// when none is set). Anything else is returned unchanged.
pub(crate) fn with_line_for_the_person(event: &str, out: Option<HookOutput>, language: Option<&str>) -> Option<HookOutput> {
    if event != "Stop" && event != "PreToolUse" {
        return out;
    }
    match out {
        Some(HookOutput::Decision(mut verdict)) => {
            let is_block = verdict.get("decision").and_then(Value::as_str) == Some("block");
            if is_block && verdict.get("systemMessage").is_none() {
                let reason = verdict.get("reason").and_then(Value::as_str).unwrap_or("");
                let line = serve::person_line::line(serve::person_line::classify(event, reason), language);
                verdict["systemMessage"] = Value::String(line.to_string());
            }
            Some(HookOutput::Decision(verdict))
        }
        other => other,
    }
}
