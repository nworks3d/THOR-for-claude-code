//! Running a program windowless with a time limit, for the checks that must never hang a report.

use std::process::{Command, Output};
use std::time::Duration;
use thor_core::process::Finished;

/// Run `command` without a console window and without input, and collect what it printed.
/// With a `limit`, a program that is still running after it is killed and the error is
/// `ErrorKind::TimedOut`; without one it is waited for.
pub fn output_within(command: &mut Command, limit: Option<Duration>) -> std::io::Result<Output> {
    thor_core::process::without_console_window(command);
    match thor_core::process::output_within(command, None, limit.unwrap_or(Duration::MAX))? {
        Finished::Done(output) => Ok(output),
        Finished::TimedOut => Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the program took too long")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_program_that_outlives_its_limit_is_killed_and_reported_as_timed_out() {
        let mut command = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        let started = Instant::now();
        let err = output_within(&mut command, Some(Duration::from_millis(300))).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
