use super::*;

fn slashes(s: &str) -> String {
    s.replace('\\', "/")
}

#[test]
fn a_relative_path_from_a_subfolder_is_the_subfolders_file_relative_to_the_top() {
    let top = tempfile::tempdir().unwrap();
    let sub = top.path().join("sub");
    assert_eq!(slashes(&judged_path("NOTES.md", Some(top.path()), Some(&sub))), "sub/NOTES.md");
    assert_eq!(slashes(&judged_path("docs/a.md", Some(top.path()), Some(&sub))), "sub/docs/a.md");
}

#[test]
fn at_the_top_a_relative_path_is_unchanged() {
    let top = tempfile::tempdir().unwrap();
    assert_eq!(judged_path("NOTES.md", Some(top.path()), Some(top.path())), "NOTES.md");
    assert_eq!(judged_path("docs/a.md", Some(top.path()), Some(top.path())), "docs/a.md");
}

#[test]
fn an_absolute_path_or_a_missing_folder_is_returned_as_it_came() {
    let top = tempfile::tempdir().unwrap();
    let sub = top.path().join("sub");
    let absolute = top.path().join("NOTES.md").to_string_lossy().to_string();
    assert_eq!(judged_path(&absolute, Some(top.path()), Some(&sub)), absolute);
    assert_eq!(judged_path("NOTES.md", None, Some(&sub)), "NOTES.md");
    assert_eq!(judged_path("NOTES.md", Some(top.path()), None), "NOTES.md");
}

#[test]
fn a_relative_path_leaving_the_top_stays_absolute() {
    let top = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let judged = judged_path("NOTES.md", Some(top.path()), Some(elsewhere.path()));
    assert_eq!(judged, elsewhere.path().join("NOTES.md").to_string_lossy());
}

/// No comparison after this ever resolves a `..`, so it is taken here:
/// `rm ../NOTES.md` from `sub` names the top-level file.
#[test]
fn dots_in_a_relative_path_are_taken_by_their_text() {
    let top = tempfile::tempdir().unwrap();
    let sub = top.path().join("sub");
    assert_eq!(judged_path("../NOTES.md", Some(top.path()), Some(&sub)), "NOTES.md");
    assert_eq!(judged_path("./NOTES.md", Some(top.path()), Some(top.path())), "NOTES.md");
    assert_eq!(slashes(&judged_path("./x/../docs/a.md", Some(top.path()), Some(&sub))), "sub/docs/a.md");
    let parent = top.path().parent().unwrap();
    assert_eq!(
        judged_path("../../NOTES.md", Some(top.path()), Some(&sub)),
        parent.join("NOTES.md").to_string_lossy(),
        "leaving the top by dots ends outside it, absolute"
    );
}
