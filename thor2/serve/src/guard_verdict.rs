//! The decision half of every PreToolUse guard, in one place: what the hook
//! refuses, and why, for one tool call against one store.
//!
//! WHY THIS IS ITS OWN MODULE. The three guards are not decided inside the
//! hook binary (`bin/serve.rs`), where nothing else could reach them. A rule's
//! trial at the moment it is written has to try exactly what the hook would do
//! with a call, and a second copy of the pipeline for the trial would drift
//! from the hook the first time either changed. So the pipeline lives here,
//! and the hook is one caller of it: `pre_tool` chains the arms in hook order,
//! and the hook itself keeps only what is not a decision - the once-per-session
//! markers that change a repeat's wording, the refusal record in the log
//! (`record_gate`), the staleness sidecar, and the JSON it prints.
//!
//! NOTHING HERE WRITES. Every function reads the store and the files a check
//! names, and returns. A refusal comes back as a [`Verdict`] worded exactly as
//! a first attempt reads; the hook turns it into a repeat's wording when its
//! marker says so. The candidate pools the arms fetched come back beside the
//! verdict ([`Pools`]) - the hook records staleness from the SAME pools the
//! decision was made on, never from a second fetch - and they come back
//! whether or not anything was refused, because staleness is recorded on
//! every call that reaches an arm, refused or not.
//!
//! HOOK ORDER (`pre_tool`). The file write first (`file_write`: an Edit/Write
//! carrying content), then the command (`command`: shell writes, then a
//! forbidden literal in the command itself), then `requires` (the one arm that
//! catches an omission). The first arm with a refusal wins and the rest do not
//! run. In every real payload the first two never overlap (a Write/Edit
//! carries a file path and no command, a Bash call the opposite), so the order
//! between them only matters for a hand-built payload, where the older,
//! file-based guard keeps its precedence. `requires` runs last so an actual
//! forbidden fragment - the more specific complaint - still wins.
//!
//! None of these arms is gated on whether the call comes from a subagent: they
//! judge the write or command about to happen, never a stated decision, and a
//! subagent's write can break an anchored rule exactly as easily as the main
//! session's.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use thor_core::event_store::EventStore;

use crate::absent_guard;
use crate::input::{self, ServeInput, ShellWriteEffect};
use crate::live::{self, LiveItem};
use crate::project;
use crate::rank::{self, RankedItem};
use crate::shell::{self, Segment};
use model::item::TargetKind;

mod entry;
mod projects;
mod live_pool;
mod paths;
pub use entry::*;
pub use projects::*;
pub use live_pool::*;
pub(crate) use paths::*;

/// One refusal, as it reads on a first attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The rule the refusal names, read back out of its own wording
    /// (`absent_guard::rule_id_of`). A repeat's wording keeps the first line,
    /// so this is the same id either way.
    pub rule_id: Option<String>,
    /// The refusal as the guard words it on a first attempt.
    pub reason: String,
    /// What the refusal is filed under in the log: the file for a file write,
    /// the command for a shell call, and for `requires` the command, or the
    /// bare tool name when the call carries no command.
    pub target: String,
    /// Which once-per-session marker decides whether this is a repeat, and
    /// under which key. `None`: the refusal reads the same every time.
    pub repeat: Option<RepeatKey>,
}

/// The marker a refusal is remembered in, with the attempt's key
/// (`absent_guard::attempt_key`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatKey {
    /// The file guard's marker (`absent_guard::default_marker_path`): the file
    /// plus the text the call carries.
    File(String),
    /// The command guard's marker (`absent_guard::default_command_marker_path`):
    /// the matched anchor plus the command.
    Command(String),
}

/// The candidate pools the arms fetched, handed back for the staleness
/// sidecar. An arm that never got as far as fetching leaves its pool `None`,
/// and the hook then records nothing for it - exactly as when the hook
/// decided these itself.
#[derive(Default)]
pub struct Pools {
    pub file: Option<FilePools>,
    pub command: Option<CommandPool>,
}

/// The file arm's two pools: the kind-narrowed location pool (also the
/// directory-content and must-remain arms' pool) and the ranked content pool.
pub struct FilePools {
    pub file_path: String,
    pub location: Vec<LiveItem>,
    pub ranked: Vec<RankedItem>,
}

/// The command arm's pool, with no project scope applied (each segment is
/// scoped on its own, inside the decision): whether an anchor has rotted is
/// true of the store, not of which checkout happens to be asking. The call's
/// segments come back with it, so the staleness sidecar reads the same reach.
pub struct CommandPool {
    pub command: String,
    pub items: Vec<LiveItem>,
    pub segments: Vec<Segment>,
}

/// A call that carries a command, cut ONCE into the simple commands it runs
/// (`shell::segments`, in the dialect of its tool), with the project each of
/// them runs in (`segment_projects`). Every arm reads this one cut.
pub struct Call {
    pub segments: Vec<Segment>,
    pub projects: Vec<Option<String>>,
}

impl Call {
    /// The call `tool_input` carries, or `None` when it carries no command.
    pub fn of(
        live: &Live,
        tool_name: &str,
        tool_input: Option<&Value>,
        project: Option<&str>,
        cwd: Option<&Path>,
    ) -> Option<Call> {
        let command = absent_guard::proposed_command(tool_input)?;
        let segments = shell::call_segments(tool_name, command);
        let projects = segment_projects(live, &segments, cwd, project);
        Some(Call { segments, projects })
    }
}

/// What came of one call: the refusal, if any, and the pools behind it.
#[derive(Default)]
pub struct Judgement {
    pub verdict: Option<Verdict>,
    pub pools: Pools,
    /// Why the memory could not be read while this call was judged, when it could not: no rule
    /// was checked, so the call is not refused (only a rule whose check ran may refuse) but the
    /// caller must say so loudly.
    pub unreadable: Option<String>,
}

#[cfg(test)]
mod judged_path_tests;

#[cfg(test)]
mod unreadable_tests;

#[cfg(test)]
mod tool_input_values_tests;

#[cfg(test)]
mod field_token_shape_tests;
