use super::*;

// ------------------------------------------------------- filename-token

#[test]
fn a_literal_equal_to_a_hyphenated_filename_token_is_a_filename_token() {
    assert!(is_filename_token("docs/RELEASE-CHECKLIST.md", "RELEASE"));
}

#[test]
fn a_literal_equal_to_the_whole_stem_is_a_filename_token() {
    assert!(is_filename_token("BACKUP.md", "BACKUP"));
}

#[test]
fn a_literal_that_is_only_a_substring_of_a_token_is_not_a_filename_token() {
    // Documented gap: "RELEASE" is a substring of "PRERELEASE" but not
    // equal to it - only a whole-token match counts, never a substring.
    assert!(!is_filename_token("PRERELEASE-NOTES.md", "RELEASE"));
}

#[test]
fn matching_is_case_insensitive() {
    assert!(is_filename_token("Backup.md", "backup"));
}

// ------------------------------------------------------------- classify

#[test]
fn a_filename_token_wins_even_when_it_is_also_short_enough_to_be_too_short() {
    // "BACKUP" is six characters, so it also fits too-short - the fixed
    // order in classify must still pick the more specific class first.
    let occurrences = Occurrences { hits: 1, all_in_comments: false };
    assert_eq!(classify("BACKUP.md", "BACKUP", &occurrences), LintClass::FilenameToken);
}

#[test]
fn a_short_literal_is_too_short() {
    let occurrences = Occurrences { hits: 7, all_in_comments: false };
    assert_eq!(classify("src/main.rs", "INSERT", &occurrences), LintClass::TooShort);
}

#[test]
fn a_seven_character_literal_is_not_too_short() {
    let occurrences = Occurrences { hits: 1, all_in_comments: false };
    assert_eq!(classify("src/main.rs", "INSERTS", &occurrences), LintClass::Healthy);
}

#[test]
fn twenty_five_hits_is_too_common() {
    let occurrences = Occurrences { hits: 25, all_in_comments: false };
    assert_eq!(classify("src/main.rs", "setTimeout", &occurrences), LintClass::TooCommon);
}

#[test]
fn twenty_four_hits_is_not_too_common() {
    let occurrences = Occurrences { hits: 24, all_in_comments: false };
    assert_eq!(classify("src/main.rs", "setTimeout", &occurrences), LintClass::Healthy);
}

#[test]
fn every_occurrence_in_a_comment_is_comment_only() {
    let occurrences = Occurrences { hits: 1, all_in_comments: true };
    assert_eq!(classify("src/main.rs", "handleCreated", &occurrences), LintClass::CommentOnly);
}

#[test]
fn a_check_with_no_hollow_pattern_is_healthy() {
    let occurrences = Occurrences { hits: 3, all_in_comments: false };
    assert_eq!(classify("src/main.rs", "handleCreated", &occurrences), LintClass::Healthy);
}

#[test]
fn a_check_that_currently_fails_is_healthy_not_hollow() {
    // Zero hits: the literal is not in the file at all right now.
    // Proven NOT hollow by the strongest possible evidence - it fails -
    // so this lands in healthy, never comment-only (all_in_comments is
    // false for zero hits by construction, see scan_occurrences).
    let occurrences = scan_occurrences("nothing relevant in here", "MISSING-LITERAL");
    assert_eq!(occurrences.hits, 0);
    assert_eq!(classify("src/main.rs", "MISSING-LITERAL", &occurrences), LintClass::Healthy);
}

// -------------------------------------------------------- scan_occurrences

#[test]
fn a_literal_only_inside_a_line_comment_is_all_in_comments() {
    let content = "fn main() {}\n// calls handleCreated when done\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(occurrences.all_in_comments);
}

#[test]
fn a_literal_in_real_code_is_not_all_in_comments() {
    let content = "fn handleCreated() {}\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(!occurrences.all_in_comments);
}

#[test]
fn one_real_occurrence_among_several_commented_ones_is_not_all_in_comments() {
    let content = "// see handleCreated below\nfn handleCreated() {}\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 2);
    assert!(!occurrences.all_in_comments);
}

#[test]
fn a_literal_inside_a_block_comment_is_all_in_comments() {
    let content = "/* handleCreated is defined elsewhere */\nfn other() {}\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(occurrences.all_in_comments);
}

#[test]
fn a_hash_prefixed_rust_attribute_is_wrongly_read_as_a_comment() {
    // THE DOCUMENTED GAP: '#' is treated as a line comment regardless of
    // language, so a Rust attribute line is wrongly swept in - see this
    // file's own "WHERE THIS OVER-DETECTS" doc-comment section. Pinned
    // here so a future change to line_comment_spans has to notice it is
    // moving this exact, known boundary, not drift into it by accident.
    let content = "#[derive(handleCreated)]\nfn other() {}\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(occurrences.all_in_comments, "a Rust attribute is not a comment, but this heuristic cannot tell the difference");
}

#[test]
fn a_url_like_double_slash_inside_a_string_is_wrongly_read_as_a_comment() {
    // THE DOCUMENTED GAP: neither pass understands string literals, so a
    // "//" inside a URL still starts a "comment" that swallows the rest
    // of the line, including a real occurrence sitting after it.
    let content = "let handleCreated = \"http://example.com\";\n";
    let occurrences = scan_occurrences(content, "example.com");
    assert_eq!(occurrences.hits, 1);
    assert!(occurrences.all_in_comments, "the URL's // is not a comment marker, but this heuristic cannot tell the difference");
}

#[test]
fn a_double_hyphen_cli_flag_is_wrongly_read_as_a_comment() {
    // THE DOCUMENTED GAP: '--' is treated as a line comment regardless
    // of language, so an ordinary CLI flag like "--release" (this very
    // workspace's own convention) wrongly starts a "comment" too.
    let content = "run with --release to get handleCreated optimised\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(occurrences.all_in_comments, "-- is not a comment marker here, but this heuristic cannot tell the difference");
}

#[test]
fn a_nested_block_comment_tail_is_wrongly_read_as_not_a_comment() {
    // THE DOCUMENTED GAP: nesting is not modelled - the first "*/"
    // closes the tracked span, so text between an inner close and the
    // true outer close reads as ordinary code even though a real Rust
    // parser would still call it a comment.
    let content = "/* outer /* inner */ handleCreated still-outer */\n";
    let occurrences = scan_occurrences(content, "handleCreated");
    assert_eq!(occurrences.hits, 1);
    assert!(
        !occurrences.all_in_comments,
        "lexically this is still inside the outer block comment, but this heuristic closes at the first */"
    );
}

// -------------------------------------------------------------- read-only

#[test]
fn read_bounded_utf8_returns_none_for_a_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_bounded_utf8(&dir.path().join("nope.txt")), None);
}

#[test]
fn read_bounded_utf8_reads_a_small_real_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("here.txt"), b"hello").unwrap();
    assert_eq!(read_bounded_utf8(&dir.path().join("here.txt")), Some("hello".to_string()));
}
