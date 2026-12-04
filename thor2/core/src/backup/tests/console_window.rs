#[cfg(windows)]
use super::*;

// --------------------------------------- no console window on Windows

/// Every program the backup module starts goes through `command`, which hides
/// the console window on Windows; no backup file may start one anywhere else.
#[test]
fn every_program_this_file_starts_goes_through_the_one_place_that_hides_the_window() {
    let production = [
        include_str!("../export.rs"),
        include_str!("../git.rs"),
        include_str!("../lock.rs"),
        include_str!("../mod.rs"),
        include_str!("../restore.rs"),
        include_str!("../run.rs"),
        include_str!("../target.rs"),
    ]
    .join("\n");
    assert_eq!(
        production.matches("Command::new(").count(),
        1,
        "start programs with `command(...)`, which hides the console window on Windows"
    );
    assert!(production.contains("fn command("), "the one place that starts a program is gone");
}

#[cfg(windows)]
extern "system" {
    fn GetConsoleWindow() -> *mut std::ffi::c_void;
}

/// Does nothing in a normal run. Started by the test below, it says whether
/// this very process has a console window.
#[cfg(windows)]
#[test]
fn console_probe() {
    if std::env::var_os("THOR_CORE_CONSOLE_PROBE").is_some() {
        let has_window = !unsafe { GetConsoleWindow() }.is_null();
        println!("CONSOLE:{}", if has_window { "yes" } else { "no" });
    }
}

#[cfg(windows)]
#[test]
fn a_program_started_through_command_has_no_console_window() {
    let exe = std::env::current_exe().unwrap();
    let out = command(&exe)
        .args(["--exact", "backup::tests::console_window::console_probe", "--nocapture"])
        .env("THOR_CORE_CONSOLE_PROBE", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("CONSOLE:no"), "the child had a console window: {said}");
}
