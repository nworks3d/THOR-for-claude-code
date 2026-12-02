//! Where the files THOR keeps beside a memory file live.
//!
//! Every such file is in the folder of the memory file (`db`). Most have a fixed name (`beside`);
//! the ones that belong to one memory file in particular are named after it (`named_after`), so
//! two memories in one folder never share one.

use std::path::{Path, PathBuf};

/// The file `name` in the folder of the memory file `db`.
pub fn beside(db: &Path, name: impl AsRef<Path>) -> PathBuf {
    db.parent().unwrap_or_else(|| Path::new(".")).join(name)
}

/// The file named after the memory file: `<memory file name><suffix>`, for example
/// `thor.db.scope-names.json`.
pub fn named_after(db: &Path, suffix: &str) -> PathBuf {
    let name = db.file_name().and_then(|n| n.to_str()).unwrap_or("thor.db");
    db.with_file_name(format!("{name}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_name_is_in_the_folder_of_the_memory_file() {
        assert_eq!(beside(Path::new("/data/thor.db"), "plan.json"), Path::new("/data/plan.json"));
        assert_eq!(beside(Path::new("thor.db"), "plan.json"), Path::new("plan.json"), "a bare file name means the current folder");
    }

    #[test]
    fn a_name_after_the_memory_file_keeps_two_memories_apart() {
        assert_eq!(named_after(Path::new("/data/thor.db"), ".scope-names.json"), Path::new("/data/thor.db.scope-names.json"));
        assert_eq!(named_after(Path::new("/data/other.db"), ".scope-names.json"), Path::new("/data/other.db.scope-names.json"));
    }
}
