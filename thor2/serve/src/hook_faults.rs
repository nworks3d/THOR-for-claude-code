//! Hook launch failures, read from Claude Code's own records.
//!
//! When Claude Code cannot start a THOR hook (Windows
//! Smart App Control or an antivirus blocking `serve.exe`, a permission, the
//! wrong shell), it writes an attachment of type `hook_non_blocking_error`
//! into the session's transcript and carries on without THOR. Nothing THOR
//! owns ever ran, so nothing THOR owns could say so: the memory was silent
//! with no error anywhere. A LATER hook that does start (the next Stop) and
//! `doctor` read those records here - the one place that knows - and say it.
//!
//! Only the fields that name the failure are kept: the hook event, the exit
//! code, the time and the tool call id. The stderr text is read for a plain
//! cause and then dropped, and no conversation content is ever read.

use model::store::HookFault;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// The attachment type Claude Code writes for a hook that could not run.
const MARK: &str = "hook_non_blocking_error";

/// One hook launch failure found in a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanned {
    pub session: String,
    pub fault: HookFault,
    pub cause: &'static str,
}

/// Whether `command` is THOR's own hook command, the shape the installer
/// writes: `"<path>/serve.exe" --db "<db>" hook`. Any other hook, and
/// `backup.exe` (whose failures `doctor` already reports), is not ours.
///
/// Since Windows hooks are written in exec form (a program plus an argument
/// list), three more shapes count: the program and its arguments joined into
/// one string with every word quoted (`"serve.exe" "--db" "x" "hook"`), the
/// same unquoted, and the bare program path alone (an attachment that carries
/// the program in `command` and the arguments elsewhere). How Claude Code
/// records an exec-form hook in the transcript is not documented, so all of
/// these are accepted.
pub fn is_thor_hook_command(command: &str) -> bool {
    let command = command.trim();
    if crate::missing_programs::program_stem(command) != "serve" {
        return false;
    }
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => command.split_whitespace().next().unwrap_or(""),
    };
    let tail = command.trim_end_matches('"');
    let bare_program = command == program || command == format!("\"{program}\"");
    bare_program || tail.ends_with(" hook") || tail.ends_with(" \"hook")
}

/// The cause of a launch failure in plain words, from the exit code and the
/// stderr Claude Code kept. Exit 126 is the shell's "found it, could not run
/// it", which on Windows is a security product blocking the program.
pub fn cause_in_words(exit_code: i64, stderr: &str) -> &'static str {
    let stderr = stderr.to_ascii_lowercase();
    if exit_code == 126 || stderr.contains("permission denied") {
        "the program was blocked or could not be opened (Windows security, an antivirus or a file permission)"
    } else if exit_code == 127 || stderr.contains("not found") || stderr.contains("not recognized") {
        "the program or the shell that starts it was not found"
    } else if stderr.contains("unexpected token") || stderr.contains("parsererror") {
        "the command ran under the wrong shell"
    } else {
        "the hook could not run"
    }
}

/// How close in time, in milliseconds, a hook of another program must have
/// failed with the same exit code for a THOR failure to count as host-wide.
/// A machine going to sleep makes a THOR hook and a hook of another program
/// fail in the same second with exit 66 and no output.
pub const HOST_WIDE_WINDOW_MS: i64 = 2_000;

/// An exit-66 failure with no stderr that took less than this many
/// milliseconds looks like a process killed at once by the machine stopping;
/// such a failure is only a THOR candidate when it happens twice.
pub const QUICK_SILENT_MS: i64 = 500;

/// Every THOR hook launch failure recorded in the transcript file `path`.
/// A failure is marked `host_wide` when a hook of another program failed in
/// the same file within `HOST_WIDE_WINDOW_MS` with the same exit code: the
/// machine was going to sleep or shut down, which is not a THOR fault.
/// Fails quiet: an unreadable file, an unreadable line or a record of another
/// shape is skipped, never an error.
pub fn faults_in_file(path: &Path) -> Vec<Scanned> {
    faults_in_file_with(path, &machine_was_stopping_near)
}

/// How close, in seconds, a logged shutdown, restart or sleep must be to a
/// failure for the failure to count as the machine's.
pub const POWER_EVENT_WINDOW_SECS: i64 = 5;
/// The longest THOR waits for the system event log to answer.
const POWER_LOG_LIMIT: std::time::Duration = std::time::Duration::from_millis(2500);

