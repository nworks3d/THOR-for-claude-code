//! The two health lines about THOR failing to run at all: the installed programs
//! built from different sources, and hooks Claude Code could not start.
use super::*;
use serve::hook_faults::Scanned;

fn version(program: &str, id: &str) -> Option<String> {
    Some(format!("{program} 2.5.0 (build {id})\n"))
}

#[test]
fn programs_of_one_build_are_not_a_finding() {
    let same = [("serve.exe", version("serve", "aaaaaaaaaaaa")), ("mcp.exe", version("mcp", "aaaaaaaaaaaa"))];
    assert_eq!(version_skew_words(&same), None);
}

#[test]
fn programs_of_two_builds_are_named_with_both_ids_and_the_way_on() {
    let skewed = [
        ("serve.exe", version("serve", "aaaaaaaaaaaa")),
        ("mcp.exe", version("mcp", "bbbbbbbbbbbb")),
        ("doctor.exe", version("doctor", "aaaaaaaaaaaa")),
    ];
    let line = version_skew_words(&skewed).expect("two builds");
    assert!(line.contains("serve.exe is build aaaaaaaaaaaa") && line.contains("mcp.exe is build bbbbbbbbbbbb"), "{line}");
    assert!(line.contains("come from different builds") && line.contains("Evaluation filings still count"), "{line}");
    assert!(line.contains("only when a \"tool server:\" line is also printed"), "{line}");
    assert!(!line.contains("refused") && !line.contains("run install.exe again"), "no order to reinstall or restart: {line}");
    assert!(line.is_ascii() && !line.contains('\n'), "one plain line: {line}");
}

/// Field test 15, C2 (collect 18): the line names the machine-section
/// renderer of each program and says plainly whether filings count. Two
/// builds that render alike are a serve-only install, not a dead report.
#[test]
fn the_line_names_each_renderer_and_says_whether_filings_count() {
    let line_of = |serve_renderer: u32, mcp_renderer: u32| {
        let versioned = |program: &str, id: &str, renderer: u32| Some(format!("{program} 2.5.0 (build {id}, renderer {renderer})\n"));
        version_skew_words(&[
            ("serve.exe", versioned("serve", "aaaaaaaaaaaa", serve_renderer)),
            ("mcp.exe", versioned("mcp", "bbbbbbbbbbbb", mcp_renderer)),
        ])
        .expect("two builds")
    };
    let alike = line_of(7, 7);
    assert!(alike.contains("serve.exe is build aaaaaaaaaaaa (renderer 7)") && alike.contains("mcp.exe is build bbbbbbbbbbbb (renderer 7)"), "{alike}");
    assert!(alike.contains("Renderers match: evaluation filings count") && !alike.contains("restart Claude"), "{alike}");
    let apart = line_of(7, 6);
    assert!(apart.contains("(renderer 6)") && apart.contains("Renderers differ") && apart.contains("restart Claude"), "{apart}");
    assert!(!apart.contains("Renderers match"), "{apart}");
}

#[test]
fn a_program_that_prints_no_build_id_is_older_than_the_others() {
    let mixed = [("serve.exe", version("serve", "aaaaaaaaaaaa")), ("mcp.exe", Some("mcp 2.5.0\n".to_string()))];
    let line = version_skew_words(&mixed).expect("one program is older");
    assert!(line.contains("mcp.exe prints no build id") && line.contains("older"), "{line}");
    let both_old = [("serve.exe", Some("serve 2.5.0\n".to_string())), ("mcp.exe", Some("mcp 2.5.0\n".to_string()))];
    assert_eq!(version_skew_words(&both_old), None, "nothing to compare");
}

#[test]
fn a_program_that_could_not_be_run_or_is_missing_is_left_to_the_install_check() {
    let missing = [("serve.exe", version("serve", "aaaaaaaaaaaa")), ("mcp.exe", None)];
    assert_eq!(version_skew_words(&missing), None);
}

fn fault(at: &str, event: &str, exit: i64, cause: &'static str) -> Scanned {
    Scanned {
        session: "3f2ac470-767e-4df0-9ef3-2b89ed671524".to_string(),
        fault: model::store::HookFault {
            tool_use_id: format!("toolu-{at}"),
            hook_event: event.to_string(),
            exit_code: exit,
            at: at.to_string(),
            host_wide: false,
            quick_silent: false,
        },
        cause,
    }
}

#[test]
fn no_failures_and_no_blocks_is_silent() {
    assert_eq!(hook_failures_words(&[], &[]), None);
}

#[test]
fn hook_failures_give_one_line_with_the_count_the_last_time_and_the_cause() {
    let faults = [
        fault("2026-10-05T08:00:00.000Z", "PreToolUse", 66, "the hook could not run"),
        fault("2026-10-06T22:29:00.231Z", "SessionStart", 126, "the program was blocked or could not be opened (x)"),
    ];
    let line = hook_failures_words(&faults, &[]).expect("two failures");
    assert!(!line.contains('\n'), "one plain line: {line}");
    assert!(line.starts_with("hook launch failures: 2 in the last 7 days, the last at 2026-10-06T22:29:00.231Z"), "{line}");
    assert!(line.contains("SessionStart, exit 126: the program was blocked"), "{line}");
    assert!(line.contains("never reached the session") && line.contains("restart Claude"), "{line}");
}

