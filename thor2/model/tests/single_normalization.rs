//! Path comparison, case handling and target-value normalisation live in
//! exactly ONE function in the whole workspace
//! (`model::normalize::normalize_target`). Two places that build the same
//! key differently make two checks disagree about what "the same target"
//! means; this test greps the source of every workspace member for a second
//! definition and fails if one appears.

#[path = "common/source_walk.rs"]
mod source_walk;

#[test]
fn normalize_target_is_defined_exactly_once_in_the_workspace() {
    let files = source_walk::sources_of(&source_walk::workspace_members());

    // The opening parenthesis keeps a helper such as `normalize_target_x` out of the count.
    let needle = "fn normalize_target(";
    let mut total = 0usize;
    let mut where_found = Vec::new();
    for file in &files {
        let text = source_walk::read(file);
        let count = text.matches(needle).count();
        if count > 0 {
            total += count;
            where_found.push(format!("{} ({count})", file.display()));
        }
    }

    assert_eq!(
        total, 1,
        "expected exactly one definition of the target-normalization function across the workspace; found {total} in: {where_found:?}"
    );
}
