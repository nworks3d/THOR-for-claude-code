use super::*;

// ------------------------------------------------------------ marker file

/// Where the once-per-session-per-file marker lives - the same convention
/// every sidecar file in this crate follows (see
/// `capture::default_marker_path`): beside the store, never inside a project
/// directory a session could plant one in.
pub fn default_marker_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "absent-guard-blocked.json")
}

/// Parse the marker file: session id -> the set of file paths already
/// blocked once this session. Malformed JSON (or a file that never existed)
/// yields an empty map - fail-open, the same stance every marker file in
/// this workspace takes (see `capture::read_markers`).
pub fn read_blocked(text: &str) -> HashMap<String, HashSet<String>> {
    serde_json::from_str(text).unwrap_or_default()
}

/// The whole of what a call is attempting, as one string, for
/// [`attempt_key`] to fingerprint.
///
/// NOT [`proposed_content`], and the difference matters on an `Edit`. That
/// function returns `new_string` alone, because for "does this write
/// introduce a forbidden literal" the replacement text is exactly the right
/// question. But two edits that replace DIFFERENT text with the SAME
/// replacement are two different attempts, and keying both under one
/// fingerprint would call the second one a repeat of the first. Since a
/// repeat now escalates rather than passes, that mistake costs a wrong
/// message rather than a missed refusal - which is why this is a correction
/// and not an emergency, and it is still a thing the gate should not say.
pub fn attempt_text(tool_name: &str, tool_input: Option<&Value>) -> Option<String> {
    match tool_name {
        "Write" => tool_input?.get("content")?.as_str().map(str::to_string),
        "Edit" => {
            let input = tool_input?;
            let old = input.get("old_string")?.as_str()?;
            let new = input.get("new_string")?.as_str()?;
            // A NUL separator, so ("ab", "c") and ("a", "bc") never collide.
            Some(format!("{old}\u{0}{new}"))
        }
        "MultiEdit" => {
            let edits = multi_edit_pairs(tool_input?)?;
            let parts: Vec<String> = edits.iter().map(|(old, new, _)| format!("{old}\u{0}{new}")).collect();
            Some(parts.join("\u{1}"))
        }
        _ => None,
    }
}

/// The `(old_string, new_string, replace_all)` of every edit a `MultiEdit`
/// call carries, in order. `None` when the `edits` list is missing, empty or
/// holds a malformed entry: the guard then declines to decide, as for an
/// `Edit` with a missing field.
pub(crate) fn multi_edit_pairs(input: &Value) -> Option<Vec<(&str, &str, bool)>> {
    let edits = input.get("edits")?.as_array()?;
    if edits.is_empty() {
        return None;
    }
    edits
        .iter()
        .map(|edit| {
            let old = edit.get("old_string")?.as_str()?;
            let new = edit.get("new_string")?.as_str()?;
            let all = edit.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            Some((old, new, all))
        })
        .collect()
}

/// The key one blocked ATTEMPT is remembered under: the file (or command anchor) plus a
/// fingerprint of the text the call carries (`attempt_text`).
///
/// The key is not the file alone. Under a per-file key the first block in a session would mark
/// every later write to that file as already seen, including one carrying a different, genuinely
/// forbidden change. A repeat of the IDENTICAL attempt is still refused; the marker only decides
/// whether the refusal says it is a repeat (see [`escalated`]). A DIFFERENT attempt is a fresh
/// decision and gets its own plain verdict.
///
/// FNV-1a, not a cryptographic hash: this key lives in a session-scoped sidecar and never crosses a
/// trust boundary, so collision resistance buys nothing here and a dependency would cost something.
pub fn attempt_key(target: &str, carried: Option<&str>) -> String {
    let Some(text) = carried else {
        // No readable payload: fall back to the old behaviour rather than
        // inventing a key, so an unknown tool shape can never accidentally
        // re-arm the guard on every call.
        return target.to_string();
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    format!("{target}#{hash:016x}")
}

/// The wording a repeat of an ALREADY refused attempt gets.
///
/// A repeat is refused like the first attempt; the marker only changes what the refusal SAYS. An
/// agent resending the same bytes against a gate that says no is told so: the text differs from the
/// first refusal, so a caller that reads its input at all has new information, and the new
/// information is "stop resending this one".
pub fn escalated(reason: &str) -> String {
    // "already been refused", not "the SECOND time": this fires on the third
    // attempt and every one after it too, and the file arm is not the only
    // caller - the command arm shares it, where "write" would be wrong. Both
    // reviews flagged the old wording as cosmetically false.
    format!(
        "{reason}

This exact attempt has ALREADY been refused in this session, and resending it will be refused again. Change what it carries, or ask the user whether the rule itself is wrong - and if it is, correct the rule (revise or retract it, with a reason) rather than working around it."
    )
}

/// Has this session already been blocked once for this exact attempt (`attempt_key`)?
pub fn already_blocked(markers: &HashMap<String, HashSet<String>>, session_id: &str, file_path: &str) -> bool {
    markers.get(session_id).is_some_and(|files| files.contains(file_path))
}

/// Fold a new (session, file) block into whatever the marker file already
/// held - pure, mirrors `capture::flag_marker_text`'s own shape exactly: the
/// caller does the actual read/write, this only computes the new contents
/// from the old ones. `None` only when the result cannot be serialised at
/// all, which never happens for this shape in practice.
pub fn mark_blocked_text(existing_text: Option<&str>, session_id: &str, file_path: &str) -> Option<String> {
    let mut markers = existing_text.map(read_blocked).unwrap_or_default();
    markers.entry(session_id.to_string()).or_default().insert(file_path.to_string());
    serde_json::to_string(&markers).ok()
}

/// Where the command guard's OWN once-per-session marker lives - never the
/// content/location guard's shared `default_marker_path` above: that space
/// is keyed by TOUCHED FILE, a stable identity known before any matching
/// runs; a command has no such identity of its own (see this module's own
/// top-of-file doc comment, "THE COMMAND guard", for the full reasoning), so
/// this guard gets its own sidecar - the same convention `default_stale_path`
/// below already follows for a differently-keyed space (beside the store,
/// never inside a project directory a session could plant one in).
pub fn default_command_marker_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "absent-guard-command-blocked.json")
}
