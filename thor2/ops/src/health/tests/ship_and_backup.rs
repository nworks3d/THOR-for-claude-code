use super::*;

// --------------------------------------------------------------- ship
//
// Why: A REPEAT OF: a hung, silently-refused ship
// left no trace anywhere for four weeks (see `ops::ship_state`'s own doc
// comment). These prove the three shapes this line must take: silent
// when shipping was never this machine's job, brief when a ship just
// succeeded, and named - age AND ceiling, never a bare number - when one
// has not succeeded in far too long.

/// Mirrors `replica_line_says_plainly_when_not_configured`, but ship is
/// the ONE component in this report that stays completely silent rather
/// than saying "not configured" - see `ship_line`'s own doc comment for
/// why: most machines this ever runs on were never meant to ship at all.
#[test]
fn ship_line_is_none_when_this_machine_has_never_shipped() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(ship_line(&db), None, "a machine that never shipped must print nothing, not an alarm");
}

/// A success on a store with nothing MORE written since (the common
/// case in this fixture: the store never grew past whatever
/// `record_success_at` claimed as `covered_seq`) is FRESH and says so -
/// this doubles as the proof for "nothing written since the last
/// successful ship" (case 2 of `ship_line`'s own doc comment), since an
/// empty store immediately after a success is exactly that case.
#[test]
fn ship_line_reports_fresh_just_after_a_successful_ship() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    crate::ship_state::record_success_at(&db, 7, now).unwrap();

    let line = ship_line(&db).expect("a recorded ship must produce a line");
    assert!(line.starts_with("ship:"), "{line}");
    assert!(line.contains("fresh"), "{line}");
    assert!(line.contains("nothing new has been written since"), "{line}");
    assert!(!line.contains("STALE"), "just-completed must never read as stale: {line}");
}

/// Changes are waiting (the store grew past `covered_seq`) but the last
/// success is still within the ceiling - fresh, same as a healthy
/// hourly cadence has always read, even though something IS queued.
#[test]
fn ship_line_stays_fresh_when_changes_are_waiting_but_within_the_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut s = EventStore::new(&db).unwrap();
    s.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body").unwrap();
    drop(s);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // Covered only seq 0 (nothing) - the one event above is waiting.
    crate::ship_state::record_success_at(&db, 0, now).unwrap();

    let line = ship_line(&db).expect("a recorded ship must produce a line");
    assert!(line.contains("fresh"), "{line}");
    assert!(!line.contains("STALE"), "{line}");
    assert!(!line.contains("not yet on the replica"), "still within the ceiling: {line}");
}

/// THE EXACT CASE THE DEFECT NEEDS CAUGHT, UPDATED FOR THE SHIP ALARM
/// COUNTING WHAT IS WAITING: a ship well past the hourly ceiling, WITH
/// real changes queued behind it, must say how many, how long ago the
/// last success was, and that the hourly ship has not run since - and
/// it must NOT read as a failure (no "STALE", no "failing silently"):
/// the machine may simply be asleep, which this line can no longer tell
/// apart from a broken task if it panics at the first sign of age.
#[test]
fn ship_line_names_waiting_changes_past_the_ceiling_without_calling_it_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut s = EventStore::new(&db).unwrap();
    s.append_event("s", "l", "act", EventKind::FactCreated, "e1", None, "body").unwrap();
    s.append_event("s", "l", "act", EventKind::FactCreated, "e2", None, "body").unwrap();
    drop(s);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let stale_by_a_day = now - 24 * 3600;
    // Covered only seq 0 - both events above are waiting.
    crate::ship_state::record_success_at(&db, 0, stale_by_a_day).unwrap();

    let line = ship_line(&db).expect("a recorded ship must produce a line even when stale");
    assert!(line.contains("2 change"), "the count must be named: {line}");
    assert!(line.contains("not yet on the replica"), "{line}");
    assert!(line.contains("24h"), "the age must be named: {line}");
    assert!(line.contains("has not run since"), "{line}");
    assert!(!line.contains("STALE"), "waiting changes are not worded as a failure: {line}");
    assert!(!line.contains("failing silently"), "waiting changes are not worded as a failure: {line}");
}

