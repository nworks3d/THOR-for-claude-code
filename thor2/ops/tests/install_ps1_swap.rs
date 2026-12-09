//! install.ps1 updates an earlier install while its programs are running,
//! and never leaves a folder with programs of two versions.
//!
//! WHY. Claude Code keeps THOR's note-saving program running while it is open and
//! Windows will not overwrite or delete a running program, so unpacking the
//! download straight over the earlier install (`Expand-Archive -Force`) would stop
//! at that one file with the others already replaced: a folder holding programs of
//! two versions that do not fit together, with a "done" printed on top. The person
//! never pastes anything, so the script cannot ask for that either.
//!
//! Windows does let a running program be RENAMED. So every file that is replaced
//! is first renamed aside (`<name>.old-<date>-<time>`), the new file is moved in,
//! and the old files are deleted afterwards; a running one cannot be, and stays
//! until a later run. If anything fails halfway, everything done so far is undone.
//!
//! These tests run the REAL script (windowless Windows PowerShell) against a
//! release folder they build themselves: a zip and its checksum, handed over as
//! a file address through THOR_RELEASE_BASE, with THOR_NO_SETUP=1 so that THOR's
//! own setup does not run and nothing outside the test's own folders is touched.
//! The program that is "running" is a copy of a Windows tool (ping) under the
//! name of one of THOR's programs.

#![cfg(windows)]

mod common;
use common::InHome;

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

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

/// Holds a file open so that it can be read but not renamed or deleted, the way a
/// program or a scanner that does not share the file does; says so when it holds it.
const HOLD: &str = "param([string]$Path, [string]$Ready)\n\
    $s = [System.IO.File]::Open($Path, 'Open', 'Read', 'Read')\n\
    Set-Content -LiteralPath $Ready -Value 'held'\n\
    Start-Sleep -Seconds 120\n";

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("install.ps1")
}

/// The script installs git and the C++ runtime when they are missing, and a test must not install
/// software. So a machine that lacks either fails these tests with a plain message, instead of
/// passing without having run the script.
fn require_machine_is_ready() {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let system = Path::new(&root).join("System32");
    let runtime = ["vcruntime140.dll", "msvcp140.dll"].iter().all(|f| system.join(f).exists());
    let git = thor_core::process::without_console_window(Command::new("git").arg("--version")).output().map(|o| o.status.success()).unwrap_or(false);
    assert!(
        runtime && git,
        "these tests run the real install.ps1, which installs git and the C++ runtime when they are missing; install both on this machine first (git on the PATH: {git}, C++ runtime: {runtime})"
    );
}

/// The home folder every PowerShell of a test runs in: the script never reaches the real one.
fn user_home(root: &Path) -> PathBuf {
    let home = root.join("user-home");
    std::fs::create_dir_all(&home).unwrap();
    home
}

fn powershell(root: &Path, command: &str, envs: &[(&str, &OsStr)]) -> Output {
    let mut cmd = Command::new("powershell");
    cmd.in_home(user_home(root));
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", command]);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    // A CI runner starts the tests from PowerShell 7, whose module folders Windows PowerShell cannot
    // load. A test that sets PSModulePath itself keeps it: it is about exactly that.
    if !envs.iter().any(|(key, _)| *key == "PSModulePath") {
        thor_core::process::windows_powershell_own_modules(&mut cmd);
    }
    thor_core::process::without_console_window(&mut cmd).output().expect("Windows PowerShell can be started")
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
    let out = powershell(root, PACK, &[("THOR_TEST_FILES", files.as_os_str()), ("THOR_TEST_ZIP", zip.as_os_str())]);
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
    let out = powershell(root, CHECKSUM_ONLY, &[("THOR_TEST_ZIP", zip.as_os_str())]);
    assert!(out.status.success(), "could not write the checksum: {}", text(&out));
    release
}

fn file_url(folder: &Path) -> String {
    format!("file:///{}", folder.to_string_lossy().replace('\\', "/").replace(' ', "%20"))
}

