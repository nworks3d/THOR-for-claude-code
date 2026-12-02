use super::*;

/// Why: a namespaced call to this memory's own
/// `remember` tool is not recognised at all, so `intent::Action::Remember`
/// - which nothing else can ever derive - never fires on the one call it
///   exists for.
#[test]
fn a_namespaced_remember_call_is_detected() {
    assert!(is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__remember"));
}

/// The other tool name this same detection must cover.
#[test]
fn a_namespaced_revise_call_is_detected() {
    assert!(is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__revise"));
}

/// Why: matching the WHOLE "mcp__<server>__<tool>"
/// string, or hardcoding one particular server name, so a rename of the
/// server in the user's own Claude Code config (already happened once in
/// this project's own history) would silently stop detection working.
/// Proven with two different server names, neither the one used above -
/// this pins the SUFFIX match, not a literal.
#[test]
fn a_differently_named_server_is_still_detected_because_only_the_suffix_is_matched() {
    assert!(is_remember_moment("mcp__some-completely-different-server-name__remember"));
    assert!(is_remember_moment("mcp__thor2__revise"));
}

/// Why: the suffix match is so loose it fires on any
/// tool at all - a built-in tool with no namespace, and a namespaced call
/// to a DIFFERENT tool on this very server, must both come back false.
#[test]
fn an_unrelated_tool_produces_no_moment() {
    assert!(!is_remember_moment("Write"));
    assert!(!is_remember_moment("Bash"));
    assert!(!is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__lookup"));
    assert!(!is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__get"));
}