/// BACKWARD COMPATIBILITY: a sidecar written before this split existed
/// (no `last_attempt_unix` at all) must still fall back to exactly the
/// STALE wording this line always printed - old data cannot support the
/// newer "changes waiting" distinction, so this does not try to guess.
#[test]
fn ship_line_falls_back_to_stale_wording_for_an_old_two_field_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let stale_by_a_day = now - 24 * 3600;
    std::fs::write(
        crate::ship_state::path_for(&db),
        format!(r#"{{"completed_unix":{stale_by_a_day},"receiver_seq":3}}"#),
    )
    .unwrap();

    let line = ship_line(&db).expect("an old sidecar must still produce a line");
    assert!(line.contains("STALE"), "{line}");
    assert!(line.contains("24h"), "the age must be named: {line}");
    assert!(
        line.contains(&SHIP_STALE_CEILING_HOURS.to_string()),
        "the ceiling must be named, never a bare number: {line}"
    );
}

/// THE ALARM CASE: the most recent attempt failed. Names when it
/// failed, the reason, and when the last success was - never silence,
/// and never confused with a healthy "nothing waiting" line.
#[test]
fn ship_line_alarms_on_a_failed_attempt_and_names_the_last_success() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    crate::ship_state::record_success_at(&db, 5, now - 5 * 3600).unwrap();
    crate::ship_state::record_failure_at(&db, "receiver rejected the shared secret (401)", now).unwrap();

    let line = ship_line(&db).expect("a failed attempt must still produce a line");
    assert!(line.contains("FAILED"), "{line}");
    assert!(line.contains("receiver rejected the shared secret (401)"), "{line}");
    assert!(line.contains("last succeeded 5h ago"), "{line}");
}

/// A hole in the middle of the search index (its newest row in place) is not seen when the
/// memory is opened; the short summary of doctor finds it and names the one fix.
#[test]
fn a_hole_in_the_middle_of_the_search_index_is_a_problem_line_in_the_short_summary() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        for i in 0..30 {
            store
                .append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, &format!("e{i}"), None, &format!("gamma delta fact {i}"))
                .unwrap();
        }
        let said = |db: &Path| plain_summary(db, dir.path(), None, None).join("\n");
        assert!(!said(&db).contains("search index of the memory"), "a sound index is not mentioned");
        store.conn().execute("INSERT INTO event_fts(event_fts) VALUES('delete-all')", []).unwrap();
        store.conn().execute("INSERT INTO event_fts(rowid, body_ch) SELECT seq, body_ch FROM event WHERE seq <> 9", []).unwrap();
        let text = said(&db);
        let line = text.lines().find(|l| l.contains("search index of the memory")).expect("a middle hole is a problem line");
        assert!(line.starts_with("  PROBLEM: ") && line.contains("Next step") && line.contains("--rebuild-fts"), "{line}");
    }
}

/// A ship that failed for any reason other than "the other machine does not answer" is in the
/// short summary a person reads, with the one next step; it is silent once the ship works again
/// and once nothing has tried for two days.
#[test]
fn a_failed_ship_is_a_problem_line_in_the_short_summary_and_goes_quiet_when_it_works() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let now = serve::time::now_unix() as u64;
    let said = |db: &Path| plain_summary(db, dir.path(), None, None).join("\n");
    assert!(!said(&db).contains("send the memory to the other machine"), "never shipped: silent");

    crate::ship_state::record_success_at(&db, 5, now - 5 * 3600).unwrap();
    crate::ship_state::record_failure_at(&db, "receiver rejected the shared secret (401)", now - 60).unwrap();
    let text = said(&db);
    let line = text.lines().find(|l| l.contains("send the memory to the other machine")).expect("a failed ship is a problem line");
    assert!(line.starts_with("  PROBLEM: ") && line.contains("shared secret (401)") && line.contains("Next step"), "{line}");

    crate::ship_state::record_success_at(&db, 6, now).unwrap();
    assert!(!said(&db).contains("send the memory to the other machine"), "the ship works again: silent");

    crate::ship_state::record_failure_at(&db, "connection refused", now - 3 * 86_400).unwrap();
    assert!(!said(&db).contains("send the memory to the other machine"), "nothing tried for three days: silent");
}

