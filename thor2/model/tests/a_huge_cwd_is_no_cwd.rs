//! A working folder of 32,000 characters would cost tens of seconds per hook (one walk up
//! thousands of parents, several times), so such a folder is no folder: every root lookup
//! answers `None` without walking it.

use std::path::Path;

#[test]
fn a_cwd_of_32000_characters_is_answered_at_once_with_nothing() {
    let huge = format!("C:/{}", "a/".repeat(16_000));
    assert!(model::checkout::git_root(Path::new(&huge)).is_none());
    assert!(model::checkout::plain_root(Path::new(&huge)).is_none());
    assert!(model::checkout::linked_worktree_root(Path::new(&huge)).is_none());
}