#[test]
fn host_wide_failures_are_said_apart_and_are_not_thors() {
    let mut sleeping = fault("2026-10-06T04:18:12.100Z", "PreToolUse", 66, "the hook could not run");
    sleeping.fault.host_wide = true;
    let only = hook_failures_words(std::slice::from_ref(&sleeping), &[]).expect("said apart");
    assert!(only.starts_with("1 hook(s) failed while the machine was going to sleep or shutting down - not THOR"), "{only}");
    assert!(!only.contains("hook launch failures") && !only.contains("restart Claude"), "no THOR alarm: {only}");
    assert!(only.contains("Nothing to do"), "{only}");

    let mixed = hook_failures_words(&[sleeping, fault("2026-10-06T22:29:00.231Z", "Stop", 126, "blocked")], &[]).unwrap();
    assert!(mixed.starts_with("hook launch failures: 1 in the last 7 days"), "only the real one is counted: {mixed}");
    assert!(mixed.contains("1 hook(s) failed while the machine was going to sleep"), "{mixed}");
}
#[test]
fn windows_code_integrity_blocks_are_named_with_their_count_and_last_time() {
    let blocks = [1_791_000_000, 1_791_100_000];
    let line = hook_failures_words(&[], &blocks).expect("two blocks");
    assert!(line.contains("Windows Code Integrity blocked a THOR program 2 time(s)"), "{line}");
    assert!(line.contains(&serve::time::iso8601_from_unix(1_791_100_000)), "{line}");
    let both = hook_failures_words(&[fault("2026-10-06T22:29:00.231Z", "Stop", 126, "blocked")], &blocks).unwrap();
    assert!(both.contains("1 in the last 7 days") && both.contains("Code Integrity blocked a THOR program 2 time(s)"), "{both}");
}

#[test]
fn a_code_integrity_message_counts_only_when_it_names_a_thor_program() {
    let ours = "Code Integrity determined that a process (\\Device\\HarddiskVolume3\\Users\\someone\\thor2\\bin\\serve.exe) attempted to load x.dll";
    let other = "Code Integrity determined that a process (\\Device\\HarddiskVolume3\\Users\\someone\\.rustup\\bin\\rustc.exe) attempted to load y.dll";
    assert!(names_a_thor_program(ours));
    assert!(names_a_thor_program("a process (\\Device\\HarddiskVolume3\\tools\\mcp.exe) was blocked"));
    assert!(!names_a_thor_program(other));
    let text = format!("1791100000|{ours}\n1791000000|{other}\nnot a line\n1700000000|{ours}\n");
    assert_eq!(parse_code_integrity_events(&text, 1_790_000_000), vec![1_791_100_000], "only a THOR program, only inside the span");
}

#[test]
fn the_line_reads_the_transcripts_of_the_last_week_only() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("C--Users-someone-dev-demo");
    std::fs::create_dir_all(&project).unwrap();
    let record = serde_json::json!({
        "attachment": {
            "type": "hook_non_blocking_error",
            "toolUseID": "toolu-1",
            "hookEvent": "SessionStart",
            "stderr": "serve.exe: Permission denied",
            "exitCode": 126,
            "command": "\"C:\\thor2\\bin\\serve.exe\" --db \"C:\\thor2\\thor.db\" hook"
        },
        "timestamp": serve::time::iso8601_from_unix(serve::time::now_unix() - 3600),
        "sessionId": "3f2ac470-767e-4df0-9ef3-2b89ed671524",
    });
    std::fs::write(project.join("3f2ac470-767e-4df0-9ef3-2b89ed671524.jsonl"), record.to_string() + "\n").unwrap();
    let now = serve::time::now_unix();
    let line = HookFailures::scan_in(Some(dir.path()), Vec::new(), now).line().expect("the failure is found");
    assert!(line.contains("1 in the last 7 days"), "{line}");
    let far_future = now + 30 * 86_400;
    assert_eq!(HookFailures::scan_in(Some(dir.path()), Vec::new(), far_future).line(), None, "a month later the file is older than the span");
    assert_eq!(HookFailures::scan_in(None, Vec::new(), now).line(), None, "no transcripts folder, nothing to read");
}

#[test]
fn an_event_log_that_could_not_be_read_is_said_not_taken_for_no_blocks() {
    let unread = HookFailures { blocks_unchecked: Some("PowerShell failed: access denied".to_string()), ..Default::default() };
    let line = unread.line().expect("a log that could not be read is a line");
    assert!(line.contains("could not be checked") && line.contains("access denied"), "{line}");
    assert_eq!(HookFailures::default().line(), None, "a log that was read and holds nothing stays silent");
}

#[cfg(windows)]
#[test]
fn a_powershell_that_fails_is_an_error_with_its_reason_and_one_that_works_gives_its_text() {
    use super::super::program_versions::powershell_text;
    let limit = std::time::Duration::from_secs(60);
    assert_eq!(powershell_text("'abc'", limit).unwrap().trim(), "abc");
    let why = powershell_text("[Console]::Error.WriteLine('no access'); exit 1", limit).unwrap_err();
    assert!(why.contains("no access"), "{why}");
}
