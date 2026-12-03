//! Installs THOR's hooks into an agent's `settings.json`: SessionStart,
//! PreToolUse, UserPromptSubmit and Stop (`CONNECTION_EVENTS`), each pointing at the same `serve hook`
//! command (see `serve/src/bin/serve/hook_entry.rs`'s `cmd_hook`, which branches on the
//! payload's own `hook_event_name`).
//!
//! Non-negotiables (all enforced structurally, not by convention): a back-up is written before anything else touches the file; the
//! file must already be valid JSON or the whole run refuses (never silently
//! starts a fresh settings file over a file the agent could not parse); a
//! second run adds nothing that is already there; and any hook this tool did
//! not put there is never touched, moved, or removed - only appended past.

use serde_json::{json, Value};
use serve::respond;
use std::fs;
use std::path::{Path, PathBuf};
use model::store::{SystemActor, INSTALLER_ACTOR};
use thor_core::event_store::EventStore;
/// The command a reader runs to register a checkout, always naming the store
/// (`--db`) - the one definition, in `model::store` so `serve` and `mcp` can
/// print it too (neither can depend on this crate).
pub use model::store::register_command_for;

/// THOR's installer, as the actor its own writes carry - the only writer the
/// store lets touch a project record (`model::store::fence`).
fn installer() -> SystemActor {
    SystemActor::new(INSTALLER_ACTOR)
}

mod config_edit;
mod contract_notes;
mod bug_mode;
mod eval_command;
mod hooks;
mod note_switches;
mod paths;
mod project_marker;
mod registration;
mod seeding;
mod starter_pack;
mod store_and_rulebook;
mod tool_server;

pub(crate) use config_edit::{edit_config_file, Edit};
pub use bug_mode::*;
pub use contract_notes::*;
pub use eval_command::*;
pub use hooks::*;
pub use note_switches::*;
pub use paths::*;
pub use project_marker::*;
pub use registration::*;
pub use seeding::*;
pub use starter_pack::*;
pub use store_and_rulebook::*;
pub use tool_server::*;

#[cfg(test)]
mod tests;
