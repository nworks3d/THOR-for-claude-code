//! A command nested deeper than the reader follows is refused, never waved through.

use super::*;

/// A write that only the nested reading finds: the shell's program is one quoted word.
const NESTED_WRITE: &[&str] = &["bash -c 'echo x > thor.db'", "iex 'echo x > thor.db'", "sh -c 'cat a > thor.db'"];

#[test]
fn a_nested_write_is_found_at_every_depth() {
    let g = guard();
    for command in NESTED_WRITE {
        for depth in 0..=MAX_NESTING_DEPTH + 2 {
            assert!(command_writes_protected(&g, command, Some("C:/data/store"), depth), "depth {depth}: {command}");
        }
    }
}

#[test]
fn a_harmless_nested_command_is_free_within_the_cap() {
    let g = guard();
    for depth in 0..MAX_NESTING_DEPTH {
        assert!(!command_writes_protected(&g, "bash -c 'echo hello'", Some("C:/data/store"), depth), "depth {depth}");
    }
}
