use crate::shell;

#[test]
fn a_field_literal_is_a_plain_key_and_a_whitespace_free_value() {
    assert_eq!(shell::field_token("model=fable"), Some(("model", "fable")));
    assert_eq!(shell::field_token("run_in_background=true"), Some(("run_in_background", "true")));
    for not in ["fable", "model=", "=fable", "--model=fable", "a b=c", "model=a b", "FOO="] {
        assert_eq!(shell::field_token(not), None, "{not:?}");
    }
}

#[test]
fn the_boundary_decides_a_field_literal_in_the_content() {
    assert!(shell::literal_at_boundary("x\nmodel=fable", "model=fable"));
    assert!(!shell::literal_at_boundary("x\nmodel=fable2", "model=fable"));
    assert!(!shell::literal_at_boundary("x\nxmodel=fable", "model=fable"));
}
