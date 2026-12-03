//! Code is archive, never injected (CONTRACT gap 2): the code index this
//! workspace builds from git may be reached ONLY through `serve::lookup`
//! (surface 4, OPZOEKEN) - never from `session_start` (surface 1), the
//! moment/prompt selection path (`serve()`/`serve_prompt()` in `lib.rs`,
//! `rank.rs`, `prompt.rs`), or the `hook` channel (`bin/serve/hook_entry.rs`'s
//! `hook_once`), since those are the three injection surfaces this workspace
//! promises never touch code on their own.
//!
//! This greps every `.rs` file under `serve/src` (library and binary alike)
//! for the crate name `codeindex` and fails if it turns up anywhere but
//! `serve/src/lookup.rs` or a file under `serve/src/lookup/` (the files that
//! module is split into) - mirroring the grep style already used by
//! `model/tests/single_can_fire_definition.rs` and `model/tests/
//! single_normalization.rs` for this workspace's other "exactly one place"
//! guarantees. A future change that wires code search into an injection
//! surface would have to import this crate to do it, so this test is a
//! structural lock on the door, not a hope.

#[path = "common/source_walk.rs"]
mod source_walk;
use source_walk::rs_files;

use std::path::Path;

#[test]
fn codeindex_is_named_only_in_lookup_rs() {
    let serve_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = rs_files(&serve_src);
    assert!(!files.is_empty(), "expected to find serve's own source files under {}", serve_src.display());

    let needle = "codeindex";
    let mut offenders = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(&serve_src).unwrap();
        if relative == Path::new("lookup.rs") || relative.starts_with("lookup") {
            continue; // the one allowed door and the files it is split into
        }
        let text = std::fs::read_to_string(file).unwrap();
        let count = text.matches(needle).count();
        if count > 0 {
            offenders.push(format!("{} ({count} hit(s))", file.display()));
        }
    }

    assert!(
        offenders.is_empty(),
        "the code index must be reachable only through serve::lookup (surface 4) - found the name \
         'codeindex' outside lookup.rs and lookup/ in: {offenders:?}"
    );
}
