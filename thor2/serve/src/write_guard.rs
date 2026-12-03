//! THE FILES ONLY CLAUDE CODE AND THOR WRITE (always on, no rule in the memory).
//!
//! The owner's words are read from Claude Code's saved conversation, and THOR keeps its
//! own memory, state files and programs in folders of its own. If an assistant could write
//! into those it could forge what the owner said, or change the guard that watches it. So the
//! PreToolUse hook refuses, with nothing done, a call that WRITES to
//!
//! (a) a saved conversation: a `.jsonl` file under the `projects` folder of Claude Code's
//!     folder (the home folder's `.claude`, or `CLAUDE_CONFIG_DIR`);
//! (b) THOR's memory file or any file in the folder it lives in;
//! (c) THOR's own programs (the folder the running program sits in).
//!
//! Covered: the Write, Edit, MultiEdit and NotebookEdit tools, and shell commands (Bash and
//! PowerShell) in which such a path is the TARGET of a write: a redirect into it, tee, cp / mv /
//! Copy-Item / Move-Item onto it (a mv or Move-Item OUT of it removes it too), rm / del /
//! Remove-Item, Set-Content, Add-Content, Out-File, Clear-Content, sed -i, truncate, and
//! `git checkout --` or `git restore` of it. Reading these files, and copying them elsewhere,
//! stays free. Paths compare without regard to case and with either slash, `~` and the usual
//! home variables are expanded, `..` is resolved, a trailing dot or `::$DATA` is dropped, and a
//! `\\localhost\c$` share or an 8.3 short name is read as the path it stands for. Trees copied or
//! extracted into these folders, wildcard and piped deletes and `-EncodedCommand` are read too
//! (`docs/WHAT-THOR-DOES.md`, D7b). A shell can build a path at run time (a variable, a command
//! substitution, a script file that writes it, `eval`, a link made in an earlier step): that
//! cannot be seen here, and this guard does not claim to see it. THOR's own programs and the installer are not hooked,
//! so they are not affected.

use std::path::{Path, PathBuf};

mod forms;
mod interp;

mod protected;
mod tokenizer;
mod command;
mod listing;
mod segment;
mod tools;

/// How many shells, substitutions and blocks deep a command is read. A command nested deeper is
/// refused: what lies below the cap cannot be seen, and an unseen write must not pass.
pub(crate) const MAX_NESTING_DEPTH: usize = 4;

/// The tool-input fields that name a file a tool writes to, across the file tools Claude Code and
/// the servers it talks to use (`file_path` for Edit and Write, `notebook_path` for notebooks, the
/// camel-case spellings of the same, and the generic `path`, `destination` and `target_path` of
/// other servers' file writers). A field outside this list is not read as a path.
const PATH_FIELDS: [&str; 7] = ["file_path", "filePath", "notebook_path", "notebookPath", "path", "destination", "target_path"];

/// The words that make a tool's own name say it changes a file: a tool whose name holds one is
/// refused on a protected path it is given, and one whose name holds none (Read, Grep, a search)
/// is never refused on its path fields.
const CHANGES: [&str; 14] =
    ["write", "edit", "create", "save", "append", "delete", "remove", "move", "rename", "replace", "patch", "put", "upload", "copy"];

pub use protected::*;
pub(crate) use tokenizer::*;
pub(crate) use command::*;
pub(crate) use listing::*;
pub(crate) use segment::*;
pub(crate) use tools::*;

/// The one plain refusal.
fn refusal_text() -> String {
    "[THOR] That would change a file that only Claude Code and THOR write (a saved conversation, THOR's memory or its \
     own files, or THOR's programs), so nothing was done. Do not look for another way to write it. Reading these files, \
     or copying them somewhere else, is fine. To change one of THOR's settings use the matching option of the install \
     program (its --help lists them). If the change is really needed, tell the person in one plain sentence what and \
     why, and let them do it themselves."
        .to_string()
}

/// The hook's refusal of a call that writes to a protected file, or `None`.
///
/// `cwd` is the folder the call works in: a relative path is read against it, and a `cd` inside a
/// command moves it.
pub fn refusal(
    protected: &Protected,
    tool_name: &str,
    tool_input: Option<&serde_json::Value>,
    cwd: Option<&str>,
) -> Option<String> {
    writes_protected(protected, tool_name, tool_input, cwd).then(refusal_text)
}

/// Whether the call writes to a protected file (the test `refusal` is built on).
pub fn writes_protected(
    protected: &Protected,
    tool_name: &str,
    tool_input: Option<&serde_json::Value>,
    cwd: Option<&str>,
) -> bool {
    let Some(input) = tool_input else { return false };
    let cwd = cwd.map(fold).filter(|c| is_absolute(c));
    let cwd = cwd.as_deref();
    let names_a_protected_file = || {
        PATH_FIELDS.iter().any(|k| input.get(k).and_then(|v| v.as_str()).is_some_and(|p| protected.protects(p, cwd)))
    };
    let lower = tool_name.to_ascii_lowercase();
    match lower.as_str() {
        "edit" | "write" | "multiedit" | "notebookedit" => names_a_protected_file(),
        // THOR's own tools write the memory through the tool server, never a file of their own.
        _ if lower.starts_with("mcp__thor__") => false,
        // EVERY OTHER TOOL, not only Bash and PowerShell: the same
        // command through a terminal tool, a monitor or another server's file writer must not pass.
        // A tool that takes a `command` runs it in a shell, whatever the tool is called. A tool
        // whose own name says it changes a file is a file write on the path it is given; a tool
        // that only reads (Read, Grep, a search) is never refused here.
        _ => {
            input.get("command").and_then(|v| v.as_str()).is_some_and(|c| command_writes_protected(protected, c, cwd, 0))
                || (tool_changes_a_file(&lower) && names_a_protected_file())
        }
    }
}

/// Whether a tool's own name says it changes a file: the last part of the name (after the
/// server prefix of an `mcp__server__tool` name) holds a word for writing, moving or deleting.
fn tool_changes_a_file(lower_name: &str) -> bool {
    let own = lower_name.rsplit("__").next().unwrap_or(lower_name);
    own.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| CHANGES.iter().any(|change| word.starts_with(change)))
}

#[cfg(test)]
mod tests;
