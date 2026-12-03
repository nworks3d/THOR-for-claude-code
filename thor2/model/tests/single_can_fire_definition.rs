//! The property "which kinds can fire" (`model::item::Kind::can_fire`) has
//! exactly ONE definition in the whole workspace. Two call sites that each
//! re-decide the same boolean inline (`matches!(kind, Kind::Rule |
//! Kind::Orientation)`) let a later change to which kinds can fire update
//! one and silently leave the other stale. This test greps the source of
//! every workspace member for that literal decision, in both spellings of
//! the order, and fails if it appears anywhere but `can_fire`'s own body in
//! `model/src/item.rs`.

#[path = "common/source_walk.rs"]
mod source_walk;

#[test]
fn can_fire_is_decided_in_exactly_one_place_in_the_workspace() {
    let files = source_walk::sources_of(&source_walk::workspace_members());

    // The literal this decision is spelled with wherever it is made.
    // `can_fire`'s own body in model/src/item.rs is the one permitted hit.
    let needles = ["Kind::Rule | Kind::Orientation", "Kind::Orientation | Kind::Rule"];
    let mut total = 0usize;
    let mut where_found = Vec::new();
    for file in &files {
        let text = source_walk::read(file);
        let count: usize = needles.iter().map(|needle| text.matches(needle).count()).sum();
        if count > 0 {
            total += count;
            where_found.push(format!("{} ({count})", file.display()));
        }
    }

    assert_eq!(
        total, 1,
        "expected exactly one definition of \"which kinds can fire\" across the workspace - found {total} in: {where_found:?}"
    );
}