/// Runs install.ps1 for `home` against `release`. Returns whether it succeeded and
/// everything it said.
fn run_install(root: &Path, home: &Path, release: &Path) -> (bool, String) {
    run_install_with(root, home, release, &[])
}

/// `run_install` with more environment variables for the PowerShell it runs in.
fn run_install_with(root: &Path, home: &Path, release: &Path, more: &[(&str, &OsStr)]) -> (bool, String) {
    let temp = root.join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let url = file_url(release);
    let script = script();
    let mut envs: Vec<(&str, &OsStr)> = vec![
        ("THOR_TEST_SCRIPT", script.as_os_str()),
        ("THOR_HOME", home.as_os_str()),
        ("THOR_RELEASE_BASE", OsStr::new(&url)),
        ("THOR_NO_SETUP", OsStr::new("1")),
        ("TEMP", temp.as_os_str()),
        ("TMP", temp.as_os_str()),
    ];
    envs.extend_from_slice(more);
    let out = powershell(root, RUN, &envs);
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

/// The old copies kept aside for `name`: `<name>.old-<date>-<time>`.
fn asides_of(dir: &Path, name: &str) -> Vec<String> {
    names_in(dir).into_iter().filter(|n| n.starts_with(&format!("{name}.old-"))).collect()
}

fn script_temp_left_in(root: &Path) -> Vec<String> {
    names_in(&root.join("temp")).into_iter().filter(|n| n.starts_with("thor-install-")).collect()
}

/// What the install folder holds when it is as clean as it can be: the programs, the
/// person's own file, and nothing the update made on the way.
fn clean_folder() -> Vec<String> {
    let mut names: Vec<String> = PROGRAMS.iter().map(|s| s.to_string()).collect();
    names.push("notes.txt".to_string());
    names.sort();
    names
}

/// A child process that is stopped when dropped, so a failing test does not
/// leave it behind (only this one process, by its own handle).
struct Guard(Child);

impl Guard {
    fn is_running(&mut self) -> bool {
        self.0.try_wait().map(|status| status.is_none()).unwrap_or(false)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start `command`, which must print one line as soon as it runs, and return once that line has
/// been seen: only then is the process really running (its working folder is taken).
fn started_printing(mut command: Command) -> Guard {
    let mut child = thor_core::process::without_console_window(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()))
        .spawn()
        .expect("start the stand-in process");
    let output = child.stdout.take().expect("the stand-in's output is piped");
    let (first_line, seen) = std::sync::mpsc::channel();
    // The reader stays on the pipe until the process ends, so the process never writes into a closed pipe.
    std::thread::spawn(move || {
        let mut lines = BufReader::new(output).lines();
        if let Some(Ok(line)) = lines.next() {
            let _ = first_line.send(line);
        }
        for _ in lines {}
    });
    let guard = Guard(child);
    seen.recv_timeout(Duration::from_secs(30)).expect("the stand-in process printed nothing, so it is not running");
    guard
}

/// Start the stand-in program at `at` and return once Windows holds the file: a program that
/// runs cannot be opened for writing, so only then is it really in use.
fn started_in_use(mut command: Command, at: &Path) -> Guard {
    let child = thor_core::process::without_console_window(command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))
        .spawn()
        .expect("start the stand-in program");
    let mut guard = Guard(child);
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::OpenOptions::new().write(true).open(at).is_ok() {
        assert!(guard.is_running(), "the stand-in program ended at once, so it is not running");
        assert!(Instant::now() < deadline, "{} is still not in use 30 seconds after it was started", at.display());
        std::thread::sleep(Duration::from_millis(20));
    }
    guard
}

/// Wait until `file` can be opened for writing again, which is when the program that ran from it
/// has really let go of it.
fn wait_until_free(file: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::OpenOptions::new().write(true).open(file).is_err() {
        assert!(Instant::now() < deadline, "{} is still held 30 seconds after its holder was stopped", file.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A program of the earlier install that is running: a copy of a Windows tool
/// that keeps running for a while, under the name of one of THOR's programs.
fn start_running_program(at: &Path) -> Guard {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    std::fs::copy(Path::new(&system).join("System32").join("PING.EXE"), at).expect("copy the stand-in program");
    let mut command = Command::new(at);
    command.args(["-n", "120", "127.0.0.1"]);
    started_in_use(command, at)
}

/// Something that works IN the folder (its working folder is there), as a window
/// or a terminal open in it would.
fn start_working_in(folder: &Path) -> Guard {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", "Write-Output running; Start-Sleep -Seconds 120"]).current_dir(folder);
    thor_core::process::windows_powershell_own_modules(&mut command);
    started_printing(command)
}

/// Something that holds `file` open without sharing it: it can still be read, but it
/// cannot be renamed or deleted. Returns when the file is held.
fn hold_without_sharing(root: &Path, file: &Path) -> Guard {
    let script = root.join("hold.ps1");
    let ready = root.join("hold-ready.txt");
    std::fs::write(&script, HOLD).unwrap();
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Path")
        .arg(file)
        .arg("-Ready")
        .arg(&ready)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    thor_core::process::windows_powershell_own_modules(&mut command);
    thor_core::process::without_console_window(&mut command);
    let guard = Guard(command.spawn().expect("start the holder"));
    for _ in 0..150 {
        if ready.exists() {
            return guard;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the holder never got hold of {}", file.display());
}

#[test]
fn a_program_in_use_is_replaced_and_the_old_one_is_kept_aside_until_a_later_run() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    let mut running = start_running_program(&home.join("mcp.exe"));
    let old_size = std::fs::metadata(home.join("mcp.exe")).unwrap().len();
    let release = build_release(root.path(), "new");

    // The update goes through while the program runs.
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the install stopped although only a running program was in the way:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(read(&home.join("notes.txt")), "mine");
    assert!(
        said.contains("mcp.exe") && said.contains("keeps running") && said.contains("Claude Code is restarted"),
        "the message does not say that the old program keeps running until the restart:\n{said}"
    );
    assert!(!said.to_lowercase().contains("paste"), "the person is never asked to paste anything:\n{said}");
    // The old program is kept aside, and it is the old one, and it still runs.
    let aside = asides_of(&home, "mcp.exe");
    assert_eq!(aside.len(), 1, "the running program should be kept aside once: {:?}", names_in(&home));
    assert_eq!(std::fs::metadata(home.join(&aside[0])).unwrap().len(), old_size, "what is kept aside is not the old program");
    assert!(running.is_running(), "the old program was stopped by the update");
    // Nothing else is kept: the files that were not running are deleted, and no work folder is left.
    let mut want = clean_folder();
    want.push(aside[0].clone());
    want.sort();
    assert_eq!(names_in(&home), want, "the folder holds more than the new programs and the one old file:\n{said}");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"]);
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");

    // A run while that program still runs cannot delete its old file, and does not make a word of it.
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the second run failed:\n{said}");
    assert_eq!(asides_of(&home, "mcp.exe"), aside, "the old file of the running program must stay while it runs:\n{said}");
    assert!(!said.contains("running right now"), "nothing new is running, so nothing is said about it:\n{said}");

    // The program stops; a later run deletes its old file.
    drop(running);
    wait_until_free(&home.join(&aside[0]));
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the third run failed:\n{said}");
    assert!(asides_of(&home, "mcp.exe").is_empty(), "a later run must delete the old file once the program has stopped: {:?}", names_in(&home));
    assert_eq!(names_in(&home), clean_folder());
}

#[test]
fn a_failure_halfway_puts_every_file_back_and_says_so() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    // serve.exe comes last in the archive: doctor, install and mcp are replaced before the
    // update reaches a file that cannot be renamed, and all three must be taken back.
    let holder = hold_without_sharing(root.path(), &home.join("serve.exe"));
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the update went on although serve.exe could not be replaced:\n{said}");
    assert!(said.contains("Everything was put back"), "the message does not say that everything was put back:\n{said}");
    assert!(!said.to_lowercase().contains("paste"), "the person is never asked to paste anything:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("old-{name}"), "{name} is not the old version after the failure:\n{said}");
    }
    assert_eq!(names_in(&home), clean_folder(), "the failed update left files behind:\n{said}");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"]);
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");

    // Once the file is free, the same command goes through.
    drop(holder);
    wait_until_free(&home.join("serve.exe"));
    let (ok, said) = run_install(root.path(), &home, &release);
    assert!(ok, "the update still fails after the file was freed:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(names_in(&home), clean_folder());
}

#[test]
fn a_folder_somebody_is_working_in_does_not_stop_the_update() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    let _working = start_working_in(&home);
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the update stopped because something works in the folder:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(names_in(&home), clean_folder());
}

#[test]
fn a_folder_that_is_a_link_to_another_folder_is_updated_through_the_link() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("where").join("real");
    let home = root.path().join("where").join("thor2");
    earlier_install(&real);
    let made = powershell(
        root.path(),
        "New-Item -ItemType Junction -Path $env:THOR_TEST_LINK -Target $env:THOR_TEST_TARGET | Out-Null",
        &[("THOR_TEST_LINK", home.as_os_str()), ("THOR_TEST_TARGET", real.as_os_str())],
    );
    assert!(made.status.success(), "could not make the link: {}", text(&made));
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the update stopped because the folder is a link:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&real.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(names_in(&real), clean_folder());
    assert_eq!(names_in(&root.path().join("where")), vec!["real", "thor2"], "the link was replaced or something was left beside it:\n{said}");
}

#[test]
fn an_earlier_install_that_is_not_running_is_replaced_whole_and_what_else_sat_there_stays() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    std::fs::create_dir_all(home.join("keep")).unwrap();
    std::fs::write(home.join("keep").join("inside.txt"), "mine too").unwrap();
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed:\n{said}");
    assert!(said.contains("Unpacked into"), "{said}");
    assert!(!said.contains("running right now"), "nothing was running, so nothing is said about it:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
    assert_eq!(read(&home.join("notes.txt")), "mine", "a file of the person's own was lost");
    assert_eq!(read(&home.join("keep").join("inside.txt")), "mine too", "a folder of the person's own was lost");
    let mut want = clean_folder();
    want.push("keep".to_string());
    want.sort();
    assert_eq!(names_in(&home), want, "the update left files behind:\n{said}");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the new one:\n{said}");
    assert!(script_temp_left_in(root.path()).is_empty(), "the script left its download folder behind");
}

/// A PowerShell 7 module folder (what a `pwsh` parent hands down in `PSModulePath`) holding the
/// modules the script's cmdlets live in, as PowerShell 7 ships them: each claims those cmdlets,
/// and Windows PowerShell cannot load them. They shadow the real ones.
fn pwsh_style_module_path(root: &Path) -> PathBuf {
    let modules = root.join("pwsh-modules");
    let shipped: [(&str, &str); 3] = [
        ("Microsoft.PowerShell.Utility", "'Get-FileHash','Invoke-WebRequest','Invoke-RestMethod','Get-Date','New-Object','Sort-Object','Start-Sleep'"),
        (
            "Microsoft.PowerShell.Management",
            "'Get-ChildItem','Get-Content','Join-Path','New-Item','Remove-Item','Split-Path','Start-Process','Test-Path','Move-Item','Copy-Item','Set-Content','Get-Item','Rename-Item'",
        ),
        ("Microsoft.PowerShell.Archive", "'Expand-Archive','Compress-Archive'"),
    ];
    for (name, cmdlets) in shipped {
        let folder = modules.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(format!("{name}.psd1")),
            format!("@{{ GUID='{}'; ModuleVersion='7.0.0.0'; PowerShellVersion='5.1'; CompatiblePSEditions=@('Core'); NestedModules=@('{name}.dll'); CmdletsToExport=@({cmdlets}) }}", module_guid(name)),
        )
        .unwrap();
    }
    modules
}

/// The GUIDs of Windows PowerShell's own copies of those modules, so that the shadows pass for them.
fn module_guid(module: &str) -> &'static str {
    match module {
        "Microsoft.PowerShell.Utility" => "1da87e53-152b-403e-98dc-74d7b4d63d59",
        "Microsoft.PowerShell.Management" => "eefcb906-b326-4e99-9f54-8b4bb6ef3c6d",
        _ => "eb74e8da-9ae2-482a-a648-e96550fb8733",
    }
}

#[test]
fn the_install_works_when_a_powershell_7_parent_handed_down_its_module_folders() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    let release = build_release(root.path(), "new");
    let modules = pwsh_style_module_path(root.path());

    let (ok, said) = run_install_with(root.path(), &home, &release, &[("PSModulePath", modules.as_os_str())]);

    assert!(ok, "the install failed under a PowerShell 7 module path:\n{said}");
    assert_eq!(read(&home.join("serve.exe")), "new-serve.exe");
}

