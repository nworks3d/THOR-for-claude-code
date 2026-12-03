//! The `backfill_teeth` program, started in the sandbox.

use std::process::Command;

pub fn backfill_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_backfill_teeth"));
    crate::common::apply_sandbox(&mut command);
    command
}
