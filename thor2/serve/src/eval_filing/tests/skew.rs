#![cfg(test)]

use super::*;

/// A tool server that would write a dead report is refused
/// BEFORE it writes, with the plain fix, by comparing the renderer revision it
/// renders with against the one the installed checker prints.
#[test]
fn a_filing_the_installed_checker_could_not_count_is_refused_before_it_is_written() {
    let own = model::gate::MACHINE_RENDERER_REV;
    let same = serve_version(own);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some(&same)), None, "the same format: nothing to say");
    let newer = checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some(&serve_version(own + 1))).expect("a newer checker");
    assert!(newer.starts_with("REFUSED: this tool server renders the evaluation machine section in format"), "{newer}");
    assert!(newer.contains(&format!("format {own}")) && newer.contains(&format!("reads format {}", own + 1)), "{newer}");
    assert!(newer.contains("Nothing was written") && newer.contains("restart Claude"), "{newer}");
    assert!(newer.contains("end your turn") && newer.contains("DONE WHEN"), "{newer}");
    assert!(checker_skew_refusal(own + 1, model::gate::FILING_FORMAT_REV, Some(&serve_version(own))).is_some(), "a tool server newer than the checker is skew too");
    // Never a new way to block: a checker that cannot be run, or prints no revision, refuses nothing.
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, None), None);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some("serve 2.5.0 (build 0123456789ab)\n")), None);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some("")), None);
    let nowhere = tempfile::tempdir().unwrap();
    assert_eq!(installed_checker_version(nowhere.path()), None, "no serve program beside it");
}

pub(crate) fn serve_version(revision: u32) -> String {
    format!("serve 2.5.0 (build 0123456789ab, renderer {revision})\n")
}

/// A session whose filing was refused as version skew is told, in one line and
/// without a hold, to restart; once its transcript shows it started again it is
/// asked normally.
#[test]
fn after_a_skew_the_session_is_told_to_restart_until_it_has_started_again() {
    let mut fx = Fx::new();
    let root = fx.root();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&root, S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
    let older = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV - 1);
    let skewed = block.replacen(&current, &older, 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(written[0].why.starts_with(model::store::SKEW_WHY), "{}", written[0].why);

    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S1, None), None, "no transcripts folder: fail open");
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S2, Some(&root)), None, "another session's skew is not this one's");
    assert_eq!(skew_awaiting_restart(&fx.store, "other", S1, Some(&root)), None, "another project");
    let line = skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).expect("not restarted yet");
    assert!(line.contains("Restart Claude; the evaluation is asked again after the restart"), "{line}");
    assert!(line.contains("eval-fxp-2026-09-28") && line.contains("does not hold the turn"), "{line}");

    let filed = unix_of_timestamp(written[0].filed_at.as_deref().expect("the skewed filing has its time")).unwrap();
    let session_start = |name: &str, at: i64| {
        serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": name, "hookEvent": "SessionStart", "exitCode": 0},
            "timestamp": crate::time::iso8601_from_unix(at),
            "sessionId": S1,
        })
        .to_string()
    };
    // A start BEFORE the filing, and a compaction after it, restart no tool server.
    main_transcript(&root, S1).raw(&session_start("SessionStart:resume", filed - 3600)).raw(&session_start("SessionStart:compact", filed + 60)).write();
    assert!(skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).is_some(), "neither of those is a restart");
    // A resume after it is.
    main_transcript(&root, S1).raw(&session_start("SessionStart:resume", filed + 600)).write();
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)), None, "restarted: asked normally again");
}

/// Another session's NEWER dead report of the project must not hide this
/// session's own skew-refused one: the session is still
/// told to restart, not asked and held again.
#[test]
fn another_sessions_newer_dead_report_does_not_hide_this_sessions_skew() {
    let mut fx = Fx::new();
    let root = fx.root();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&root, S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
    let older = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV - 1);
    let skewed = block.replacen(&current, &older, 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
    let mine = fx.stop();
    assert!(mine[0].why.starts_with(model::store::SKEW_WHY), "{}", mine[0].why);

    // The other session files a newer report that does not count either.
    let theirs = report("eval-fxp-2026-09-29", "fxp", "TLDR: also nothing.");
    filed_past_the_gate(&mut fx, S2, &theirs, &theirs.text, "toolu_s2");
    crate::attest::record_write_verifications_in(&mut fx.store, S2, Some(&root));
    let written = validate_new_reports(&mut fx.store, Some(&root), S2);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(!written[0].valid && !written[0].why.starts_with(model::store::SKEW_WHY), "{}", written[0].why);
    let newest = newest_invalid_report(&fx.store, Some("fxp")).expect("an invalid report");
    assert_eq!(newest.0, "eval-fxp-2026-09-29", "the other session's report is the project's newest dead one");

    let line = skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).expect("S1 is still told to restart");
    assert!(line.contains("eval-fxp-2026-09-28"), "names its own report: {line}");
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S2, Some(&root)), None, "S2 has no skew of its own");
}

/// A `SessionStart:<how>` record of a session transcript at unix time `at`.
pub(crate) fn session_start_line(how: &str, at: i64, session: &str) -> String {
    serde_json::json!({
        "type": "attachment",
        "attachment": {"type": "hook_success", "hookName": format!("SessionStart:{how}"), "hookEvent": "SessionStart", "exitCode": 0},
        "timestamp": crate::time::iso8601_from_unix(at),
        "sessionId": session,
    })
    .to_string()
}