#[test]
fn leftovers_of_earlier_updates_are_deleted_and_nothing_else_is() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    earlier_install(&home);
    // What an update that was cut off, or a program that was running, left behind...
    std::fs::write(home.join("serve.exe.old-20200101-000000"), "old").unwrap();
    std::fs::write(home.join("mcp.exe.old-20200101-000000-2"), "old").unwrap();
    std::fs::create_dir_all(home.join(".thor-new-deadbeef")).unwrap();
    std::fs::write(home.join(".thor-new-deadbeef").join("half.exe"), "half").unwrap();
    // ...and files that only look like it: not THOR's, so they stay.
    std::fs::write(home.join("notes.txt.old-20200101-000000"), "mine").unwrap();
    std::fs::write(home.join("other.exe.old-20200101-000000"), "mine").unwrap();
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed:\n{said}");
    let mut want = clean_folder();
    want.push("notes.txt.old-20200101-000000".to_string());
    want.push("other.exe.old-20200101-000000".to_string());
    want.sort();
    assert_eq!(names_in(&home), want, "THOR's leftovers must go and nothing else:\n{said}");
}

#[test]
fn a_first_install_into_a_folder_that_does_not_exist_yet_works() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is missing or wrong:\n{said}");
    }
    let mut want: Vec<String> = PROGRAMS.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(names_in(&home), want, "the first install left files behind:\n{said}");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the new one:\n{said}");
}

