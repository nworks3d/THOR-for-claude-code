//! Starting programs without a console window.
//!
//! A hook, a tool server or a scheduled task has no console of its own, and Windows then
//! gives every console program it starts (git, PowerShell, a THOR program) a window of its
//! own: a black box that flashes in front of whatever the person was doing. Every program
//! THOR starts goes through here. Elsewhere these functions change nothing.

use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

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

/// Make a Windows PowerShell (`powershell.exe`, version 5.1) that `command` starts find its own
/// modules, whatever started THOR.
///
/// A PowerShell 7 parent (`pwsh`, which a CI runner or a person's terminal may be) leaves its
/// module folders in `PSModulePath`. Windows PowerShell then finds PowerShell 7's own
/// `Microsoft.PowerShell.Utility` first, which it cannot load, and the cmdlets of that module
/// (`Get-FileHash`, `Invoke-WebRequest`, `Expand-Archive`) are "not recognized". With the variable
/// removed, PowerShell 5.1 builds its own default from the registry. Every `powershell.exe` THOR
/// starts goes through here.
pub fn windows_powershell_own_modules(command: &mut Command) -> &mut Command {
    command.env_remove("PSModulePath")
}

/// Start `command` without a console window, and let it outlive the program that starts it.
///
/// A hook is run by an assistant that waits for the end of its output pipes, not only for its
/// exit. On Windows a started program inherits every inheritable handle of its parent, whatever
/// it was given as its own input and output, so a program that outlives its hook would hold the
/// hook's pipes open and the hook would seem to run as long as it does (a hook that answered in 2
/// seconds seemed to take over a minute). The hook's own standard handles are therefore closed to
/// inheritance for the moment of the start, and given back as they were.
pub fn spawn_detached_without_console_window(command: &mut Command) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        let _guard = own_standard_handles_stay_ours();
        command.spawn()
    }
    #[cfg(not(windows))]
    command.spawn()
}

/// How a program run under a time limit ended.
pub enum Finished {
    Done(Output),
    /// It ran past the limit and was killed.
    TimedOut,
}

/// How often a waiting caller looks whether the program has finished.
const POLL_EVERY: Duration = Duration::from_millis(20);

/// Run `command` and wait at most `limit` for it, so a program that hangs cannot hold the
/// caller for ever. `stdin`, when given, is fed to it; both output pipes are read while it runs,
/// so a program that prints a lot cannot stall on a full pipe. The command's console window
/// setting is the caller's (`without_console_window`).
pub fn output_within(command: &mut Command, stdin: Option<Vec<u8>>, limit: Duration) -> std::io::Result<Finished> {
    let mut child = command
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let feeder = stdin.and_then(|bytes| {
        let mut pipe = child.stdin.take()?;
        Some(std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        }))
    });
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if let Some(feeder) = feeder {
                let _ = feeder.join();
            }
            let stdout = out.join().unwrap_or_default();
            let stderr = err.join().unwrap_or_default();
            return Ok(Finished::Done(Output { status, stdout, stderr }));
        }
        if started.elapsed() > limit {
            // The readers are not joined: a program the child started may still hold the pipes open.
            let _ = child.kill();
            let _ = child.wait();
            return Ok(Finished::TimedOut);
        }
        std::thread::sleep(POLL_EVERY);
    }
}

#[cfg(windows)]
extern "system" {
    fn GetHandleInformation(handle: *mut std::ffi::c_void, flags: *mut u32) -> i32;
    fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
}

#[cfg(windows)]
const HANDLE_FLAG_INHERIT: u32 = 1;

/// The standard handles this program had inheritable, until the guard is dropped.
#[cfg(windows)]
struct InheritanceGuard(Vec<*mut std::ffi::c_void>);

