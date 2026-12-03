use super::*;

/// A memory file, a settings file that names it in a hook, and a tool-server
/// file that registers the note-saving program for it.
fn wired(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let db = dir.join("thor.db");
    crate::install::ensure_store(&db).unwrap();
    let settings = dir.join("settings.json");
    let command = format!("\"C:\\thor2\\serve.exe\" --db \"{}\" hook", db.display());
    std::fs::write(
        &settings,
        {
            let entry = serde_json::json!([ { "hooks": [ { "type": "command", "command": command } ] } ]);
            serde_json::json!({ "hooks": { "SessionStart": entry, "PreToolUse": entry, "UserPromptSubmit": entry, "Stop": entry } })
        }
        .to_string(),
    )
    .unwrap();
    let mcp = dir.join("claude.json");
    std::fs::write(
        &mcp,
        serde_json::json!({ "mcpServers": { "thor": { "type": "stdio", "command": "mcp", "args": ["--db", db.display().to_string()] } } })
            .to_string(),
    )
    .unwrap();
    (db, settings, mcp)
}

#[test]
fn a_healthy_setup_reads_ok_on_every_line_and_names_no_internal_term() {
    let dir = tempfile::tempdir().unwrap();
    let (db, settings, mcp) = wired(dir.path());
    let topic = dir.path().join("Kitchen renovation");
    std::fs::create_dir_all(&topic).unwrap();
    std::fs::write(topic.join(".thor-project"), "Kitchen renovation\n").unwrap();
    let mut store = EventStore::open_existing(&db).unwrap();
    crate::install::register_root(&mut store, &topic, "Kitchen renovation", None).unwrap();
    drop(store);

    let lines = plain_summary(&db, &topic, Some(&settings), Some(&mcp));
    let all = lines.join("\n");
    assert!(all.contains("OK: your memory file is there"), "{all}");
    assert!(all.contains("OK: THOR is connected to Claude Code."), "{all}");
    assert!(all.contains("OK: your assistant can save notes."), "{all}");
    assert!(all.contains("OK: this folder has its own memory, under the name 'Kitchen renovation'."), "{all}");
    assert!(!all.contains("PROBLEM"), "{all}");
    for jargon in ["teeth", "falsifier", "crowding", "scope", "checkout", "hook", "mcp", "MCP"] {
        assert!(!all.contains(jargon), "the short version must not use {jargon:?}: {all}");
    }
}

#[test]
fn a_copy_that_does_not_answer_is_a_problem_line_and_replaces_the_task_scheduler_hint() {
    let dir = tempfile::tempdir().unwrap();
    let (db, settings, mcp) = wired(dir.path());
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    // No target known: nothing new.
    let quiet = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp)).join("\n");
    assert!(!quiet.contains("does not answer"), "{quiet}");

    serve::replica_reach::record_target(&db, &format!("http://127.0.0.1:{closed}")).unwrap();
    let all = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp)).join("\n");
    assert!(all.contains("PROBLEM: THOR's copy on 127.0.0.1 does not answer"), "{all}");

    // A silent ship past the ceiling names the copy, not Task Scheduler.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut store = EventStore::open_existing(&db).unwrap();
    store.append_event("s", "l", "act", thor_core::event_store::EventKind::FactCreated, "e1", None, "body").unwrap();
    drop(store);
    crate::ship_state::record_success_at(&db, 0, now - 48 * 3600).unwrap();
    let line = ship_line(&db).unwrap();
    assert!(line.contains("does not answer") && !line.contains("Task Scheduler"), "{line}");
}

#[test]
fn the_two_work_folders_add_a_note_and_a_report_line_only_when_they_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let (db, settings, mcp) = wired(dir.path());
    let before = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp));
    assert!(before.iter().all(|l| !l.contains("temp-until-live") && !l.contains("tools folder")), "{before:?}");
    assert!(report(&db, None, None, None, None, None, false, None).iter().all(|l| !l.starts_with("work folders:")));

    let temp = dir.path().join("temp-until-live");
    let tools = dir.path().join("tools");
    std::fs::create_dir_all(temp.join("2026-10-01_shop_done")).unwrap();
    std::fs::write(temp.join("2026-10-01_shop_done").join("STATUS.txt"), "STATUS: live\n").unwrap();
    std::fs::create_dir_all(tools.join("no-readme")).unwrap();
    serve::work_folders::set_temp_folder(&db, Some(&temp.display().to_string())).unwrap();
    serve::work_folders::set_tools_folder(&db, Some(&tools.display().to_string())).unwrap();

    let lines = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp));
    let notes: Vec<&String> = lines.iter().filter(|l| l.starts_with("  NOTE: in your ")).collect();
    assert_eq!(notes.len(), 2, "{lines:?}");
    assert!(notes[0].contains("temp-until-live folder, 1 production folder(s) say they may be deleted"), "{notes:?}");
    assert!(notes[1].contains("tools folder, 1 tool folder(s) have no README"), "{notes:?}");
    assert!(lines.last().unwrap().starts_with("Everything below is the detailed report"), "the notes come before the detailed report: {lines:?}");
    for jargon in ["teeth", "falsifier", "crowding", "scope", "checkout", "hook", "mcp", "MCP"] {
        assert!(notes.iter().all(|n| !n.contains(jargon)), "the note must not use {jargon:?}: {notes:?}");
    }

    let detail: Vec<String> = report(&db, None, None, None, None, None, false, None).into_iter().filter(|l| l.starts_with("work folders:")).collect();
    assert_eq!(detail.len(), 2, "{detail:?}");
    assert!(detail[0].contains("temp-until-live") && detail[1].contains("tools"), "{detail:?}");
}

