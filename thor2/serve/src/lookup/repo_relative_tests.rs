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
