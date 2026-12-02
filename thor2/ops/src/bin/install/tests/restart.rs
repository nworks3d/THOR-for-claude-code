use super::restart_lines;

#[test]
fn a_restart_is_asked_for_only_when_something_a_restart_loads_changed() {
    let none = restart_lines(&[], false).join("\n");
    assert!(none.contains("do not need to restart"), "{none}");
    assert!(!none.contains("ONE THING LEFT") && !none.contains("Searching this project's code"), "{none}");
    let read = restart_lines(&[], true).join("\n");
    assert!(read.contains("do not need to restart it for them") && read.contains("search this project's code"), "{read}");
    let some = restart_lines(&["THOR's connections in Claude Code's settings changed"], true).join("\n");
    assert!(some.contains("ONE THING LEFT FOR YOU: close Claude Code completely"), "{some}");
    assert!(some.contains("connections in Claude Code's settings changed"), "{some}");
}

/// A closing that says "Nothing is left for you to do" and, in the next
/// breath, that code search starts the next time Claude Code is opened,
/// contradicts itself. When the code was just read, something IS left (only for
/// code search), and the closing says so without the word "nothing".
#[test]
fn a_closing_never_says_nothing_is_left_and_then_names_something_that_is() {
    let read = restart_lines(&[], true).join("\n");
    assert!(!read.contains("Nothing is left for you to do"), "{read}");
    assert!(read.contains("only if you want your assistant to search this project's code"), "{read}");
    // When nothing at all is left, it says so.
    assert!(restart_lines(&[], false).join("\n").contains("Nothing is left for you to do"));
}
