//! Running a program windowless with a time limit, for the checks that must never hang a report.

use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// How often a running program is asked whether it has finished.
const POLL: Duration = Duration::from_millis(50);

/// Run `command` without a console window and without input, and collect what it printed.
/// With a `limit`, a program that is still running after it is killed and the error is
/// `ErrorKind::TimedOut`; without one it is waited for. Both output pipes are drained while it
/// runs, so a program that prints more than a pipe holds cannot wait for us for ever.
pub fn output_within(command: &mut Command, limit: Option<Duration>) -> std::io::Result<Output> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    thor_core::process::without_console_window(command);
    let mut child = command.spawn()?;
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    };
    let stdout = drain(Box::new(child.stdout.take().expect("piped above")));
    let stderr = drain(Box::new(child.stderr.take().expect("piped above")));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if limit.is_some_and(|limit| started.elapsed() > limit) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the program took too long"));
        }
        std::thread::sleep(POLL);
    };
    Ok(Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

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