#[test]
fn the_short_summary_names_a_setting_file_that_changed_since_the_last_session_start() {
    let dir = tempfile::tempdir().unwrap();
    let (db, settings, mcp) = wired(dir.path());
    std::fs::write(dir.path().join("stale-guard-mode.json"), r#"{"mode": "on"}"#).unwrap();
    // The session start records what the files say.
    assert!(serve::mode_files::session_start_lines(&db, true).is_empty());
    let quiet = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp));
    assert!(quiet.iter().all(|l| !l.contains("setting file")), "{quiet:?}");

    // One small edit switches the guard off; the next doctor says so, in plain words.
    std::fs::write(dir.path().join("stale-guard-mode.json"), r#"{"mode": "off"}"#).unwrap();
    let lines = plain_summary(&db, dir.path(), Some(&settings), Some(&mcp));
    let note = lines.iter().find(|l| l.contains("setting file stale-guard-mode.json changed")).expect("the change is named");
    assert!(note.starts_with("  NOTE: ") && note.contains(r#"{"mode": "off"}"#), "{note}");
    assert!(lines.last().unwrap().starts_with("Everything below is the detailed report"), "{lines:?}");
}

#[test]
fn the_short_summary_notes_a_routine_that_is_not_the_one_these_programs_ship() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let bin = dir.path().join("bin");
    let routine = dir.path().join("commands").join("thor-eval.md");

    // No routine installed: no line.
    assert_eq!(eval_routine_note(&db, &routine), None);

    // Written by the installer: no line, also when doctor is given the same
    // memory under another spelling (forward slashes), and also when the
    // owner changed the file afterwards.
    crate::install::seed_eval_command(&routine, &bin, &db).unwrap();
    assert_eq!(eval_routine_note(&db, &routine), None);
    let other_spelling = std::path::PathBuf::from(db.display().to_string().replace('\\', "/"));
    assert_eq!(eval_routine_note(&other_spelling, &routine), None);
    std::fs::write(&routine, "the owner's own edit\n").unwrap();
    assert_eq!(eval_routine_note(&db, &routine), None);

    // A record made from an older template: one NOTE with the one next step.
    let record = crate::install::eval_routine_record_path(&db);
    std::fs::write(&record, r#"{"hash":"x","template":"an older template"}"#).unwrap();
    let note = eval_routine_note(&db, &routine).expect("a note");
    assert!(note.starts_with("  NOTE: the evaluation routine on this machine"), "{note}");
    assert!(note.contains("Next step: ask your assistant to run THOR's install again"), "{note}");
    assert!(note.contains("keeps a changed one as a copy"), "{note}");

    // A record without a template identity (written by an earlier build): the note.
    std::fs::write(&record, r#"{"hash":"x"}"#).unwrap();
    assert!(eval_routine_note(&db, &routine).is_some());

    // No record at all: the note.
    std::fs::remove_file(&record).unwrap();
    assert!(eval_routine_note(&db, &routine).is_some());

    // Running the install's own step brings it back to no line.
    crate::install::seed_eval_command(&routine, &bin, &db).unwrap();
    assert_eq!(eval_routine_note(&db, &routine), None);
}

#[test]
fn every_problem_names_one_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _, _) = wired(dir.path());
    let lines = plain_summary(&db, dir.path(), Some(&dir.path().join("missing.json")), None);
    let all = lines.join("\n");
    assert!(all.contains("PROBLEM: Claude Code does not know about THOR yet"), "{all}");
    assert!(all.contains("PROBLEM: your assistant can read the memory but cannot save notes"), "{all}");
    // Only the PROBLEM lines are counted: a NOTE about this machine's real
    // /thor-eval routine may also be there, and may name its own next step.
    let problems: Vec<&str> = lines.iter().map(String::as_str).filter(|l| l.starts_with("  PROBLEM")).collect();
    assert_eq!(problems.len(), 2, "{all}");
    assert!(problems.iter().all(|l| l.contains("Next step:")), "{all}");
    assert!(all.contains("NOTE: this folder has no memory of its own"), "{all}");
    assert!(all.contains("--topic"), "the plain folder is offered the one command: {all}");

    let gone = plain_summary(&dir.path().join("nowhere.db"), dir.path(), None, None).join("\n");
    assert!(gone.contains("PROBLEM: your memory file cannot be used"), "{gone}");
}
