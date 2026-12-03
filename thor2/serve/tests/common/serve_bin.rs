//! The `serve` program, started in the sandbox.

use std::process::Command;

pub fn serve_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_serve"));
    crate::common::apply_sandbox(&mut command);
    command
}