#[cfg(windows)]
fn own_standard_handles_stay_ours() -> InheritanceGuard {
    use std::os::windows::io::AsRawHandle as _;
    let handles = [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
    let mut changed = Vec::new();
    for handle in handles.into_iter().filter(|h| !h.is_null() && *h as isize != -1) {
        let mut flags = 0u32;
        // SAFETY: `handle` is one of this process's own standard handles; both calls only read or
        // set its inherit flag and touch no memory but `flags`.
        let was_inheritable = unsafe { GetHandleInformation(handle, &mut flags) } != 0 && flags & HANDLE_FLAG_INHERIT != 0;
        if was_inheritable && unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } != 0 {
            changed.push(handle);
        }
    }
    InheritanceGuard(changed)
}

#[cfg(windows)]
impl Drop for InheritanceGuard {
    fn drop(&mut self) {
        for handle in &self.0 {
            // SAFETY: the same handles, still open: they belong to this process's standard streams.
            unsafe { SetHandleInformation(*handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    /// How long the program the probe leaves running lives, in pings (about a second each).
    const LEFT_RUNNING_PINGS: &str = "9";

    /// Does nothing in a normal run. Started by the test below as a stand-in for a hook: it
    /// starts a program that outlives it, through `spawn_detached_without_console_window`,
    /// and returns at once.
    #[test]
    fn hook_probe() {
        if std::env::var_os("THOR_CORE_DETACH_PROBE").is_some() {
            let mut command = Command::new("ping");
            command.args(["-n", LEFT_RUNNING_PINGS, "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            // The program is left running on purpose: that is what the test is about.
            #[allow(clippy::zombie_processes)]
            spawn_detached_without_console_window(&mut command).unwrap();
        }
    }

    /// THE HOOK'S PIPES: whoever runs a hook reads its output until the pipe closes. A detached
    /// program that kept a copy of the pipe would make the hook seem to run as long as it does.
    #[test]
    fn a_detached_program_does_not_hold_its_starters_pipes_open() {
        let exe = std::env::current_exe().unwrap();
        let started = Instant::now();
        let out = Command::new(exe)
            .args(["--exact", "process::tests::hook_probe", "--nocapture"])
            .env("THOR_CORE_DETACH_PROBE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(started.elapsed() < Duration::from_secs(5), "the output pipes stayed open for {:?}", started.elapsed());
    }

    /// A PowerShell 7 module that exports `Get-FileHash` but cannot load in Windows PowerShell,
    /// first in `PSModulePath`: what a `pwsh` parent hands down.
    fn pwsh_style_module_path(root: &std::path::Path) -> std::ffi::OsString {
        let module = root.join("Microsoft.PowerShell.Utility");
        std::fs::create_dir_all(&module).unwrap();
        crate::file_write::write_in_one_piece(
            &module.join("Microsoft.PowerShell.Utility.psd1"),
            b"@{ GUID='1da87e53-152b-403e-98dc-74d7b4d63d59'; ModuleVersion='7.0.0.0'; PowerShellVersion='5.1'; CompatiblePSEditions=@('Core'); NestedModules=@('Microsoft.PowerShell.Commands.Utility.dll'); CmdletsToExport=@('Get-FileHash') }",
        )
        .unwrap();
        root.as_os_str().to_owned()
    }

    fn file_hash_works(module_path: &std::ffi::OsStr, own_modules: bool) -> bool {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", "(Get-FileHash -LiteralPath $env:ComSpec -Algorithm SHA256).Hash"]);
        command.env("PSModulePath", module_path);
        if own_modules {
            windows_powershell_own_modules(&mut command);
        }
        without_console_window(&mut command).output().unwrap().status.success()
    }

    /// A PowerShell 5.1 started under a `pwsh`-style module path loses its Utility cmdlets unless
    /// THOR removes that path for it.
    #[test]
    fn a_windows_powershell_under_a_pwsh_module_path_still_finds_its_cmdlets() {
        let folder = tempfile::tempdir().unwrap();
        let module_path = pwsh_style_module_path(folder.path());
        assert!(!file_hash_works(&module_path, false), "the probe module should shadow Get-FileHash, or this test proves nothing");
        assert!(file_hash_works(&module_path, true));
    }
}
