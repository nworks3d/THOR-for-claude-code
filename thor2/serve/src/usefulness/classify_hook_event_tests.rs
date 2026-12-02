#![cfg(test)]

use super::*;

#[test]
fn an_edit_on_a_source_file_is_an_untested_edit() {
    assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("src/main.rs"), None, None), HookEventKind::UntestedEdit);
}

#[test]
fn a_write_on_a_source_file_is_an_untested_edit() {
    assert_eq!(classify_hook_event("PreToolUse", "Write", Some("src/new.rs"), None, None), HookEventKind::UntestedEdit);
}

#[test]
fn a_notebook_edit_on_a_notebook_is_an_untested_edit() {
    assert_eq!(classify_hook_event("PreToolUse", "NotebookEdit", Some("analysis.ipynb"), None, None), HookEventKind::UntestedEdit);
}

/// Case named in the build brief: a.md edit does not count.
#[test]
fn an_edit_on_a_markdown_file_does_not_count() {
    assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("README.md"), None, None), HookEventKind::Other);
}

#[test]
fn an_edit_on_a_txt_or_rst_file_does_not_count_either() {
    assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("notes.txt"), None, None), HookEventKind::Other);
    assert_eq!(classify_hook_event("PreToolUse", "Edit", Some("docs/index.rst"), None, None), HookEventKind::Other);
}

#[test]
fn an_edit_with_no_file_path_at_all_does_not_count() {
    assert_eq!(classify_hook_event("PreToolUse", "Edit", None, None, None), HookEventKind::Other);
}

#[test]
fn a_read_or_bash_call_on_a_source_file_path_is_not_an_edit_at_all() {
    // Only Edit/Write/NotebookEdit ever carry the risk - a tool that
    // merely NAMES a source file (Read, or a Bash call whose command
    // happens to mention one) must never count as touching it.
    assert_eq!(classify_hook_event("PreToolUse", "Read", Some("src/main.rs"), None, None), HookEventKind::Other);
}

#[test]
fn a_bash_command_containing_a_runner_substring_is_a_test_run() {
    assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some("cargo test --workspace"), None), HookEventKind::TestRun);
}

#[test]
fn a_powershell_command_containing_a_runner_substring_is_a_test_run() {
    assert_eq!(classify_hook_event("PreToolUse", "PowerShell", None, Some("cd thor2; cargo build --release"), None), HookEventKind::TestRun);
}

#[test]
fn every_named_runner_substring_is_recognised() {
    for runner in EVAL_TEST_RUNNER_COMMANDS {
        let command = format!("cd project && {runner} --flag");
        assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some(&command), None), HookEventKind::TestRun, "{runner}");
    }
}

#[test]
fn a_command_matching_no_runner_is_not_a_test_run() {
    assert_eq!(classify_hook_event("PreToolUse", "Bash", None, Some("git status"), None), HookEventKind::Other);
}

#[test]
fn a_session_start_with_compact_source_is_a_compact_start() {
    assert_eq!(classify_hook_event("SessionStart", "", None, None, Some("compact")), HookEventKind::CompactStart);
}

#[test]
fn a_session_start_with_a_different_source_is_not_a_compact_start() {
    assert_eq!(classify_hook_event("SessionStart", "", None, None, Some("startup")), HookEventKind::Other);
}

#[test]
fn a_session_start_with_no_source_at_all_is_not_a_compact_start() {
    assert_eq!(classify_hook_event("SessionStart", "", None, None, None), HookEventKind::Other);
}

#[test]
fn a_compact_source_on_a_different_event_name_is_never_a_compact_start() {
    // "compact" only means anything as a SessionStart's own source -
    // guards against a coincidental match on some other event's payload.
    assert_eq!(classify_hook_event("PreToolUse", "", None, None, Some("compact")), HookEventKind::Other);
}
