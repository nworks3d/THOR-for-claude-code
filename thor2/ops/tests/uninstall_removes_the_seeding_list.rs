//! The list of starting notes still owed to a memory goes with the memory.
//!
//! WHY. A seeding that could not store some starting notes leaves a small list
//! beside the memory so that the next install run can try again. The uninstall
//! keeps a hand-made list of THOR's state files, and a file missing from it stays
//! behind for ever. The list is therefore named after the memory file
//! (`<memory file>.seed-pending.json`), and the uninstall removes what is named
//! after the memory without a list of its own. This is that agreement, tried with
//! the real seeding and the real uninstall.

use ops::uninstall::{phase_two, RunningPrograms, Targets};
use std::path::{Path, PathBuf};

struct Nothing;

impl RunningPrograms for Nothing {
    fn running_in(&self, _: &Path) -> Vec<String> {
        Vec::new()
    }
}

/// A memory file called `file` in `folder`, and beside it the list that a seeding
/// which could not store anything leaves behind.
fn memory_with_an_owed_list(folder: &Path, file: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let db = folder.join(file);
    // The memory cannot be opened while a folder sits where its file belongs.
    std::fs::create_dir(&db).unwrap();
    let paths = ops::questionnaire::Paths { db: Some(db.clone()), ..Default::default() };
    assert!(ops::install::seed_working_contract_at(&db, None, &paths).is_err());
    assert!(!ops::install::seeding_owed(&db).unwrap().is_empty(), "the failed seeding must leave its list");
    std::fs::remove_dir(&db).unwrap();
    std::fs::write(&db, b"memory").unwrap();
    db
}

fn remove_everything(db: &Path, root: &Path) {
    std::fs::write(root.join("settings.json"), "{}").unwrap();
    let targets = Targets {
        settings: root.join("settings.json"),
        claude_json: root.join(".claude.json"),
        eval_command: None,
        db: db.to_path_buf(),
    };
    phase_two(&targets, root, true, &Nothing).unwrap();
}

#[test]
fn the_list_goes_with_the_memory_in_a_folder_the_person_named() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("elsewhere");
    let db = memory_with_an_owed_list(&data, "new.db");
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    let list = data.read_dir().unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.contains("seed-pending"));
    let list = data.join(list.expect("the list is beside the memory"));

    remove_everything(&db, dir.path());

    assert!(!list.exists(), "the list of owed starting notes was left behind by the uninstall: {}", list.display());
    assert!(!db.exists(), "the memory itself goes");
    assert!(data.join("notes.txt").exists(), "what is not THOR's stays");
}

#[test]
fn the_list_goes_with_the_memory_in_thors_own_folder_and_the_safety_copies_stay() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("thor2");
    let db = memory_with_an_owed_list(&data, "thor.db");
    std::fs::create_dir_all(data.join("backup-repo")).unwrap();
    let list = data.read_dir().unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.contains("seed-pending"));
    let list = data.join(list.expect("the list is beside the memory"));

    remove_everything(&db, dir.path());

    assert!(!list.exists(), "the list of owed starting notes was left behind by the uninstall: {}", list.display());
    assert!(data.join("backup-repo").exists(), "the person's safety copies are kept");
}
