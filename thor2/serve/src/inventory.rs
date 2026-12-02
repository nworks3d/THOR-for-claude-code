//! `serve inventory`: a read-only look at the earlier Claude Code sessions on
//! this computer - which folder each ran in, what it was about, and which
//! files it wrote where - so the assistant can propose to put it in order
//! (one fixed folder per subject, with its own memory).
//!
//! WHY IT EXISTS. A first-time user's first complaint was that Claude "puts
//! everything randomly everywhere": files in the home folder, on the Desktop,
//! in Downloads, and a pile of old conversations nobody can find again. The
//! assistant cannot propose an order without seeing that pile, and reading raw
//! transcripts costs far too much, so this module boils each session down to a
//! few lines and `digest` boils one session down to something cheap to read.
//!
//! Claude Code keeps every session as a JSON-lines file under
//! `~/.claude/projects/<encoded folder>/<session id>.jsonl`. Each line has a
//! `type` (user, assistant, system, summary, ...), a `cwd`, a `timestamp` and
//! a `sessionId`; an assistant line carries `message.content[]` items, and a
//! `tool_use` item names the tool and its `input` (Write and Edit carry
//! `input.file_path`). Nothing here ever writes anywhere, and a line that does
//! not parse is skipped, never an error: a transcript is somebody else's file.
//!
//! The wording of what is printed is for the ASSISTANT to read; the person
//! sees only what the assistant makes of it.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod places;
mod sessions;
mod snapshot;
mod render;
pub use places::*;
pub use sessions::*;
pub use snapshot::*;
pub use render::*;

/// At most this many sessions are listed; the rest are counted.
pub const MAX_SESSIONS: usize = 40;
/// At most this many written files are listed per session (and loose files).
pub const MAX_FILES: usize = 30;
/// A first prompt is cut at this many characters.
pub const PROMPT_CHARS: usize = 200;
/// Each prompt or reply in a digest is cut at this many characters.
pub const DIGEST_ITEM_CHARS: usize = 600;
/// A digest stops at about this many characters.
pub const DIGEST_CHARS: usize = 20_000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WrittenFile {
    pub path: String,
    pub exists: bool,
    /// The file sits in a Claude desktop app scratch workspace, a temporary
    /// place the app may clean up.
    pub at_risk: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub session_id: String,
    /// The transcript file, for `inventory --digest`.
    pub file: String,
    pub first: String,
    pub last: String,
    pub prompts: usize,
    pub first_prompt: String,
    pub files: Vec<WrittenFile>,
    pub files_left_out: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderInfo {
    pub folder: String,
    pub folder_exists: bool,
    /// A git repository, or already a THOR project or topic folder.
    pub ordered: bool,
    /// Why it is not in order: "home folder", "Desktop", "no project", ...
    pub why_not_ordered: Option<String>,
    /// The conversations ran in the desktop app's scratch workspace ("No
    /// folder" in its sidebar).
    pub without_folder: bool,
    /// A conversation without a folder that wrote no file that still exists:
    /// there is nothing to move out of the temporary workspace, so it does
    /// not stand in the way of "nothing to order". It stays in the listing
    /// because what it taught can still be stored. Always false for a
    /// folder that is not a temporary workspace.
    pub nothing_to_move: bool,
    pub sessions: Vec<SessionInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub sessions_found: usize,
    pub sessions_left_out: usize,
    pub sessions_left_out_unordered: usize,
    pub sessions_left_out_ordered: usize,
    pub folders: Vec<FolderInfo>,
    /// Files sessions wrote straight into the home folder, Desktop,
    /// Documents or Downloads.
    pub loose_files: Vec<WrittenFile>,
    pub loose_files_left_out: usize,
    /// Files that were loose when THOR was installed (the snapshot beside the
    /// store), are gone now, and are in no tidy undo log: someone moved or
    /// deleted them behind the tidy step's back. They stay listed, and they
    /// stand in the way of "nothing to order". Empty without a snapshot.
    #[serde(default)]
    pub vanished: Vec<String>,
    /// The snapshot is there but cannot be read, so which files vanished is unknown. Like a
    /// vanished file it stands in the way of "nothing to order".
    #[serde(default)]
    pub snapshot_unreadable: bool,
}

// ------------------------------------------------------------------ places

// Two different questions are asked of a path, and they are kept apart on purpose:
//
// 1. IDENTITY of a whole path: is this folder the home folder, is this file inside
//    that target, is this the path the snapshot named. That follows the system:
//    case does not matter on Windows, and not for any path that starts with a
//    drive letter (`C:/...`) wherever the program runs; on Linux and macOS a
//    path without a drive letter is case-sensitive (two names that differ in
//    case are two folders). This is `norm` / `norm_with`.
// 2. RECOGNISING a name or a pattern inside a path: the broad folder names
//    (Desktop, Documents...), OneDrive, AppData/Local/Temp, claude/scratchpad,
//    scratch-workspaces, Program Files. These are names Windows and the apps
//    write in their own case ("AppData", "Program Files"), and a person's
//    transcript can come from another machine, so they are matched
//    case-insensitively on EVERY system. That is `pattern_form`.
//
// Mixing the two (lower-casing only on Windows and then matching lower-case
// names) is what broke the Linux build of 2.6.12.

#[cfg(test)]
mod tests;
