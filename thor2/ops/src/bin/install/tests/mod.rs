use super::*;

mod restart;

/// Asked to wire the git helpers without the program that reads code beside `serve`, the
/// install says so as an error, never as a printed line followed by success.
#[test]
fn wiring_the_git_helpers_without_codeindex_is_an_error() {
    if !githooks::git_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let serve = dir.path().join("serve.exe");
    std::fs::write(&serve, b"x").unwrap();
    let db = dir.path().join("thor.db");
    let result = wire_git_hooks(&db, &serve, Some(&dir.path().join("codeindex")));
    assert!(result.is_err(), "{result:?}");
    assert!(!dir.path().join("githooks").exists(), "nothing is written when the step cannot be done");
}
