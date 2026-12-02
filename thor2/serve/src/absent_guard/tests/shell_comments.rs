use super::shell_comments;

#[test]
fn a_comment_after_a_command_is_found_and_a_hash_in_a_quote_or_word_is_not() {
    assert_eq!(shell_comments("ssh nas ls # go-owner 2026"), "# go-owner 2026\n");
    assert_eq!(shell_comments("echo \"a # b\" && ls"), "");
    assert_eq!(shell_comments("echo a#b"), "");
    assert_eq!(shell_comments("git log -- x.test.js && node --test"), "");
}