/// Whether the machine logged a shutdown, restart or sleep (or the wake that
/// ends one) within `POWER_EVENT_WINDOW_SECS` of `unix` seconds. On Windows it
/// reads the System event log (ids 1074, 6006, 42 and the Power-Troubleshooter
/// wake, id 1) without opening a window. Anywhere else, or when the log cannot
/// be read in time, it answers false: today's behaviour. (Linux is skipped on
/// purpose: `last -x` output has no format worth trusting for a few seconds.)
pub fn machine_was_stopping_near(unix: i64) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let from = crate::time::iso8601_from_unix(unix - POWER_EVENT_WINDOW_SECS);
    let to = crate::time::iso8601_from_unix(unix + POWER_EVENT_WINDOW_SECS);
    crate::work_folders::within(POWER_LOG_LIMIT, move || power_event_in_log(&from, &to)).unwrap_or(false)
}

#[cfg(windows)]
fn power_event_in_log(from: &str, to: &str) -> bool {
    let query = format!(
        "*[System[(EventID=1074 or EventID=6006 or EventID=42 or (EventID=1 and Provider[@Name='Microsoft-Windows-Power-Troubleshooter'])) \
         and TimeCreated[@SystemTime>='{from}' and @SystemTime<='{to}']]]"
    );
    thor_core::process::without_console_window(std::process::Command::new("wevtutil").args(["qe", "System", &format!("/q:{query}"), "/c:1", "/f:xml"]))
        .output()
        .map(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).contains("<Event"))
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn power_event_in_log(_from: &str, _to: &str) -> bool {
    false
}

/// `faults_in_file` with the machine's own log passed in (`true` = the
/// machine logged a shutdown, restart or sleep near that unix second).
pub fn faults_in_file_with(path: &Path, machine_stopping_near: &dyn Fn(i64) -> bool) -> Vec<Scanned> {
    faults_in_file_from(path, 0, &mut ScanCarry::default(), i64::MAX, machine_stopping_near).0
}

/// How long after a failure a failure of another program may still be written for it to count
/// as the same moment (the file is written in time order, give or take a moment).
const SETTLE_MARGIN_MS: i64 = 5_000;
/// The failures of other programs that are kept in a carry: those within this long of the newest
/// failure seen, which is more than any later failure can still be near.
const CARRY_KEEP_MS: i64 = 10_000;

/// What a scan that starts in the middle of a file needs to know about the part already read to
/// decide as a scan from byte 0 would: the failures of other programs near its end.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScanCarry {
    /// (exit code, time in milliseconds) of a hook of another program.
    #[serde(default)]
    pub others: Vec<(i64, i64)>,
    /// The newest time (milliseconds) of any failure seen so far.
    #[serde(default)]
    pub newest_ms: i64,
    /// The wall-clock time (milliseconds) from which a failure of THOR's that the last scan held back
    /// is settled and can be recorded; 0 when none is held. A pending one is found by the sweep of any
    /// later hook call (`attest::record_held_hook_faults`), not only by the next Stop of its session.
    #[serde(default)]
    pub held_until_ms: i64,
    /// The session the scanned file belongs to, so that sweep can record for it.
    #[serde(default)]
    pub session: String,
}

