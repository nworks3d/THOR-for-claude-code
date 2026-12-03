//! The model layer never calls into `core::footer`. That module survives in
//! `core` for one purpose only: reading the legacy prose-footer bodies of an
//! older store during a migration. `model` stores every metadata field as
//! real JSON, so it never needs to compose or parse a footer. This test
//! greps `model`'s own source and fails on any hit.
//!
//! It lives in `model/tests/`, not `model/src/`, so a scan of `model/src`
//! can never trip over this file's own text.

#[path = "common/source_walk.rs"]
mod source_walk;

#[test]
fn model_never_calls_core_footer() {
    let files = source_walk::sources_of(&["model".to_string()]);

    for file in files {
        let text = source_walk::read(&file);
        assert!(
            !text.contains("footer::"),
            "{} calls into core::footer - the model layer must never parse or compose the prose \
             footer: every metadata field belongs in a typed Item field, \
             stored as canonical JSON",
            file.display()
        );
    }
}
