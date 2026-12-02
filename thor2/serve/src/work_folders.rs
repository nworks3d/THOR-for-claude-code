//! Two folders the owner may name, and what THOR does with them. Nothing here
//! is on until the owner names a folder, and nothing here ever deletes, moves
//! or writes inside either folder: THOR only reads them and says what it sees.
//!
//! 1. A TEMP-UNTIL-LIVE folder: one sub-folder per production, named
//!    `<YYYY-MM-DD>_<repo>_<subject>`, each with a `STATUS.txt` whose first
//!    line starts with `STATUS:`. A production whose first line starts with
//!    `STATUS: live` is finished and may be deleted by the owner. A production
//!    older than `temp_max_age_days` that is not live is also named. A session
//!    start says so at most once a day (`notices::due`).
//! 2. A TOOLS folder: one sub-folder per reusable helper tool, each with a
//!    `README.txt` (or `README.md`) whose first non-empty line says in one
//!    sentence what the tool does. Every session start hands the assistant
//!    that list, built from the folders themselves, so nobody maintains it
//!    and a helper that already exists is found before a new one is written.
//!    A tool folder with no README, a README with no first line, and loose
//!    script files directly in the tools folder are named once a day.
//!
//! The settings are one small file beside the store, `work-folders.json`, in
//! the pattern of every other setting there: a missing or malformed file
//! means silence.
//!
//! NETWORK SAFETY. Both folders may sit on a network share that is switched
//! off or unreachable, and a read of such a share can block for half a minute.
//! A session start must never wait for that, so every read of either folder
//! runs on a worker thread that is given `HOOK_READ_LIMIT` in total. On
//! timeout or error the temp notice is silent and the tools overview falls
//! back to the copy kept beside the store (marked with its date), or is
//! silent. The worker is simply left behind: the hook process ends right
//! after, and the operating system ends the thread with it.
//!
//! I/O and judgement are kept apart: `read_*` functions touch the disk and are
//! passed in as plain function pointers (`Readers`), everything else is pure
//! over what they return, so the slow-share path is tested with a reader that
//! sleeps.

use crate::{notices, store_dir, time};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ----------------------------------------------------------------- settings

mod settings;
mod temp;
mod tools;
mod cache_lines;
pub use settings::*;
pub use temp::*;
pub use tools::*;
pub use cache_lines::*;

/// The settings file beside the store.
pub const FILE: &str = "work-folders.json";
/// The tools overview, built once and kept until the folder changes.
pub const CACHE_FILE: &str = "tools-overview-cache.json";
/// How old a production may get before it is named, unless the file says other.
pub const DEFAULT_MAX_AGE_DAYS: i64 = 30;
/// All reads of both folders together, at a session start.
pub const HOOK_READ_LIMIT: Duration = Duration::from_millis(1500);
/// The same for `doctor`, which can afford to wait a little longer.
pub const DOCTOR_READ_LIMIT: Duration = Duration::from_secs(4);
/// The tools overview stays about this long, in bytes.
pub const OVERVIEW_BYTES: usize = 2000;
/// One tool's line is cut to about this many characters of its README line.
const SUMMARY_CHARS: usize = 100;
/// A name in a list is cut to this many characters.
const NAME_CHARS: usize = 60;
/// A list names at most this many folders, then says how many more.
const SHOWN_NAMES: usize = 4;
/// The notices are not about one project, so they share one rate-limit key.
const NOTICE_PROJECT: &str = "";
const TEMP_KIND: &str = "temp-until-live";
const TOOLS_CHECK_KIND: &str = "tools-check";
/// The file extensions that make a file a script (also for finding leftovers).
pub const SCRIPT_EXTENSIONS: [&str; 11] = ["py", "ps1", "psm1", "mjs", "cjs", "js", "ts", "sh", "bat", "cmd", "vbs"];
/// The README names a tool folder may carry, in the order they are tried.
const README_NAMES: [&str; 2] = ["README.txt", "README.md"];
const STATUS_FILE: &str = "STATUS.txt";
/// How much of a file is read to find its first line.
const FIRST_LINE_BYTES: u64 = 4096;

/// The one sentence that closes the tools overview.
pub const OVERVIEW_ADVICE: &str = "Look here before writing a new helper script; a new reusable helper gets its own folder here with a README whose first line says what it does.";

#[cfg(test)]
mod tests;
