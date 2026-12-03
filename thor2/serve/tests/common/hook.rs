//! Runs `serve hook` once with a payload on stdin, in the sandbox.

use std::io::Write as _;
use std::path::Path;
use std::process::Stdio;

/// The stdout of one `serve hook` run. The hook must always exit 0 and never write to stderr.
pub fn run_hook(db: &Path, payload: &str) -> String {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_serve"));
    crate::common::apply_sandbox(&mut command);
    let mut child = command
        .arg("--db")
        .arg(db)
        .arg("hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
    assert!(out.stderr.is_empty(), "the hook must never write to stderr: {:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap()
}