/// `faults_in_file_with` that starts at byte `start` (the start of a line) with the `carry` the
/// scan before it left, and also answers where the next scan of the same file may start: the end
/// of the last COMPLETE line, held back to the front of a failure of THOR's that is too recent to
/// be settled (`now_ms` less its time is within the host-wide window plus a margin: a failure of
/// another program for the same moment may still be written). An unsettled failure is not handed
/// back; the next scan finds it again. `carry` is updated for that next scan, so the host-wide
/// decision is the one a scan from byte 0 makes, wherever scans started.
pub fn faults_in_file_from(
    path: &Path,
    start: u64,
    carry: &mut ScanCarry,
    now_ms: i64,
    machine_stopping_near: &dyn Fn(i64) -> bool,
) -> (Vec<Scanned>, u64) {
    use std::io::{Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return (Vec::new(), start) };
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return (Vec::new(), start);
    }
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let finder = memchr::memmem::Finder::new(MARK);
    // Every failure of THOR's found here, with where its line starts.
    let mut found: Vec<(u64, Scanned)> = Vec::new();
    let mut others: Vec<(i64, i64)> = carry.others.clone();
    let mut newest = carry.newest_ms;
    let mut raw = Vec::new();
    let (mut at_line, mut end) = (start, start);
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line_start = at_line;
        at_line += raw.len() as u64;
        // A last line without its newline may still be growing: it is handled
        // now (a record is written once) but the next scan starts at its front.
        if raw.last() == Some(&b'\n') {
            end = at_line;
        }
        // The search runs on the raw bytes: turning an invalid byte into a
        // replacement character cannot make or break a match of ASCII text.
        if finder.find(&raw).is_none() {
            continue;
        }
        let line = String::from_utf8_lossy(&raw);
        match failure_of(&line) {
            Some(Failure::Thor(scanned)) => {
                newest = newest.max(millis_of_timestamp(&scanned.fault.at).unwrap_or(0));
                found.push((line_start, scanned));
            }
            Some(Failure::Other { exit_code, at }) => {
                newest = newest.max(at);
                if !others.contains(&(exit_code, at)) {
                    others.push((exit_code, at));
                }
            }
            None => {}
        }
    }
    let mut settled = Vec::new();
    let mut held_until = 0;
    for (line_start, mut scanned) in found {
        let at = millis_of_timestamp(&scanned.fault.at);
        if at.is_some_and(|at| now_ms.saturating_sub(at) <= HOST_WIDE_WINDOW_MS + SETTLE_MARGIN_MS) {
            end = end.min(line_start);
            held_until = held_until.max(at.unwrap_or(0) + HOST_WIDE_WINDOW_MS + SETTLE_MARGIN_MS + 1);
            continue;
        }
        if let Some(at) = at {
            scanned.fault.host_wide =
                others.iter().any(|(exit, other)| *exit == scanned.fault.exit_code && (other - at).abs() <= HOST_WIDE_WINDOW_MS)
                    || machine_stopping_near(at.div_euclid(1000));
        }
        settled.push(scanned);
    }
    others.retain(|(_, at)| *at >= newest - CARRY_KEEP_MS);
    others.sort_unstable();
    carry.others = others;
    carry.newest_ms = newest;
    carry.held_until_ms = held_until;
    (settled, end)
}

/// A transcript timestamp (`2026-10-06T04:18:12.231Z`) in milliseconds.
fn millis_of_timestamp(at: &str) -> Option<i64> {
    let seconds = crate::eval_filing::unix_of_timestamp(at)?;
    let fraction = at.split_once('.').map(|(_, rest)| rest.trim_end_matches('Z')).unwrap_or("");
    let digits: String = fraction.chars().take_while(char::is_ascii_digit).take(3).collect();
    let millis = format!("{digits:0<3}").parse::<i64>().unwrap_or(0);
    Some(seconds * 1000 + millis)
}

/// One `hook_non_blocking_error` record: THOR's own hook, or another program's.
enum Failure {
    Thor(Scanned),
    Other { exit_code: i64, at: i64 },
}

/// Whether `command` runs one of THOR's own programs (its hook, the backup,
/// the tool server...). A failure of one of those at the same moment is not
/// evidence of the machine going to sleep: it is THOR's own.
fn runs_a_thor_program(command: &str) -> bool {
    crate::missing_programs::THOR_PROGRAMS.contains(&crate::missing_programs::program_stem(command).as_str())
}

fn failure_of(line: &str) -> Option<Failure> {
    let record: Value = serde_json::from_str(line.trim()).ok()?;
    let attachment = record.get("attachment")?;
    if attachment.get("type")?.as_str()? != MARK {
        return None;
    }
    let command = crate::missing_programs::hook_command_line(attachment)?;
    let command = command.as_str();
    if is_thor_hook_command(command) {
        return scanned_of(&record, attachment).map(Failure::Thor);
    }
    if runs_a_thor_program(command) {
        return None;
    }
    let exit_code = attachment.get("exitCode")?.as_i64()?;
    let at = millis_of_timestamp(record.get("timestamp")?.as_str()?)?;
    Some(Failure::Other { exit_code, at })
}

fn scanned_of(record: &Value, attachment: &Value) -> Option<Scanned> {
    let exit_code = attachment.get("exitCode")?.as_i64()?;
    let stderr = attachment.get("stderr").and_then(Value::as_str).unwrap_or_default();
    Some(Scanned {
        session: record.get("sessionId")?.as_str()?.to_string(),
        fault: HookFault {
            tool_use_id: attachment.get("toolUseID")?.as_str()?.to_string(),
            hook_event: attachment.get("hookEvent")?.as_str()?.to_string(),
            exit_code,
            at: record.get("timestamp")?.as_str()?.to_string(),
            host_wide: false,
            quick_silent: exit_code == 66
                && stderr.trim().is_empty()
                && attachment.get("durationMs").and_then(Value::as_i64).is_some_and(|ms| ms < QUICK_SILENT_MS),
        },
        cause: cause_in_words(exit_code, stderr),
    })
}

