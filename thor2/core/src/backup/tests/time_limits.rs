use super::*;
use std::time::Instant;

/// A git command that never ends (a sleeping NAS) is stopped at its limit and
/// reported, instead of holding the session start that runs the backup.
#[test]
fn a_git_command_that_hangs_is_stopped_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    git_ok(dir.path(), &["init", "-q"]);
    let started = Instant::now();

    let err = run_git(dir.path(), &["-c", "alias.hang=!sleep 5", "hang"], None, Duration::from_millis(300))
        .expect_err("a command that outlives its limit is an error");

    assert!(started.elapsed() < Duration::from_secs(4), "it was waited for: {:?}", started.elapsed());
    assert!(err.to_string().contains("took longer than") && err.to_string().contains("hang"), "{err}");
}

#[test]
fn a_remote_command_of_a_run_nobody_waits_at_ends_before_claude_codes_own_limit() {
    // Claude Code stops a hook after a minute. The run it started must give up first.
    assert!(REMOTE_LIMIT < Duration::from_secs(60), "{REMOTE_LIMIT:?}");
    assert!(REMOTE_LIMIT_FORCED > REMOTE_LIMIT, "a run somebody asked for may wait longer");
}