#[test]
fn a_download_that_cannot_be_unpacked_changes_nothing() {
    require_machine_is_ready();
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
    assert_eq!(names_in(&home), clean_folder(), "the failed unpacking left files behind:\n{said}");
    assert_eq!(names_in(&root.path().join("where")), vec!["thor2"], "the install left folders beside the earlier one:\n{said}");
}

#[test]
fn a_download_that_cannot_be_unpacked_leaves_no_folder_when_there_was_none() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("where").join("thor2");
    let release = build_broken_release(root.path());

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(!ok, "the install went on with a download that is not a zip:\n{said}");
    assert!(!home.exists(), "a failed first install left an install folder behind:\n{said}");
}

/// The 8.3 short form of an existing folder, as Windows hands it out for a long name.
fn short_form(folder: &Path) -> PathBuf {
    let out = powershell(
        folder,
        "(New-Object -ComObject Scripting.FileSystemObject).GetFolder($env:THOR_TEST_FOLDER).ShortPath",
        &[("THOR_TEST_FOLDER", folder.as_os_str())],
    );
    PathBuf::from(text(&out).trim())
}

#[test]
fn an_install_folder_given_in_its_short_8_3_form_is_updated() {
    require_machine_is_ready();
    let root = tempfile::tempdir().unwrap();
    let long = root.path().join("a long folder name");
    std::fs::create_dir_all(&long).unwrap();
    let short = short_form(&long);
    assert_ne!(short, long, "this volume hands out no short names, so the case cannot be tried here");
    let home = short.join("thor2");
    earlier_install(&home);
    let release = build_release(root.path(), "new");

    let (ok, said) = run_install(root.path(), &home, &release);

    assert!(ok, "the install failed for a folder given in its short form:\n{said}");
    for name in PROGRAMS {
        assert_eq!(read(&home.join(name)), format!("new-{name}"), "{name} is not the new version:\n{said}");
    }
}
