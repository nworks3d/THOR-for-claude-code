//! Starting programs without a console window.
//!
//! A hook, a tool server or a scheduled task has no console of its own, and Windows then
//! gives every console program it starts (git, PowerShell, a THOR program) a window of its
//! own: a black box that flashes in front of whatever the person was doing. Every program
//! THOR starts goes through here. Elsewhere these functions change nothing.

use std::process::Command;

/// The Windows process-creation flag that starts a console program without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The Windows process-creation flag that lets a child outlive the program that started it.
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// Start `command` without a console window.
pub fn without_console_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Start `command` without a console window, and let it outlive the program that starts it.
pub fn detached_without_console_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    command
}
