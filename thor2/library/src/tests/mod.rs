use super::*;

mod entries;
mod health;
mod revising_and_moving;
mod search;
mod shelves;
mod transfer;

fn library() -> (Library, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(&dir.path().join("library.db")).unwrap();
    (lib, dir)
}

fn stocked() -> (Library, tempfile::TempDir) {
    let (lib, dir) = library();
    lib.create_shelf("eten", "recepten en BBQ").unwrap();
    // Worded the way the owner's real entry is: the title says
    // "Spareribs", the body says "Ribben". That difference is exactly what
    // the search has to survive.
    lib.add("eten", "Spareribs op de Kamado, 120 graden met kersenhout", "Ribben 2u open, dan 30 min in folie.", &["bbq".to_string()])
        .unwrap();
    lib.add("eten", "Pizzadeeg voor de Kamado, 65 procent hydratatie", "1000 g bloem, 650 ml water.", &[])
        .unwrap();
    (lib, dir)
}
