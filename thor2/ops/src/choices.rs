//! The owner's recorded NOs: the three things the installer wires by default
//! that a person can say no to (the connections with Claude Code, the git
//! helpers, the reply rules). The choice is a small file beside the memory
//! (`install-choices.json`), written ONLY by `install --set-connections`,
//! `--set-git-hooks` and `--set-reply-rules`, so an assistant never edits a
//! settings file by hand to say no.
//!
//! WHY IT EXISTS. Without a record, the next plain installer run wired
//! everything again (a person who said no got the connections back), and
//! doctor called the no a PROBLEM. A recorded no is respected by every later
//! installer run, and doctor reports it as the person's choice.

use std::path::{Path, PathBuf};

/// The file beside the memory.
pub const FILE: &str = "install-choices.json";

/// One thing a person can say no to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// THOR's four connections in Claude Code's settings.
    Connections,
    /// The machine-wide git helpers (code index refresh and the video and size check).
    GitHooks,
    /// The reply rulebook as a whole.
    ReplyRules,
}

impl Choice {
    fn key(self) -> &'static str {
        match self {
            Choice::Connections => "connections",
            Choice::GitHooks => "git_hooks",
            Choice::ReplyRules => "reply_rules",
        }
    }

    /// The switch that changes it again, for a plain line.
    pub fn switch(self) -> &'static str {
        match self {
            Choice::Connections => "--set-connections",
            Choice::GitHooks => "--set-git-hooks",
            Choice::ReplyRules => "--set-reply-rules",
        }
    }

    /// What it is, in words a person knows.
    pub fn words(self) -> &'static str {
        match self {
            Choice::Connections => "the connection between THOR and Claude Code",
            Choice::GitHooks => "THOR's helpers in git",
            Choice::ReplyRules => "the reply rules",
        }
    }
}

fn path_of(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

type Choices = serde_json::Map<String, serde_json::Value>;

/// The recorded choices: empty when there is no file, an error when it exists but cannot be
/// read as a JSON object. The file is never set aside or rewritten here: it holds a person's
/// own no, and a damaged one must stay where it is until somebody looks at it.
fn read(db: &Path) -> std::io::Result<Choices> {
    let text = match std::fs::read_to_string(path_of(db)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Choices::new()),
        Err(e) => return Err(e),
    };
    serde_json::from_str::<serde_json::Value>(thor_core::json_config::strip_bom(&text))
        .ok()
        .and_then(|value| value.as_object().cloned())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} is damaged", path_of(db).display())))
}

/// Whether the person said no to this one. A file that cannot be read counts as a no for every
/// choice: a recorded no is never turned back into the default by damage (`is_damaged` says so).
pub fn is_off(db: &Path, choice: Choice) -> bool {
    match read(db) {
        Ok(map) => map.get(choice.key()).and_then(|v| v.as_str()) == Some("off"),
        Err(_) => true,
    }
}

/// Whether the record of choices exists but cannot be read.
pub fn is_damaged(db: &Path) -> bool {
    read(db).is_err()
}

/// Record the choice. `on` removes the record, so the file only ever holds noes. Refused, with
/// nothing written, while the file is damaged.
pub fn set(db: &Path, choice: Choice, on: bool) -> std::io::Result<()> {
    let path = path_of(db);
    let lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&path));
    if !lock.is_taken() {
        return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, format!("{} is being changed by another program", path.display())));
    }
    let mut map = read(db)?;
    if on {
        map.remove(choice.key());
    } else {
        map.insert(choice.key().to_string(), serde_json::Value::String("off".to_string()));
    }
    if map.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(map)).map_err(std::io::Error::other)? + "
";
    // A person's own no: flushed to the disk, so a power loss cannot turn it back into the default.
    serve::store_dir::write_durable(&path, text)
}

/// The one plain line an installer run prints instead of wiring something the
/// person said no to.
pub fn respected_line(choice: Choice) -> String {
    format!(
        "= you chose no for {}, so it was left off; to switch it on again the assistant runs install {} on",
        choice.words(),
        choice.switch()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_no_is_recorded_and_a_yes_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(!is_off(&db, Choice::Connections));
        set(&db, Choice::Connections, false).unwrap();
        set(&db, Choice::ReplyRules, false).unwrap();
        assert!(is_off(&db, Choice::Connections) && is_off(&db, Choice::ReplyRules) && !is_off(&db, Choice::GitHooks));
        set(&db, Choice::Connections, true).unwrap();
        assert!(!is_off(&db, Choice::Connections) && is_off(&db, Choice::ReplyRules));
        set(&db, Choice::ReplyRules, true).unwrap();
        assert!(!dir.path().join(FILE).exists(), "no noes left, no file left");
    }

    /// A damaged file must not turn a recorded no back into the default, and a change is
    /// refused rather than written over it.
    #[test]
    fn a_damaged_file_keeps_every_no_and_refuses_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        std::fs::write(dir.path().join(FILE), "{ not json").unwrap();
        assert!(is_damaged(&db));
        assert!(is_off(&db, Choice::GitHooks), "the unreadable record is not read as a yes");
        assert!(set(&db, Choice::GitHooks, true).is_err());
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap(), "{ not json", "nothing was written over it");
    }
}
