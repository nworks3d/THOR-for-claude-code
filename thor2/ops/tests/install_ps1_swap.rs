//! 4.6: install.ps1 never leaves a half unpacked folder.
//!
//! WHY. The script used to unpack the download straight over the earlier
//! install. Claude Code keeps THOR's note-saving program running while it is
//! open, Windows will not replace a running program, and `Expand-Archive -Force`
//! stopped at that one file with the others already replaced: a folder holding
//! programs of two versions that do not fit together, and an error that never
//! said which program was in the way or what to do. Now the download is
//! unpacked BESIDE the folder and swapped in only when it is whole, and a file
//! in use is named, with the steps to take.
//!
//! These tests run the REAL script (windowless Windows PowerShell) against a
//! release folder they build themselves: a zip and its checksum, handed over as
//! a file address through THOR_RELEASE_BASE, with THOR_NO_SETUP=1 so that THOR's
//! own setup does not run and nothing outside the test's own folders is touched.
//! The program that is "running" is a copy of a Windows tool (ping) under the
//! name of one of THOR's programs.

#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
const ASSET: &str = "thor2-windows-x86_64.zip";
const PROGRAMS: [&str; 4] = ["doctor.exe", "install.exe", "mcp.exe", "serve.exe"];

/// Packs the files of the fake release into the zip and writes its checksum file.
const PACK: &str = "$ErrorActionPreference = 'Stop'; \
    Compress-Archive -Path (Join-Path $env:THOR_TEST_FILES '*') -DestinationPath $env:THOR_TEST_ZIP -Force; \
    $h = (Get-FileHash -LiteralPath $env:THOR_TEST_ZIP -Algorithm SHA256).Hash; \
    Set-Content -LiteralPath ($env:THOR_TEST_ZIP + '.sha256') -Value ($h + '  ' + (Split-Path $env:THOR_TEST_ZIP -Leaf)) -Encoding ascii";

/// Writes the checksum file for a zip that is already there.
const CHECKSUM_ONLY: &str = "$ErrorActionPreference = 'Stop'; \
    $h = (Get-FileHash -LiteralPath $env:THOR_TEST_ZIP -Algorithm SHA256).Hash; \
    Set-Content -LiteralPath ($env:THOR_TEST_ZIP + '.sha256') -Value ($h + '  ' + (Split-Path $env:THOR_TEST_ZIP -Leaf)) -Encoding ascii";

/// Runs the script and prints what it said, an error included, as plain text.
const RUN: &str = "try { & $env:THOR_TEST_SCRIPT; exit 0 } catch { [Console]::Out.WriteLine($_.Exception.Message); exit 1 }";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("install.ps1")
}

/// The script installs git and the C++ runtime when they are missing. A test must
/// not install software, so on a machine that lacks either it does not run.
fn machine_is_ready() -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let system = Path::new(&root).join("System32");
    let runtime = ["vcruntime140.dll", "msvcp140.dll"].iter().all(|f| system.join(f).exists());
    let git = Command::new("git")
        .arg("--version")
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !(runtime && git) {
        eprintln!("skipped: git or the C++ runtime is missing here, and the script would install it");
    }
    runtime && git
}

