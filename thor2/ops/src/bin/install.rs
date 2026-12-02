//! CLI for `ops::install`: the whole setup in one command.
//!
//! It creates the store if there is not one yet, wires THOR's four hooks into
//! an agent's settings.json, registers the tool server the agent writes
//! through, and optionally gives the current folder its own memory scope.
//!
//! WHY ONE COMMAND AND NOT FOUR. Every step left to a person is a step that
//! gets skipped, and each of these fails QUIETLY when it is missing: no hooks
//! means the memory never speaks, no tool server means the agent can never
//! write anything down, no project marker means everything piles into the
//! shared memory every project sees. None of those announce themselves. The
//! only honest fix is to do them together and say plainly what happened.
//!
//! `--settings` and `--mcp-json` are paths this command WRITES to, so neither
//! is ever guessed: name them, or they are not touched. Everything else has a
//! default that can be worked out from where this binary is and where the
//! platform keeps per-user data.

use clap::Parser;
use std::path::Path;
use ops::githooks;
use ops::install::{
    check_registration, check_registration_at, default_data_dir, default_settings_path,
    default_user_mcp_path, ensure_store, install_hooks, install_tool_server, record_project_opened,
    record_topic_opened, register_command_for, topic_of, register_root_for, register_root_remote, seed_eval_command, seed_response_rulebook,
    seed_working_contract_at, standard_hooks, write_project_marker, EvalCommandOutcome, HookOutcome, HookSpec,
    MarkerOutcome, RegisterOutcome, RegisterRefusal, RulebookOutcome, ServerOutcome, StoreOutcome,
};
use std::path::PathBuf;
use std::process::ExitCode;

#[path = "install/cli.rs"]
mod cli;
#[path = "install/commands.rs"]
mod commands;
#[path = "install/copy_and_hooks.rs"]
mod copy_and_hooks;
#[path = "install/dispatch.rs"]
mod dispatch;
#[path = "install/register.rs"]
mod register;
#[path = "install/settings.rs"]
mod settings;
#[path = "install/switches.rs"]
mod switches;

use cli::*;
use commands::*;
use copy_and_hooks::*;
use dispatch::*;
use register::*;
use settings::*;
use switches::*;

#[cfg(test)]
#[path = "install/tests/mod.rs"]
mod tests;

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Every setting file this run writes is recorded as the installer's, so the next session start names
    // it neutrally instead of warning about a change nobody asked for (`serve::mode_files`).
    let switch = switch_of(&cli);
    let db = cli.db.clone().or_else(|| default_data_dir().map(|d| thor_core::app_data::resolve(&d.join("thor.db"))));
    let before = db.as_deref().map(serve::mode_files::snapshot);
    let code = run(cli);
    if let (Some(db), Some(before)) = (db.as_deref(), before.as_ref()) {
        serve::mode_files::record_installer_change(db, &switch, before);
    }
    code
}
