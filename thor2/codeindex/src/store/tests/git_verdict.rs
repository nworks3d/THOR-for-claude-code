use super::*;

/// A folder with no git in it is one answer; a folder git will not read as
/// this user is a different one, and telling them apart is the whole point
/// - the second one cost a real session a wrong diagnosis.
#[test]
fn a_refused_repository_does_not_report_itself_as_no_repository() {
    let refused = CodeIndexError::GitRefusesRepo {
        path: std::path::PathBuf::from("//share/project"),
        said: "fatal: detected dubious ownership in repository".to_string(),
    };
    let said = refused.to_string();
    assert!(said.contains("IS a git repository"), "{said}");
    assert!(said.contains("safe.directory"), "the way out has to be in it: {said}");
    assert!(!said.contains("is not inside a git repository"), "{said}");
}

#[test]
fn a_folder_without_git_says_to_start_one() {
    let none = CodeIndexError::NotAGitRepo(std::path::PathBuf::from("/tmp/plain"));
    assert!(none.to_string().contains("git init"), "{none}");
}
