use super::panic_place;

#[test]
fn a_panic_place_keeps_the_crate_and_source_file_and_never_a_home_folder() {
    assert_eq!(panic_place("serve\\src\\bin\\serve.rs", 12), "serve/src/bin/serve.rs:12");
    assert_eq!(panic_place("serve/src/live.rs", 3), "serve/src/live.rs:3");
    assert_eq!(
        panic_place("C:\\Users\\someone\\.cargo\\registry\\src\\index.crates.io-abc\\regex-1.10.0\\src\\lib.rs", 7),
        "regex-1.10.0/src/lib.rs:7"
    );
    assert_eq!(panic_place("/rustc/abc123/library/core/src/option.rs", 9), "core/src/option.rs:9");
    assert_eq!(panic_place("main.rs", 1), "main.rs:1");
}