/// Every THOR hook launch failure in the transcripts under `root` that were
/// written to since `since_unix` (by file time), oldest first. Only a file
/// changed in that span is opened, and a line is parsed only when it carries
/// the record's type, so a week of transcripts stays cheap to read.
pub fn faults_since(root: &Path, since_unix: i64) -> Vec<Scanned> {
    let mut files: Vec<PathBuf> = Vec::new();
    crate::attest::walk_jsonl(root, &mut files, 0);
    let mut found: Vec<Scanned> = files
        .iter()
        .filter(|file| {
            std::fs::metadata(file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .is_some_and(|t| t.as_secs() as i64 >= since_unix)
        })
        .flat_map(|file| faults_in_file(file))
        .collect();
    found.sort_by(|a, b| a.fault.at.cmp(&b.fault.at));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machine's own log, as the tests see it: it never logged a shutdown, restart or sleep.
    fn never_stopping(_unix: i64) -> bool {
        false
    }

    /// The ONE test that asks the real machine log (on Windows it runs `wevtutil` once): a moment
    /// long before any machine logged anything is not a shutdown, and the question is answered
    /// within its time limit rather than failing or hanging.
    #[test]
    fn the_real_machine_log_names_no_shutdown_at_the_start_of_the_epoch() {
        assert!(!machine_was_stopping_near(0));
    }

    const SESSION: &str = "3f2ac470-767e-4df0-9ef3-2b89ed671524";

    /// The shape Claude Code wrote when a security product
    /// blocked serve.exe (names and paths made up).
    fn failure_line(command: &str, exit: i64, stderr: &str, id: &str) -> String {
        failure_line_at(command, exit, stderr, id, "2026-10-06T22:29:00.231Z")
    }

    fn failure_line_at(command: &str, exit: i64, stderr: &str, id: &str, at: &str) -> String {
        serde_json::json!({
            "attachment": {
                "type": "hook_non_blocking_error",
                "hookName": "SessionStart:startup",
                "toolUseID": id,
                "hookEvent": "SessionStart",
                "stderr": stderr,
                "stdout": "",
                "exitCode": exit,
                "command": command,
                "durationMs": 1316
            },
            "type": "attachment",
            "timestamp": at,
            "sessionId": SESSION,
        })
        .to_string()
    }

    const OURS: &str = "\"C:\\\\Users\\\\someone\\\\thor2\\\\bin\\\\serve.exe\" --db \"C:\\\\Users\\\\someone\\\\thor2\\\\thor.db\" hook";

    #[test]
    fn only_thors_own_hook_command_counts() {
        assert!(is_thor_hook_command("\"C:\\Users\\someone\\thor2\\bin\\serve.exe\" --db \"C:\\x\\thor.db\" hook"));
        assert!(is_thor_hook_command("\"/home/someone/thor2/bin/serve\" --db \"/home/someone/thor.db\" hook"));
        assert!(!is_thor_hook_command("\"C:\\thor2\\bin\\backup.exe\" --db \"C:\\x\\thor.db\" --repo \"C:\\b\""));
        assert!(!is_thor_hook_command("\"C:\\tools\\other.exe\" hook"));
        assert!(!is_thor_hook_command("\"C:\\thor2\\bin\\serve.exe\" --db \"C:\\x\\thor.db\" status"));
    }

    #[test]
    fn the_exec_form_of_thors_hook_is_recognised_too() {
        // program and arguments joined, every word quoted
        assert!(is_thor_hook_command("\"C:\\Users\\someone\\thor2\\serve.exe\" \"--db\" \"C:\\x\\thor.db\" \"hook\""));
        // joined, only the program quoted (a path with spaces)
        assert!(is_thor_hook_command("\"C:\\Program Files\\thor2\\serve.exe\" --db C:\\x\\thor.db hook"));
        // the bare program path, arguments recorded elsewhere
        assert!(is_thor_hook_command("C:\\Users\\someone\\thor2\\serve.exe"));
        assert!(is_thor_hook_command("\"C:\\Users\\someone\\thor2\\serve.exe\""));
        // still not ours
        assert!(!is_thor_hook_command("\"C:\\thor2\\backup.exe\" \"--db\" \"C:\\x\\thor.db\" \"hook\""));
        assert!(!is_thor_hook_command("\"C:\\thor2\\serve.exe\" \"--db\" \"C:\\x\\thor.db\" \"status\""));
        assert!(!is_thor_hook_command("node"));
    }

    #[test]
    fn an_attachment_with_args_is_read_as_one_command() {
        let attachment = serde_json::json!({"command": "C:\\thor2\\serve.exe", "args": ["--db", "C:\\x\\thor.db", "hook"]});
        let line = crate::missing_programs::hook_command_line(&attachment).unwrap();
        assert!(is_thor_hook_command(&line), "{line}");
        let plain = serde_json::json!({"command": "C:\\thor2\\serve.exe --db C:\\x\\thor.db hook"});
        assert!(is_thor_hook_command(&crate::missing_programs::hook_command_line(&plain).unwrap()));
    }

    #[test]
    fn the_cause_is_said_in_plain_words() {
        assert!(cause_in_words(126, "serve.exe: Permission denied").contains("blocked"));
        assert!(cause_in_words(1, "x: Permission denied").contains("blocked"));
        assert!(cause_in_words(127, "").contains("not found"));
        assert!(cause_in_words(1, "Unexpected token 'db' in expression").contains("wrong shell"));
        assert_eq!(cause_in_words(66, ""), "the hook could not run");
    }

    #[test]
    fn a_transcript_yields_only_thor_launch_failures() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{SESSION}.jsonl"));
        let lines = [
            "{\"type\":\"user\",\"message\":\"the words hook_non_blocking_error in a chat are no record\"}".to_string(),
            failure_line(OURS, 126, "serve.exe: Permission denied", "toolu-1"),
            failure_line("\"C:\\\\x\\\\other.exe\" hook", 1, "no", "toolu-2"),
            "not json but mentions hook_non_blocking_error".to_string(),
            failure_line(OURS, 66, "", "toolu-3"),
        ];
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        let found = faults_in_file_with(&file, &never_stopping);
        let ids: Vec<&str> = found.iter().map(|s| s.fault.tool_use_id.as_str()).collect();
        assert_eq!(ids, ["toolu-1", "toolu-3"]);
        assert_eq!((found[0].fault.hook_event.as_str(), found[0].fault.exit_code), ("SessionStart", 126));
        assert_eq!(found[0].session, SESSION);
        assert!(found[0].cause.contains("blocked"));
        assert!(faults_in_file_with(&dir.path().join("missing.jsonl"), &never_stopping).is_empty());
    }

    #[test]
    fn the_stop_records_each_launch_failure_of_its_session_once() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let lines = [failure_line(OURS, 126, "", "toolu-1"), failure_line(OURS, 126, "", "toolu-2")];
        std::fs::write(project.join(format!("{SESSION}.jsonl")), lines.join("\n") + "\n").unwrap();
        let mut store = thor_core::event_store::EventStore::in_memory().unwrap();
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 2);
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 0, "a second Stop adds nothing");
        let events = store.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap();
        assert_eq!(model::store::hook_faults_in(&events).len(), 2);
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, None, &never_stopping), 0, "no transcripts folder: nothing");
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, "not-a-session", Some(dir.path()), &never_stopping), 0);
    }

    #[test]
    fn a_stop_out_of_time_leaves_the_failures_for_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let lines = [failure_line(OURS, 126, "", "toolu-1")];
        std::fs::write(project.join(format!("{SESSION}.jsonl")), lines.join("\n") + "\n").unwrap();
        let mut store = thor_core::event_store::EventStore::in_memory().unwrap();
        assert_eq!(crate::attest::record_hook_faults_until(&mut store, SESSION, Some(dir.path()), &|| false, &never_stopping), 0);
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 1, "the next Stop records it");
    }

    /// Rewrite `from` as `to` in the transcript, in place: the file keeps its length, so a scan
    /// that starts behind the change never sees it, and one that starts at the front finds a
    /// different failure.
    fn change_in_place(file: &std::path::Path, from: &str, to: &str) {
        assert_eq!(from.len(), to.len());
        let text = std::fs::read_to_string(file).unwrap();
        assert!(text.contains(from));
        std::fs::write(file, text.replace(from, to)).unwrap();
    }

    /// THE STOP READS ONLY WHAT IS NEW. One main transcript was over 200 MB and every Stop read
    /// all of it again. A second Stop reads nothing, a grown file only its new lines, and a file
    /// that shrank (rewritten) is read from the start again.
    #[test]
    fn a_stop_reads_a_transcript_from_where_the_last_one_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let file = project.join(format!("{SESSION}.jsonl"));
        let first = [failure_line(OURS, 126, "", "toolu-1"), failure_line(OURS, 126, "", "toolu-2")].join("\n") + "\n";
        std::fs::write(&file, &first).unwrap();
        let mut store = thor_core::event_store::EventStore::new(&dir.path().join("thor.db")).unwrap();
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 2, "the first Stop reads the whole file");
        assert!(dir.path().join(crate::transcript_cursor::FILE_NAME).exists(), "the cursor is kept beside the store");

        // A line changed behind the cursor is never looked at: a Stop that read the old bytes again would find a new failure.
        change_in_place(&file, "toolu-1", "toolu-5");
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 0, "a second Stop reads no old bytes");

        let more = [failure_line(OURS, 126, "", "toolu-3")].join("\n") + "\n";
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(more.as_bytes()).unwrap();
        }
        change_in_place(&file, "toolu-2", "toolu-6");
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 1, "only the new bytes are read");

        // The file is replaced by a shorter one: read from byte 0 again.
        let shorter = failure_line(OURS, 126, "", "toolu-9") + "\n";
        assert!(shorter.len() < first.len() + more.len());
        std::fs::write(&file, &shorter).unwrap();
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 1, "a shrunk file is read from the start");
    }

    /// THE HOST-WIDE DECISION DOES NOT DEPEND ON WHERE A SCAN STARTS. A failure of another
    /// program just before the old cursor, or one written just after a failure of THOR's that the
    /// last scan already handed back, gave a different answer than one scan from byte 0.
    #[test]
    fn scans_that_start_midway_decide_host_wide_as_one_scan_from_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{SESSION}.jsonl"));
        let at = |minute: u32, second: u32| format!("2026-10-06T22:{minute:02}:{second:02}.000Z");
        let ms = |text: &str| millis_of_timestamp(text).unwrap();
        let append = |lines: &[String]| {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&file).unwrap();
            for line in lines {
                writeln!(f, "{line}").unwrap();
            }
        };
        let other = |minute: u32, second: u32| failure_line_at(NODE_HOOK, 66, "", &format!("o{minute}"), &at(minute, second));
        let ours = |id: &str, minute: u32, second: u32| failure_line_at(OURS, 66, "", id, &at(minute, second));
        let everything_settled = i64::MAX;
        let (mut carry, mut start, mut got) = (ScanCarry::default(), 0, Vec::new());
        let mut scan = |now_ms: i64, got: &mut Vec<(String, bool)>| {
            let (found, end) = faults_in_file_from(&file, start, &mut carry, now_ms, &|_| false);
            got.extend(found.into_iter().map(|s| (s.fault.tool_use_id, s.fault.host_wide)));
            start = end;
        };
        // 1. An other-program failure, then the cursor.
        append(&[other(29, 10)]);
        scan(everything_settled, &mut got);
        // 2. Its partner of THOR's lands after the cursor; and a failure of THOR's that an other
        //    program's failure is about to follow (the scan is a moment after it was written).
        append(&[ours("after", 29, 11), ours("before", 30, 10)]);
        scan(ms(&at(30, 10)) + 1_000, &mut got);
        assert_eq!(got, vec![("after".to_string(), true)], "the recent failure waits to be settled");
        // 3. The other program's failure arrives; a lone failure of THOR's far from any.
        append(&[other(30, 11), ours("lone", 31, 30)]);
        scan(everything_settled, &mut got);
        got.sort();
        let mut whole = faults_in_file_with(&file, &|_| false).into_iter().map(|s| (s.fault.tool_use_id, s.fault.host_wide)).collect::<Vec<_>>();
        whole.sort();
        assert_eq!(got, whole, "the same as one scan from byte 0");
        assert_eq!(whole, vec![("after".into(), true), ("before".into(), true), ("lone".into(), false)]);
    }

    /// A failure that is the very last line of a session, held back for being too young to settle,
    /// is recorded although that session never stops again: the next hook call of any session
    /// finds it (`attest::record_held_hook_faults`).
    #[test]
    fn a_failure_held_back_at_the_end_of_a_session_is_recorded_by_a_later_call_of_another_session() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        // The Stop reads the real clock, so the failure is as young as the clock allows.
        let now = crate::time::now_unix();
        let line = failure_line_at(OURS, 126, "", "toolu-last", &crate::time::iso8601_from_unix(now));
        std::fs::write(project.join(format!("{SESSION}.jsonl")), line + "\n").unwrap();
        let db = dir.path().join("thor.db");
        let mut store = thor_core::event_store::EventStore::new(&db).unwrap();

        // The session's last Stop: the failure is too young to settle and is held back.
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 0);
        let reader = thor_core::event_store::EventStore::new(&db).unwrap();
        let events = || model::store::hook_faults_in(&reader.get_events_by_entity(&model::store::hook_fault_entity(SESSION)).unwrap()).len();
        assert_eq!(events(), 0);
        // The session never stops again. A call of another session a moment later finds it still young...
        assert_eq!(crate::attest::record_held_hook_faults_with(&mut store, now * 1000 + 2_000, &never_stopping), 0);
        // ... and one after it has settled records it, from a store the session itself never opened.
        let mut other = thor_core::event_store::EventStore::new(&db).unwrap();
        assert_eq!(crate::attest::record_held_hook_faults_with(&mut other, now * 1000 + 60_000, &never_stopping), 1);
        assert_eq!(events(), 1, "recorded for the session that never stopped again");
        assert_eq!(crate::attest::record_held_hook_faults_with(&mut other, now * 1000 + 120_000, &never_stopping), 0, "once only");
    }

    /// A line that was only half written at the last Stop is read whole at the next one.
    #[test]
    fn a_line_cut_at_the_old_end_is_read_whole_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let file = project.join(format!("{SESSION}.jsonl"));
        let whole = failure_line(OURS, 126, "", "toolu-1");
        let (front, back) = whole.split_at(whole.len() / 2);
        std::fs::write(&file, front).unwrap();
        let mut store = thor_core::event_store::EventStore::new(&dir.path().join("thor.db")).unwrap();
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 0, "half a line is no record");
        std::fs::write(&file, format!("{front}{back}\n")).unwrap();
        assert_eq!(crate::attest::record_hook_faults_in(&mut store, SESSION, Some(dir.path()), &never_stopping), 1);
    }

    #[test]
    fn faults_since_reads_only_recently_written_files_under_every_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join(format!("{SESSION}.jsonl")), failure_line(OURS, 126, "", "toolu-9") + "\n").unwrap();
        assert_eq!(faults_since(dir.path(), 0).len(), 1);
        let future = crate::time::now_unix() + 3600;
        assert!(faults_since(dir.path(), future).is_empty(), "a file older than the span is not opened");
        assert!(faults_since(&dir.path().join("nowhere"), 0).is_empty());
    }

    const NODE_HOOK: &str = "node C:/Users/someone/.claude/hooks/precommit-gate.js";

    /// Sleep failures recorded before THOR classified them are not THOR's: a reader asks the
    /// transcript again, with the rule used at record time.
    #[test]
    fn a_failure_recorded_before_the_classification_is_found_host_wide_by_a_later_read() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("C--Users-someone-dev-demo");
        std::fs::create_dir_all(&project).unwrap();
        let lines = [
            failure_line_at(OURS, 66, "", "toolu-sleep", "2026-10-06T04:18:12.100Z"),
            failure_line_at(NODE_HOOK, 66, "", "toolu-node", "2026-10-06T04:18:12.900Z"),
            failure_line_at(OURS, 126, "", "toolu-thor", "2026-10-06T09:00:00.000Z"),
        ];
        std::fs::write(project.join(format!("{SESSION}.jsonl")), lines.join("\n") + "\n").unwrap();
        let mut store = thor_core::event_store::EventStore::in_memory().unwrap();
        // The legacy record: no host_wide mark, as the build before the classification wrote it.
        let entity = model::store::hook_fault_entity(SESSION);
        for (id, exit, at) in [("toolu-sleep", 66, "2026-10-06T04:18:12.100Z"), ("toolu-thor", 126, "2026-10-06T09:00:00.000Z")] {
            let body = serde_json::json!({"hook_fault": {"tool_use_id": id, "hook_event": "PreToolUse", "exit_code": exit, "at": at}});
            let kind = thor_core::event_store::EventKind::GateStoodAside;
            store.append_event(SESSION, SESSION, model::store::ATTESTER_ACTOR, kind, &entity, None, &body.to_string()).unwrap();
        }
        let until = store.get_next_seq().unwrap() - 1;
        let found = crate::attest::host_wide_recorded_faults(&store, 0, until, Some(dir.path()), &never_stopping);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["toolu-sleep".to_string()], "the lone failure stays THOR's");
        assert!(crate::attest::host_wide_recorded_faults(&store, 0, until, None, &never_stopping).is_empty(), "no transcripts folder: as recorded");
        assert!(crate::attest::host_wide_recorded_faults(&store, until, until, Some(dir.path()), &never_stopping).is_empty(), "outside the window");
        let gone = tempfile::tempdir().unwrap();
        assert!(crate::attest::host_wide_recorded_faults(&store, 0, until, Some(gone.path()), &never_stopping).is_empty(), "transcript gone: as recorded");
    }

    fn host_wide_of(lines: &[String]) -> Vec<(String, bool)> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{SESSION}.jsonl"));
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        faults_in_file_with(&file, &|_| false).into_iter().map(|s| (s.fault.tool_use_id, s.fault.host_wide)).collect()
    }

    /// Windows logged a shutdown (event 1074) in the very second a lone THOR hook
    /// failed with exit 66, and no other hook failed: the machine's log decides.
    #[test]
    fn a_lone_failure_beside_a_logged_shutdown_is_host_wide() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{SESSION}.jsonl"));
        let at = "2026-10-21T16:43:28.400Z";
        std::fs::write(&file, failure_line_at(OURS, 66, "", "toolu-1", at) + "\n").unwrap();
        let unix = crate::eval_filing::unix_of_timestamp(at).unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let found = faults_in_file_with(&file, &|t| {
            asked.borrow_mut().push(t);
            t == unix
        });
        assert!(found[0].fault.host_wide, "the machine logged a shutdown in that second");
        assert_eq!(*asked.borrow(), [unix]);
        assert!(!faults_in_file_with(&file, &|_| false)[0].fault.host_wide, "log unreadable or silent: as today");
    }

    #[test]
    fn exit_66_with_no_stderr_and_under_500_ms_is_marked_quick_silent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{SESSION}.jsonl"));
        let line = |exit: i64, stderr: &str, ms: i64, id: &str| {
            failure_line(OURS, exit, stderr, id).replace("\"durationMs\":1316", &format!("\"durationMs\":{ms}"))
        };
        let lines = [
            line(66, "", 120, "quick"),
            line(66, "", 900, "slow"),
            line(66, "boom", 120, "noisy"),
            line(126, "", 120, "other-code"),
        ];
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        let marks: Vec<(String, bool)> =
            faults_in_file_with(&file, &|_| false).into_iter().map(|s| (s.fault.tool_use_id, s.fault.quick_silent)).collect();
        assert_eq!(
            marks,
            [("quick".to_string(), true), ("slow".to_string(), false), ("noisy".to_string(), false), ("other-code".to_string(), false)]
        );
    }

    /// Two THOR hooks and a node hook failed in the same second with exit 66 and
    /// no output: that is the machine going to sleep, not THOR.
    #[test]
    fn a_thor_failure_beside_another_programs_failure_in_the_same_second_is_host_wide() {
        let lines = [
            failure_line_at(OURS, 66, "", "toolu-1", "2026-10-06T04:18:12.100Z"),
            failure_line_at(NODE_HOOK, 66, "", "toolu-node", "2026-10-06T04:18:12.900Z"),
            failure_line_at(OURS, 66, "", "toolu-2", "2026-10-06T04:18:13.400Z"),
        ];
        assert_eq!(host_wide_of(&lines), [("toolu-1".to_string(), true), ("toolu-2".to_string(), true)]);
    }

    #[test]
    fn a_lone_thor_failure_is_still_thors() {
        let lines = [failure_line_at(OURS, 66, "", "toolu-1", "2026-10-06T04:18:12.100Z")];
        assert_eq!(host_wide_of(&lines), [("toolu-1".to_string(), false)]);
    }

    /// Only the same exit code, within the window, from a program that is not
    /// THOR's own counts.
    #[test]
    fn another_failure_that_is_too_far_away_or_of_another_code_or_thors_own_does_not_count() {
        let far = [
            failure_line_at(OURS, 66, "", "toolu-1", "2026-10-06T04:18:12.000Z"),
            failure_line_at(NODE_HOOK, 66, "", "toolu-node", "2026-10-06T04:18:15.000Z"),
        ];
        assert_eq!(host_wide_of(&far), [("toolu-1".to_string(), false)], "3 s apart is not the same moment");
        let other_code = [
            failure_line_at(OURS, 66, "", "toolu-1", "2026-10-06T04:18:12.000Z"),
            failure_line_at(NODE_HOOK, 1, "", "toolu-node", "2026-10-06T04:18:12.000Z"),
        ];
        assert_eq!(host_wide_of(&other_code), [("toolu-1".to_string(), false)], "another exit code is another cause");
        let backup = [
            failure_line_at(OURS, 66, "", "toolu-1", "2026-10-06T04:18:12.000Z"),
            failure_line_at("\"C:\\x\\thor2\\bin\\backup.exe\" --db \"d\"", 66, "", "toolu-b", "2026-10-06T04:18:12.000Z"),
        ];
        assert_eq!(host_wide_of(&backup), [("toolu-1".to_string(), false)], "THOR's own program is not evidence of the machine");
    }

    #[test]
    fn a_timestamp_is_read_to_the_millisecond() {
        assert_eq!(millis_of_timestamp("2026-10-06T04:18:12.100Z").unwrap() % 1000, 100);
        assert_eq!(millis_of_timestamp("2026-10-06T04:18:12.5Z").unwrap() % 1000, 500);
        assert_eq!(millis_of_timestamp("2026-10-06T04:18:12Z").unwrap() % 1000, 0);
    }
}
