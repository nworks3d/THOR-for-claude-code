//! 4.7: the pages say, in plain words, what THOR's machine-wide git hooks do to a
//! repository's own hooks and to a repository that has its own hooks folder.
//!
//! WHY A TEST FOR PAGES. The hooks folder used to hold dispatchers for nine kinds
//! of hook and the pages said "nothing already there stops working", which was
//! false for every other kind (12.5 made it true by covering all 26), and nothing
//! anywhere said that a repository with its own `core.hooksPath` is not served at
//! all. A page that states a number and two exceptions drifts the moment the code
//! changes, so the numbers come from the code here, and the behaviour the pages
//! describe is tried with real git in `ops::githooks`' own tests.

use std::path::{Path, PathBuf};

const PAGES: [&str; 3] = ["README.md", "AGENTS.md", "docs/WHAT-THOR-DOES.md"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A page as one line: backticks gone (the pages mark code differently) and every
/// run of white space, line breaks included, one space.
fn flat(page: &str) -> String {
    let path = repo_root().join(page);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    text.replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn every_page_gives_the_number_of_hook_kinds_that_are_covered() {
    let count = ops::githooks::DISPATCHED_EVENTS.len();
    for page in PAGES {
        let text = flat(page);
        assert!(text.contains(&format!("{count} kinds of hook")), "{page} does not say that {count} kinds of hook are covered");
        assert!(!text.contains("nine git events"), "{page} still says nine git events");
    }
}

#[test]
fn every_page_names_the_hooks_that_get_no_dispatcher() {
    for page in PAGES {
        let text = flat(page);
        for (event, _why) in ops::githooks::NOT_DISPATCHED {
            assert!(text.contains(event), "{page} does not name the hook that is left out on purpose: {event}");
        }
    }
}

#[test]
fn every_page_says_a_repository_with_its_own_hooks_folder_is_not_covered() {
    for page in PAGES {
        let text = flat(page);
        assert!(text.contains("sets its own core.hooksPath"), "{page} never says what a repository's own core.hooksPath does");
    }
}

#[test]
fn the_pages_for_a_person_and_an_assistant_say_how_to_see_which_setting_is_in_force() {
    for page in ["README.md", "AGENTS.md"] {
        let text = flat(page);
        assert!(text.contains("git config --show-origin core.hooksPath"), "{page} does not give the command that shows which hooks folder is in force");
    }
    let readme = flat("README.md");
    assert!(readme.contains("## The shared git hooks and the hooks you already have"), "the README lost the section");
    assert!(
        readme.contains("(#the-shared-git-hooks-and-the-hooks-you-already-have)"),
        "the README never links to the section from the install text"
    );
}
