use super::*;

// --------------------------------------------------------- payload reading

/// The text this call CARRIES, read from the payload's own tool-specific
/// shape - never a guessed or unified field name. `Write`'s own input
/// carries it as `content`; `Edit`'s carries the replacement half of the
/// edit as `new_string`. Any other tool name, or a payload missing the
/// field or carrying a non-string value there, yields `None` - never a
/// guess, never a panic.
///
/// THIS IS NOT THE FILE'S CONTENT AFTER THE CALL, and the distinction is
/// load-bearing. For the three arms that ask whether a forbidden literal
/// APPEARS, the carried fragment is exactly the right thing to search:
/// anything this call inserts is in it, and nothing else can be. For the
/// one arm that asks whether a required literal REMAINS, it is the wrong
/// thing entirely - see [`content_after_write`], which exists because this
/// function does not answer both.
pub fn proposed_content<'a>(tool_name: &str, tool_input: Option<&'a Value>) -> Option<std::borrow::Cow<'a, str>> {
    let field = match tool_name {
        "Write" => "content",
        "Edit" => "new_string",
        // A `MultiEdit` carries several replacement fragments: all of them,
        // one per line, so a literal in any one is found.
        "MultiEdit" => {
            let news: Vec<&str> = multi_edit_pairs(tool_input?)?.into_iter().map(|(_, new, _)| new).collect();
            return Some(std::borrow::Cow::Owned(news.join("\n")));
        }
        _ => return None,
    };
    tool_input?.get(field)?.as_str().map(std::borrow::Cow::Borrowed)
}

/// What the file will actually HOLD after this call, as opposed to the
/// fragment the call carries ([`proposed_content`]).
///
/// Why: caught in the act. The "must
/// remain" arm below was fed `proposed_content`, so on an `Edit` it asked
/// whether the REPLACEMENT FRAGMENT contained the guarded literal. A
/// two-word correction to a comment in a guarded file was refused, because
/// a two-word fragment does not contain the guarded literal and never
/// could. Every small edit to every guarded file was refused the same way,
/// and the only ways out were to rewrite the whole file or to stop using
/// the guard. A guard that makes ordinary editing impossible is a guard
/// someone switches off, which costs more than the defect it prevents.
///
/// A `Write` carries the whole file, so its own `content` already is the
/// answer. An `Edit` is resolved against the file on disk, applying the
/// same replacement the tool would. Any failure - a tool this has no notion
/// of, a missing or non-string field, no root to resolve against, an
/// unreadable file, an `old_string` that is not in it - yields `None`, and
/// the caller then declines to decide rather than deciding wrongly. That is
/// the same "any error, anywhere, is silence" stance the rest of this
/// module takes: a guard that cannot see what would remain must not claim
/// something is about to disappear.
pub fn content_after_write(
    tool_name: &str,
    tool_input: Option<&Value>,
    root: Option<&Path>,
    file_path: &str,
) -> Option<String> {
    let input = tool_input?;
    match tool_name {
        "Write" => Some(input.get("content")?.as_str()?.to_string()),
        "Edit" => {
            let old = input.get("old_string")?.as_str()?;
            let new = input.get("new_string")?.as_str()?;
            let on_disk = std::fs::read_to_string(root?.join(file_path)).ok()?;
            if !on_disk.contains(old) {
                // The edit would not apply, so nothing here describes the
                // file that will exist. Say nothing rather than guess.
                return None;
            }
            let replace_all = input.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            Some(if replace_all { on_disk.replace(old, new) } else { on_disk.replacen(old, new, 1) })
        }
        "MultiEdit" => {
            // The edits apply one after the other, each to the result of the
            // one before; one that would not apply means nothing here
            // describes the file that will exist.
            let mut text = std::fs::read_to_string(root?.join(file_path)).ok()?;
            for (old, new, all) in multi_edit_pairs(input)? {
                if !text.contains(old) {
                    return None;
                }
                text = if all { text.replace(old, new) } else { text.replacen(old, new, 1) };
            }
            Some(text)
        }
        _ => None,
    }
}

/// The command about to run, read the SAME way `serve/src/bin/serve/hook_pre_tool.rs`
/// already reads it when building a `ServeInput` for the informational
/// surface (`tool_input.get("command")`) - never a second, guessed field
/// name; that call site now calls this function too, so there is exactly one
/// definition of "how to read a command off a payload", the same R6 stance
/// `model::normalize`'s own doc comment names for target identity. Unlike
/// `proposed_content` above, this is NOT gated on the tool's own name: the
/// existing call site it mirrors applies to whichever tool call happens to
/// carry a "command" field (Claude Code's own Bash tool is the realistic
/// case, but nothing here hard-codes that name), and this guard must see the
/// exact same commands that call site does. A payload missing the field, or
/// carrying a non-string value there, yields `None` - never a guess, never a
/// panic, mirroring `proposed_content`'s own stance exactly.
pub fn proposed_command(tool_input: Option<&Value>) -> Option<&str> {
    tool_input?.get("command")?.as_str()
}