fn powershell(command: &str, envs: &[(&str, &OsStr)]) -> Output {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", command]);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.creation_flags(NO_WINDOW).output().expect("Windows PowerShell can be started")
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// `<root>/release/` with the zip and its checksum. Every program in it holds
/// `<marker>-<its name>`, so a test can tell which version it is looking at.
fn build_release(root: &Path, marker: &str) -> PathBuf {
    let files = root.join("release-files");
    std::fs::create_dir_all(&files).unwrap();
    for name in PROGRAMS {
        std::fs::write(files.join(name), format!("{marker}-{name}")).unwrap();
    }
    let release = root.join("release");
    std::fs::create_dir_all(&release).unwrap();
    let zip = release.join(ASSET);
    let out = powershell(PACK, &[("THOR_TEST_FILES", files.as_os_str()), ("THOR_TEST_ZIP", zip.as_os_str())]);
    assert!(out.status.success(), "could not build the test release: {}", text(&out));
    release
}

/// A release whose zip is not a zip (but whose checksum is right, so the script
/// gets as far as unpacking it).
fn build_broken_release(root: &Path) -> PathBuf {
    let release = root.join("release");
    std::fs::create_dir_all(&release).unwrap();
    let zip = release.join(ASSET);
    std::fs::write(&zip, "this is not a zip file").unwrap();
    let out = powershell(CHECKSUM_ONLY, &[("THOR_TEST_ZIP", zip.as_os_str())]);
    assert!(out.status.success(), "could not write the checksum: {}", text(&out));
    release
}

fn file_url(folder: &Path) -> String {
    format!("file:///{}", folder.to_string_lossy().replace('\\', "/").replace(' ', "%20"))
}

/// Runs install.ps1 for `home` against `release`. Returns whether it succeeded and
/// everything it said.
fn run_install(root: &Path, home: &Path, release: &Path) -> (bool, String) {
    let temp = root.join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let url = file_url(release);
    let script = script();
    let out = powershell(
        RUN,
        &[
            ("THOR_TEST_SCRIPT", script.as_os_str()),
            ("THOR_HOME", home.as_os_str()),
            ("THOR_RELEASE_BASE", OsStr::new(&url)),
            ("THOR_NO_SETUP", OsStr::new("1")),
            ("TEMP", temp.as_os_str()),
            ("TMP", temp.as_os_str()),
        ],
    );
    (out.status.success(), text(&out))
}

/// An earlier install: every program holds `old-<its name>`, plus a file of the
/// person's own that is not part of THOR.
fn earlier_install(home: &Path) {
    std::fs::create_dir_all(home).unwrap();
    for name in PROGRAMS {
        std::fs::write(home.join(name), format!("old-{name}")).unwrap();
    }
    std::fs::write(home.join("notes.txt"), "mine").unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn script_temp_left_in(root: &Path) -> Vec<String> {
    names_in(&root.join("temp")).into_iter().filter(|n| n.starts_with("thor-install-")).collect()
}

/// A child process that is stopped when dropped, so a failing test does not
/// leave it behind (only this one process, by its own handle).
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn started(mut command: Command) -> Guard {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .expect("start the stand-in process");
    std::thread::sleep(Duration::from_millis(700));
    assert!(child.try_wait().unwrap().is_none(), "the stand-in process ended at once, so it is not running");
    Guard(child)
}

/// A program of the earlier install that is running: a copy of a Windows tool
/// that keeps running for a while, under the name of one of THOR's programs.
fn start_running_program(at: &Path) -> Guard {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    std::fs::copy(Path::new(&system).join("System32").join("PING.EXE"), at).expect("copy the stand-in program");
    let mut command = Command::new(at);
    command.args(["-n", "120", "127.0.0.1"]);
    started(command)
}

/// Something that works IN the folder (its working folder is there), as a window
/// or a terminal open in it would: no file of THOR's is in use, but the folder
/// itself cannot be renamed.
fn start_working_in(folder: &Path) -> Guard {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 120"]).current_dir(folder);
    started(command)
}

#[test]
fn a_program_in_use_stops_the_install_with_nothing_changed_and_a_rerun_after_closing_it_works() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    let running = start_running_program(&home.join("mcp.exe"));
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the install went on although a program of the earlier install is running:\n{said}");
    assert!(said.contains("mcp.exe"), "the message does not name the program that is in use:\n{said}");
    assert!(said.contains("Close Claude Code completely"), "the message does not say what to do:\n{said}");
    assert!(said.contains("Nothing was changed"), "the message does not say that nothing was changed:\n{said}");
    for name in ["doctor.exe", "install.exe", "serve.exe"] {
        assert_eq!(read(&home.join(name)), format!("old-{name}"), "{name} was replaced although the install stopped:\n{said}");
    }
    assert_eq!(read(&home.join("notes.txt")), "mine");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the earlier one:\n{said}");
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");

    // The person closes Claude Code, and the same command is run again.
    drop(running);
    std::thread::sleep(Duration::from_millis(600));
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the install still stops after the program was closed:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(read(&home.join("notes.txt")), "mine");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the new one:\n{said}");
}

#[test]
fn a_folder_somebody_is_working_in_stops_the_install_with_nothing_changed() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    let working = start_working_in(&home);
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the install went on although something is working in the folder:\n{said}");
    assert!(said.contains("something is using the folder"), "the message does not say what is in the way:\n{said}");
    assert!(said.contains("Close Claude Code completely"), "the message does not say what to do:\n{said}");
    assert!(said.contains("Nothing was changed"), "the message does not say that nothing was changed:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("old-{name}"), "{name} was touched although the install stopped:\n{said}");
    }
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the earlier one:\n{said}");
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");

    drop(working);
    std::thread::sleep(Duration::from_millis(600));
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the install still stops after the folder was free:\n{said}");
    assert_eq!(read(&home.join("install.exe")), "new-install.exe", "{said}");
}

#[test]
fn a_folder_that_is_a_link_to_another_folder_is_said_plainly_and_not_replaced() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("where").join("real");
    let home = root.path().join("where").join("thor2");
    earlier_install(&real);
    let made = powershell(
        "New-Item -ItemType Junction -Path $env:THOR_TEST_LINK -Target $env:THOR_TEST_TARGET | Out-Null",
        &[("THOR_TEST_LINK", home.as_os_str()), ("THOR_TEST_TARGET", real.as_os_str())],
    );
    assert!(made.status.success(), "could not make the link: {}", text(&made));
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the install went on with a link as its folder:\n{said}");
    assert!(said.contains("is a link to another folder") && said.contains("Nothing was changed"), "the message does not say it plainly:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&real.join(name)), format!("old-{name}"), "{name} was touched:\n{said}");
    }
    assert_eq!(names_in(&root.path().join("where")), vec!["real", "thor2"], "the link was replaced or something was left beside it:\n{said}");
}

#[test]
fn an_earlier_install_that_is_not_running_is_replaced_whole_and_what_else_sat_there_stays() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    std::fs::create_dir_all(home.join("keep")).unwrap();
    std::fs::write(home.join("keep").join("inside.txt"), "mine too").unwrap();
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed:\n{said}");
    assert!(said.contains("Unpacked into"), "{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(read(&home.join("notes.txt")), "mine", "a file of the person's own was lost");
    assert_eq!(read(&home.join("keep").join("inside.txt")), "mine too", "a folder of the person's own was lost");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the new one:\n{said}");
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");
}

#[test]
fn a_first_install_into_a_folder_that_does_not_exist_yet_works() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is missing or wrong:\n{said}");
    }
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the new one:\n{said}");
}

#[test]
fn a_download_that_cannot_be_unpacked_changes_nothing() {
    if !machine_is_ready() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    let release = build_broken_release(root.path());

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the install went on with a download that is not a zip:\n{said}");
    assert!(said.contains("could not be unpacked") && said.contains("Nothing was changed"), "the message does not say it plainly:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("old-{name}"), "{name} was touched:\n{said}");
    }
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the earlier one:\n{said}");
}
