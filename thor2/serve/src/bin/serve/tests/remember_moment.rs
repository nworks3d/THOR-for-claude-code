use super::*;

/// A namespaced call to this memory's own `remember` tool is recognised as the
/// remember moment, the one call `intent::Action::Remember` exists for.
#[test]
fn a_namespaced_remember_call_is_detected() {
    assert!(is_remember_moment("mcp__0000aaaa-0000-0000-0000-000000000000__remember"));
}

/// The other tool name the same detection covers.
#[test]
fn a_namespaced_revise_call_is_detected() {
    assert!(is_remember_moment("mcp__0000aaaa-0000-0000-0000-000000000000__revise"));
}

/// Only the `__<tool>` suffix is matched, never the whole "mcp__<server>__<tool>"
/// string or one particular server name, so renaming the server in the user's own
/// Claude Code configuration does not stop the detection. Two server names other
/// than the one above pin the suffix match, not a literal.
#[test]
fn a_differently_named_server_is_still_detected_because_only_the_suffix_is_matched() {
    assert!(is_remember_moment("mcp__some-completely-different-server-name__remember"));
    assert!(is_remember_moment("mcp__thor2__revise"));
}

/// A built-in tool with no namespace, and a namespaced call to a different tool
/// of this very server, are not the remember moment.
#[test]
fn an_unrelated_tool_produces_no_moment() {
    assert!(!is_remember_moment("Write"));
    assert!(!is_remember_moment("Bash"));
    assert!(!is_remember_moment("mcp__0000aaaa-0000-0000-0000-000000000000__lookup"));
    assert!(!is_remember_moment("mcp__0000aaaa-0000-0000-0000-000000000000__get"));
}
