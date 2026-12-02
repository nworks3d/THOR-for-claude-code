//! A second machine can copy from the backup folder that `install --set-backup
//! local` makes (a git folder with no remote). It must not fail with raw git
//! text ("git branch --set-upstream-to=..."); now the folder is read as it is,
//! and a backup that cannot be reached is a plain sentence with the next step.
//!
//! Every run is in the shared sandbox (`common/sandbox.rs`), one home folder per machine.

mod common;
#[path = "common/layout.rs"]
mod layout;
#[path = "common/sandbox.rs"]
mod sandbox;

use sandbox::Sandbox;
use std::path::PathBuf;
use std::process::Output;

struct Machine {
    sandbox: Sandbox,
}

impl Machine {
    fn new() -> Self {
        Self { sandbox: Sandbox::new() }
    }
    fn db(&self) -> PathBuf {
        self.sandbox.db()
    }
    fn install(&self, args: &[&str]) -> Output {
        let cwd = tempfile::tempdir().unwrap();
        self.sandbox
            .command(env!("CARGO_BIN_EXE_install"))
            .current_dir(cwd.path())
            .args(args)
            .arg("--settings")
            .arg(self.sandbox.home().join("settings.json"))
            .arg("--db")
            .arg(self.db())
            .output()
            .unwrap()
    }
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn a_local_backup_folder_is_a_valid_source_for_a_copy() {
    let main = Machine::new();
    let copy = Machine::new();
    let first = main.install(&["--no-mcp"]);
    assert!(first.status.success(), "{}", said(&first));
    let backup = main.install(&["--set-backup", "local"]);
    assert!(backup.status.success(), "{}", said(&backup));
    let folder = main.db().parent().unwrap().join("backup-repo");
    assert!(folder.join(".git").exists(), "{}", said(&backup));

    let folder_text = folder.display().to_string();
    let made = copy.install(&["--copy-from", &folder_text, "--whole-memory"]);
    let text = said(&made);
    assert!(made.status.success(), "{text}");
    assert!(text.contains("made the copy from the backup"), "{text}");
    assert!(!text.contains("set-upstream-to") && !text.contains("git pull failed"), "{text}");
}

#[test]
fn a_backup_that_cannot_be_reached_is_a_plain_sentence_with_the_next_step() {
    let copy = Machine::new();
    let nowhere = copy.sandbox.home().join("no-such-backup");
    let made = copy.install(&["--copy-from", &nowhere.display().to_string(), "--whole-memory"]);
    let text = said(&made);
    assert!(!made.status.success(), "{text}");
    assert!(text.contains("could not be reached") && text.contains("Next step"), "{text}");
    assert!(!text.contains("fatal:") && !text.contains("git ls-remote"), "raw git text leaked: {text}");
    assert_eq!(text.matches("run the same command again").count(), 1, "the next step is given twice: {text}");
    assert!(!text.contains("README"), "a beginner has no README to open: {text}");
}
