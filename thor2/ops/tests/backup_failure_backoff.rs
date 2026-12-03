//! The real `backup` binary, run the way the SessionStart hook runs it, against
//! a backup repository whose remote cannot be reached: the first run fails
//! loudly and remembers it, the next run inside the hour does not retry (exit
//! 0, one line), and `doctor` names the failure plainly.

mod common;
#[path = "common/git.rs"]
mod git;
#[path = "common/sandbox.rs"]
mod sandbox;

use sandbox::Sandbox;
use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};

fn run_backup(sandbox: &Sandbox, db: &Path, repo: &Path, extra: &[&str]) -> (bool, String, String) {
    let out = sandbox
        .command(env!("CARGO_BIN_EXE_backup"))
        .arg("--db")
        .arg(db)
        .arg("--repo")
        .arg(repo)
        .args(extra)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn broken_backup_setup() -> (Sandbox, PathBuf, PathBuf) {
    let sandbox = Sandbox::new();
    let remote = sandbox.home().join("remote.git");
    let work = sandbox.home().join("acme-backup");
    sandbox.git_ok(sandbox.home(), &["init", "--bare", remote.to_str().unwrap()]);
    sandbox.git_ok(sandbox.home(), &["clone", remote.to_str().unwrap(), work.to_str().unwrap()]);
    sandbox.git_ok(&work, &["checkout", "-b", "main"]);
    sandbox.git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    sandbox.git_ok(&work, &["config", "user.name", "Test"]);
    sandbox.git_ok(&work, &["commit", "--allow-empty", "-m", "initial"]);
    sandbox.git_ok(&work, &["push", "-u", "origin", "main"]);
    // From here on the remote cannot be reached.
    sandbox.git_ok(&work, &["remote", "set-url", "origin", sandbox.home().join("gone.git").to_str().unwrap()]);
    let db = sandbox.home().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    store.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body").unwrap();
    drop(store);
    (sandbox, db, work)
}

#[test]
fn a_failed_backup_is_not_retried_at_every_session_start_and_doctor_names_it() {
    let (sandbox, db, work) = broken_backup_setup();

    let (ok, _out, err) = run_backup(&sandbox, &db, &work, &[]);
    assert!(!ok, "an unreachable remote must fail the first run");
    assert!(err.contains("backup failed"), "{err}");

    let (ok2, out2, _err2) = run_backup(&sandbox, &db, &work, &[]);
    assert!(ok2, "inside the back-off the hook must not fail again");
    assert!(out2.contains("next try in"), "{out2}");

    let doctor = sandbox.command(env!("CARGO_BIN_EXE_doctor")).arg("--db").arg(&db).output().unwrap();
    let text = String::from_utf8_lossy(&doctor.stdout).to_string();
    assert!(
        text.lines().any(|l| l.starts_with("backup to acme-backup (remote origin: ") && l.contains(") failing since")),
        "doctor must say the backup is failing: {text}"
    );
    assert!(
        text.contains("PROBLEM: the safety copy of the memory has been failing since"),
        "and its short summary must say it too, where a person reads: {text}"
    );

    // --force tries now, whatever the back-off says.
    let (ok3, _out3, err3) = run_backup(&sandbox, &db, &work, &["--force"]);
    assert!(!ok3, "forced, it tries again and fails again: {err3}");
}

/// The private backup lives on the NAS: a clone with a remote called `nas` is
/// backed up there by the plain hook command (no --remote), the doctor names
/// that target, and the GitHub-style `origin` gets nothing.
#[test]
fn the_backup_goes_to_the_nas_remote_by_itself_and_doctor_names_it() {
    let sandbox = Sandbox::new();
    let origin = sandbox.home().join("origin.git");
    let nas = sandbox.home().join("nas-share").join("acme-backup.git");
    let work = sandbox.home().join("acme-backup");
    sandbox.git_ok(sandbox.home(), &["init", "--bare", origin.to_str().unwrap()]);
    std::fs::create_dir_all(nas.parent().unwrap()).unwrap();
    sandbox.git_ok(sandbox.home(), &["init", "--bare", nas.to_str().unwrap()]);
    sandbox.git_ok(sandbox.home(), &["clone", origin.to_str().unwrap(), work.to_str().unwrap()]);
    sandbox.git_ok(&work, &["checkout", "-b", "main"]);
    sandbox.git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    sandbox.git_ok(&work, &["config", "user.name", "Test"]);
    sandbox.git_ok(&work, &["commit", "--allow-empty", "-m", "initial"]);
    sandbox.git_ok(&work, &["push", "-u", "origin", "main"]);
    sandbox.git_ok(&work, &["remote", "add", "nas", nas.to_str().unwrap()]);
    sandbox.git_ok(&work, &["push", "nas", "main"]);
    let db = sandbox.home().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    store.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body").unwrap();
    drop(store);

    let (ok, out, err) = run_backup(&sandbox, &db, &work, &[]);
    assert!(ok, "{out} {err}");
    assert!(out.contains("pushed thor2 backup") && out.contains("(to nas)"), "{out}");
    let count = |git_dir: &Path| sandbox.git_ok(git_dir, &["rev-list", "--count", "main"]).trim().to_string();
    assert_eq!(count(&nas), "2");
    assert_eq!(count(&origin), "1", "origin must get nothing");

    let doctor = sandbox.command(env!("CARGO_BIN_EXE_doctor")).arg("--db").arg(&db).output().unwrap();
    let text = String::from_utf8_lossy(&doctor.stdout).to_string();
    assert!(
        text.lines().any(|l| l.starts_with("backup: last copy went to acme-backup (remote nas: ") && l.contains("0h ago")),
        "doctor must name the NAS target: {text}"
    );

    // A second run inside the debounce window pushes nothing and says so, and
    // the doctor line keeps the time of the copy that really happened.
    let (ok2, out2, _) = run_backup(&sandbox, &db, &work, &[]);
    assert!(ok2 && out2.contains("skipping"), "{out2}");
    // An unknown remote is refused with the fix.
    let (ok3, _o3, err3) = run_backup(&sandbox, &db, &work, &["--remote", "vault", "--force"]);
    assert!(!ok3);
    assert!(err3.contains("no remote named 'vault'"), "{err3}");
}

/// As the SessionStart hook runs it (`--quiet`), a good copy and a skipped one
/// print nothing, while the manual form keeps saying what it did.
#[test]
fn the_quiet_hook_prints_nothing_when_all_is_well_and_the_manual_form_still_talks() {
    let sandbox = Sandbox::new();
    let nas = sandbox.home().join("nas-share").join("acme-backup.git");
    let work = sandbox.home().join("acme-backup");
    std::fs::create_dir_all(nas.parent().unwrap()).unwrap();
    sandbox.git_ok(sandbox.home(), &["init", "--bare", nas.to_str().unwrap()]);
    sandbox.git_ok(sandbox.home(), &["clone", nas.to_str().unwrap(), work.to_str().unwrap()]);
    sandbox.git_ok(&work, &["checkout", "-b", "main"]);
    sandbox.git_ok(&work, &["config", "user.email", "test@example.invalid"]);
    sandbox.git_ok(&work, &["config", "user.name", "Test"]);
    sandbox.git_ok(&work, &["commit", "--allow-empty", "-m", "initial"]);
    sandbox.git_ok(&work, &["push", "-u", "origin", "main"]);
    let db = sandbox.home().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    store.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body").unwrap();
    drop(store);

    let (ok, out, err) = run_backup(&sandbox, &db, &work, &["--quiet"]);
    assert!(ok, "{out} {err}");
    assert_eq!(out, "", "a good copy says nothing as a hook");
    assert_eq!(err, "");

    let (ok2, out2, _) = run_backup(&sandbox, &db, &work, &["--quiet"]);
    assert!(ok2 && out2.is_empty(), "a skipped copy says nothing as a hook: {out2}");

    let (ok3, out3, _) = run_backup(&sandbox, &db, &work, &[]);
    assert!(ok3 && out3.contains("skipping"), "the manual form still says what it did: {out3}");
}

/// A failing quiet run still speaks on stderr, stays silent on the retry inside
/// the back-off, and the failure still reaches a person through the health
/// summary that the session start reads from the same state.
#[test]
fn the_quiet_hook_still_reports_a_failure_and_doctor_names_it() {
    let (sandbox, db, work) = broken_backup_setup();

    let (ok, out, err) = run_backup(&sandbox, &db, &work, &["--quiet"]);
    assert!(!ok && err.contains("backup failed"), "{err}");
    assert_eq!(out, "");

    let (ok2, out2, _) = run_backup(&sandbox, &db, &work, &["--quiet"]);
    assert!(ok2 && out2.is_empty(), "inside the back-off the quiet hook says nothing: {out2}");

    let doctor = sandbox.command(env!("CARGO_BIN_EXE_doctor")).arg("--db").arg(&db).output().unwrap();
    let text = String::from_utf8_lossy(&doctor.stdout).to_string();
    assert!(text.contains("PROBLEM: the safety copy of the memory has been failing since"), "{text}");
}