/// The edge of the alarm case: a machine whose FIRST EVER attempt
/// failed has no last success to name - it must say so plainly instead
/// of printing a nonsense age computed from an unset timestamp.
#[test]
fn ship_line_alarms_on_a_failed_first_attempt_with_no_prior_success() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    crate::ship_state::record_failure_at(&db, "connection refused", 1_000_000).unwrap();

    let line = ship_line(&db).expect("a failed attempt must still produce a line");
    assert!(line.contains("FAILED"), "{line}");
    assert!(line.contains("connection refused"), "{line}");
    assert!(line.contains("no successful ship yet"), "{line}");
}

#[test]
fn a_tool_server_started_before_the_program_was_replaced_is_named() {
    let claude = |pid, start| (pid, start, "claude.exe".to_string());
    let line = stale_servers_line(1_790_000_000, &[claude(111, 1_789_990_000), claude(222, 1_790_000_500)]).expect("one is stale");
    assert!(line.starts_with("tool server: 1 running mcp.exe process(es) of Claude Code started before mcp.exe was replaced"), "{line}");
    assert!(line.contains("111 (started 2026-") && !line.contains("222"), "{line}");
    assert!(line.contains("belong to Claude Code sessions that started before the swap"), "{line}");
    assert!(line.contains("a session started after 2026-") && line.contains("already runs the new one"), "{line}");
    assert!(line.contains("only those older sessions need a restart"), "{line}");
    assert!(!line.contains("another program"), "{line}");
    assert_eq!(line.lines().count(), 1, "one line: {line}");
    assert_eq!(stale_servers_line(1_790_000_000, &[claude(222, 1_790_000_500)]), None, "a newer process is fine");
    assert_eq!(stale_servers_line(1_790_000_000, &[]), None, "none running is fine");
}

#[test]
fn an_old_tool_server_under_another_program_is_no_claude_session() {
    // a local model's harness (node.exe) kept a THOR tool
    // server from days before, and the old line told every Claude session to
    // restart for it.
    let line = stale_servers_line(1_790_000_000, &[(333, 1_789_000_000, "node.exe".to_string()), (444, 1_790_000_500, "claude.exe".to_string())])
        .expect("the old one is named");
    assert!(line.contains("run under another program (node.exe): 333"), "{line}");
    assert!(line.contains("not a Claude Code session"), "{line}");
    assert!(!line.contains("of Claude Code started before"), "no Claude session is named: {line}");
    assert!(!line.contains("need a restart") || line.contains("no Claude session needs a restart"), "{line}");
    assert!(started_by_claude("claude.exe") && started_by_claude("Claude.exe") && started_by_claude("claude"));
    assert!(!started_by_claude("node.exe") && !started_by_claude(""));
}

#[test]
fn backup_line_is_silent_while_the_backup_is_healthy() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(backup_line(&db), None);
}

#[test]
fn backup_line_names_the_nas_target_and_age_after_a_good_backup() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let at = 1_790_000_000;
    crate::backup_state::record_success_for(
        &db,
        std::path::Path::new("C:/x/acme-backup"),
        "nas",
        "//nas/share/acme-backup",
        at,
        true,
    )
    .unwrap();
    let line = backup_line_at(&db, at + 3 * 3600).expect("a good backup must be visible");
    assert!(line.starts_with("backup: last copy went to acme-backup (remote nas: //nas/share/acme-backup), 3h ago"), "{line}");
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(lines.iter().any(|l| l.contains("remote nas: //nas/share/acme-backup")), "{lines:#?}");
}

