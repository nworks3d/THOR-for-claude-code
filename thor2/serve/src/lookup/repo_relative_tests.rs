#![cfg(test)]

use super::repo_relative;
use std::path::Path;

#[test]
fn an_absolute_path_inside_the_repository_becomes_the_relative_one_the_index_holds() {
    let repo = Path::new("C:/work/shop");
    assert_eq!(repo_relative(repo, "C:\\work\\shop\\src\\main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "C:/work/shop/src/main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "c:/WORK/shop/src/main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "src/main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "./src/main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "src\\main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "C:/work/shop-old/src/main.rs"), "C:/work/shop-old/src/main.rs", "a folder that only starts the same is not inside");
    assert_eq!(repo_relative(repo, "C:/work/shop"), "C:/work/shop");
}

#[test]
fn a_unix_path_inside_the_repository_loses_the_repository_folder() {
    let repo = Path::new("/work/shop");
    assert_eq!(repo_relative(repo, "/work/shop/src/main.rs"), "src/main.rs");
    assert_eq!(repo_relative(repo, "/work/shop-old/src/main.rs"), "/work/shop-old/src/main.rs");
}

/// A system that tells upper and lower case apart keeps a path whose case differs from the
/// repository's folder as written: it names another folder.
#[cfg(not(windows))]
#[test]
fn a_path_whose_case_differs_from_the_repository_folder_is_another_folder_where_case_matters() {
    let repo = Path::new("/work/shop");
    assert_eq!(repo_relative(repo, "/WORK/shop/src/main.rs"), "/WORK/shop/src/main.rs");
}
