//! Writing a whole file in ONE piece.
//!
//! The text goes to a temporary file in the same folder and is renamed over the
//! target, so a crash or a full disk in the middle leaves the old file or the new
//! one, never half of it, and a reader never sees a file with extra text behind it.
//! The temporary file is named `.<name>.<pid>.<n>.tmp`; that exact shape is what the
//! upkeep and the backup recognise as a leftover of a write that was cut off.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// How often a rename is tried, and how long to wait between two tries: together a
/// second. On Windows a rename over a file that another program has open, or that
/// another writer is replacing at that instant, is refused for a moment.
const RENAME_TRIES: u32 = 200;
const RENAME_PAUSE: Duration = Duration::from_millis(5);

/// Replace the whole file at `path` with `contents` in one piece.
pub fn write_in_one_piece(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    write(path, contents, false)
}

/// `write_in_one_piece`, for a file that holds a person's own choice: the text is also
/// flushed to the disk before the rename, so a power loss right after it cannot leave the
/// file empty or half written. For files written when a person changes something, not at
/// every hook call.
pub fn write_in_one_piece_durably(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    write(path, contents, true)
}

fn write(path: &Path, contents: &[u8], flush: bool) -> std::io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // WRITERS OF ONE PROCESS TAKE TURNS. The retries are for a writer in ANOTHER process,
    // which is rare. Ten threads of one process renaming over the same file at once refuse
    // each other far more often, and on a loaded machine a thread could lose every one of
    // its tries. Inside one process there is nothing to gain from racing.
    static RENAMES: Mutex<()> = Mutex::new(());
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}.{unique}.tmp", std::process::id()));
    if flush {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
    } else {
        std::fs::write(&temp, contents)?;
    }
    let _turn = RENAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut last = Ok(());
    for _ in 0..RENAME_TRIES {
        match std::fs::rename(&temp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last = Err(e),
        }
        std::thread::sleep(RENAME_PAUSE);
    }
    let _ = std::fs::remove_file(&temp);
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_holds_the_new_text_and_no_temporary_file_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, "old").unwrap();
        write_in_one_piece(&path, b"new").unwrap();
        write_in_one_piece_durably(&path, b"newer").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer");
        assert_eq!(file_names(dir.path()), vec!["state.json".to_string()]);
    }

    #[test]
    fn a_write_that_cannot_replace_the_target_fails_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("state.json");
        std::fs::create_dir(&target).unwrap();
        assert!(write_in_one_piece(&target, b"new").is_err(), "a folder cannot be renamed over by a file");
        assert_eq!(file_names(dir.path()), vec!["state.json".to_string()], "the cut-off temporary file is removed");
        assert!(target.is_dir(), "the target is untouched");

        let missing_parent = dir.path().join("no-such-folder").join("state.json");
        assert!(write_in_one_piece(&missing_parent, b"new").is_err());
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn writers_of_one_process_do_not_lose_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::thread::scope(|scope| {
            for n in 0..8 {
                let path = &path;
                scope.spawn(move || write_in_one_piece(path, format!("writer {n}").as_bytes()).unwrap());
            }
        });
        let text = std::fs::read_to_string(&path).unwrap();
        let writer = text.strip_prefix("writer ").unwrap_or_else(|| panic!("whole text of one writer expected, got {text:?}"));
        assert!(writer.len() == 1 && writer.parse::<u32>().is_ok_and(|n| n < 8), "{text:?}");
        assert_eq!(file_names(dir.path()), vec!["state.json".to_string()]);
    }
}