/// A copy that stays on this computer is worded differently from one that goes
/// to another place, and says in one clause that it does not survive a dead disk.
#[test]
fn backup_line_says_a_copy_that_stays_on_this_computer_does_not_survive_a_dead_disk() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let at = 1_790_000_000;
    let repo = std::path::Path::new("C:/x/backup-repo");

    // A local copy: no remote on record.
    crate::backup_state::record_success_for(&db, repo, "", "", at, true).unwrap();
    let local = backup_line_at(&db, at + 3 * 3600).expect("a local backup must be visible");
    assert_eq!(local, "backup: last copy went to backup-repo on this computer only, 3h ago - a copy that stays here does not survive a dead disk");
    assert_eq!(local.lines().count(), 1, "{local}");

    // A copy that goes to another place says nothing of the kind.
    crate::backup_state::record_success_for(&db, repo, "nas", "//nas/share/backup-repo", at, true).unwrap();
    let remote = backup_line_at(&db, at + 3 * 3600).unwrap();
    assert!(!remote.contains("this computer") && !remote.contains("dead disk"), "{remote}");

    // A local copy that fails does not call itself off-site; a remote one does.
    crate::backup_state::record_failure_for(&db, repo, "", "", "git commit failed", at + 3600).unwrap();
    let failing_local = backup_line_at(&db, at + 4 * 3600).unwrap();
    assert!(failing_local.contains("the copy is not being updated") && !failing_local.contains("off-site"), "{failing_local}");
    crate::backup_state::record_failure_for(&db, repo, "nas", "//nas/share/backup-repo", "share is gone", at + 3600).unwrap();
    let failing_remote = backup_line_at(&db, at + 4 * 3600).unwrap();
    assert!(failing_remote.contains("the off-site copy is not being updated"), "{failing_remote}");
}

#[test]
fn backup_line_says_plainly_that_the_backup_is_failing_and_since_when() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let since = 1_790_000_000;
    crate::backup_state::record_failure_at(
        &db,
        std::path::Path::new("C:/x/acme-backup"),
        "git push failed: file thor2/events.jsonl is 106.42 MB; this exceeds the file size limit",
        since,
    )
    .unwrap();
    let line = backup_line_at(&db, since + 31 * 3600).expect("a failing backup must produce a line");
    assert!(line.starts_with("backup to acme-backup failing since 2026-"), "{line}");
    // With a remote on record the target is named in the line.
    crate::backup_state::record_failure_for(
        &db,
        std::path::Path::new("C:/x/acme-backup"),
        "nas",
        "//nas/share/acme-backup",
        "share is gone",
        since + 3600,
    )
    .unwrap();
    let named = backup_line_at(&db, since + 4 * 3600).unwrap();
    assert!(named.starts_with("backup to acme-backup (remote nas: //nas/share/acme-backup) failing since"), "{named}");
    crate::backup_state::record_failure_at(
        &db,
        std::path::Path::new("C:/x/acme-backup"),
        "git push failed: file thor2/events.jsonl is 106.42 MB; this exceeds the file size limit",
        since,
    )
    .unwrap();
    assert!(line.contains("(31h ago)"), "{line}");
    assert!(line.contains("106.42 MB"), "the reason must be in the line: {line}");
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(lines.iter().any(|l| l.starts_with("backup to acme-backup failing")), "{lines:#?}");
}

#[test]
fn ship_line_is_part_of_the_report_once_a_ship_has_happened() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    crate::ship_state::record_success_at(&db, 1, 1_000_000).unwrap();

    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(lines.iter().any(|l| l.starts_with("ship:")), "{lines:#?}");
}