/// An installed tool server file whose modification time is `at`.
pub(crate) fn mcp_installed_at(dir: &Path, at: i64) -> PathBuf {
    let path = dir.join("mcp.exe");
    std::fs::write(&path, b"mcp").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(at as u64)).unwrap();
    path
}

/// A session that started before the tool server was replaced is told to
/// restart, with no hold; one that started after it is asked normally; and
/// every unreadable case fails open.
#[test]
fn a_session_older_than_the_installed_tool_server_is_told_to_restart_and_a_fresh_one_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let installed = now - 3600;
    let mcp = mcp_installed_at(fx.dir.path(), installed);

    // Started two hours ago: older than the install an hour ago.
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();
    let line = tool_server_stale(S1, Some(&root), Some(&mcp), None).expect("older than the installed tool server").line;
    assert!(line.contains("Restart Claude; the evaluation is asked again after the restart"), "{line}");
    assert!(line.contains("does not hold the turn"), "{line}");

    // Its LAST start counts, and a compaction is no start.
    main_transcript(&root, S1).raw(&session_start_line("compact", now - 60, S1)).write();
    assert!(tool_server_stale(S1, Some(&root), Some(&mcp), None).is_some(), "a compaction restarts no tool server");
    main_transcript(&root, S1).raw(&session_start_line("resume", now - 1800, S1)).write();
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&mcp), None), None, "resumed after the install: asked normally");

    // A fresh session (started after the install) is asked normally.
    main_transcript(&root, S2).raw(&session_start_line("startup", now - 600, S2)).write();
    assert_eq!(tool_server_stale(S2, Some(&root), Some(&mcp), None), None);

    // Fail open: no transcript, no start record, no tool server, no folder.
    assert_eq!(tool_server_stale(S3, Some(&root), Some(&mcp), None), None, "no transcript");
    main_transcript(&root, S3).prompt_context("nothing about a start").write();
    assert_eq!(tool_server_stale(S3, Some(&root), Some(&mcp), None), None, "no start record");
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&fx.dir.path().join("missing.exe")), None), None, "no tool server");
    assert_eq!(tool_server_stale(S1, None, Some(&mcp), None), None, "no transcripts folder");
    assert_eq!(tool_server_stale(S1, Some(&root), None, None), None, "no tool server path");
}

/// BOTH DIRECTIONS. A session whose tool server is an older BUILD than the
/// installed one but records the SAME machine-section renderer and filing format gets
/// information, not a ban: its report counts. A different format, or nothing recorded,
/// keeps the strict line (a report filed now would not count).
#[test]
fn an_older_build_with_the_same_report_formats_is_information_and_a_different_format_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let mcp = mcp_installed_at(fx.dir.path(), now - 3600);
    let db = fx.dir.path().join("thor.db");
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();

    // Nothing recorded by the tool server: strict, as before.
    let gap = tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).expect("older than the installed tool server");
    assert!(!gap.counts && gap.line.contains("would not count") && gap.line.contains("Restart Claude"), "{gap:?}");

    // The same renderer and filing format: information, and it counts.
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    let gap = tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).expect("still an older build");
    assert!(gap.counts, "{gap:?}");
    assert!(gap.line.starts_with("[THOR] For your information") && gap.line.contains("a report filed now counts"), "{gap:?}");
    assert!(!gap.line.contains("would not count"), "{gap:?}");

    // Another filing format, or another renderer: strict.
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV + 1);
    assert!(!tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).unwrap().counts, "another filing format");
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV + 1, model::gate::FILING_FORMAT_REV);
    assert!(!tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).unwrap().counts, "another renderer");
    assert_eq!(tool_server_build(&db, S1), Some((model::gate::MACHINE_RENDERER_REV + 1, model::gate::FILING_FORMAT_REV)));
}

/// A resumed session is judged by the build its tool server actually runs: the server records
/// its own start at every resume, so a transcript that still shows only the original start does
/// not make a resumed session "older than the installed one".
#[test]
fn a_resumed_session_is_judged_by_the_start_its_tool_server_reports() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let mcp = mcp_installed_at(fx.dir.path(), now - 3600);
    let db = fx.dir.path().join("thor.db");
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    assert!(tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).is_some(), "still the old server");

    // The resume restarted the tool server after the install; the transcript shows no resume record.
    note_tool_server_build(&db, S1, now - 600, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    assert_eq!(tool_server_started(&db, S1), Some(now - 600));
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)), None);
}

/// The skew refusal of a filing looks at the two numbers only: another build id or version
/// is no reason to refuse, a different renderer or filing format is.
#[test]
fn a_filing_is_refused_only_for_another_renderer_or_filing_format() {
    let (r, f) = (model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    let line = |renderer: u32, filing: u32| format!("serve 9.9.9 (build abcdefabcdef, renderer {renderer}, filing {filing})\n");
    assert_eq!(checker_skew_refusal(r, f, Some(&line(r, f))), None, "another build, the same formats");
    assert!(checker_skew_refusal(r, f, Some(&line(r + 1, f))).unwrap().contains("would not count"));
    assert!(checker_skew_refusal(r, f, Some(&line(r, f + 1))).unwrap().contains("filing format"));
    assert_eq!(checker_skew_refusal(r, f, Some(&format!("serve 2.5.0 (build abcdefabcdef, renderer {r})\n"))), None, "an older checker names no filing format");
    assert_eq!(checker_skew_refusal(r, f, None), None, "no checker to ask");
}
