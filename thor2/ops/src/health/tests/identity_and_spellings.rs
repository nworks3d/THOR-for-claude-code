use super::*;

#[test]
fn the_stop_upkeep_line_is_silent_until_a_stop_runs_out_of_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert_eq!(stop_budget_line(&db), None);
    let budget = serve::stop_budget::StopBudget::with_limit(std::time::Duration::ZERO);
    assert!(!budget.allow(&db, "report validation", true));
    let line = stop_budget_line(&db).expect("one Stop ran out of time");
    assert!(line.contains("1 Stop(s)") && line.contains("report validation") && line.contains("nothing is lost"), "{line}");
}

// ------------------------------------------------- one memory, two spellings

fn settings_with_hook_db(dir: &Path, db: &Path) -> std::path::PathBuf {
    let command = format!("\"C:/thor2/serve.exe\" --db \"{}\" hook", db.display());
    let entry = serde_json::json!([ { "hooks": [ { "type": "command", "command": command } ] } ]);
    let settings = serde_json::json!({ "hooks": { "SessionStart": entry, "PreToolUse": entry, "UserPromptSubmit": entry, "Stop": entry } });
    let path = dir.join("settings.json");
    std::fs::write(&path, settings.to_string()).unwrap();
    path
}

#[test]
fn a_hook_naming_the_short_path_matches_the_physical_path_given_to_doctor() {
    let local = tempfile::tempdir().unwrap();
    let short = local.path().join("thor2").join("thor.db");
    let physical = local.path().join("Packages").join("Claude_x").join("LocalCache").join("Local").join("thor2").join("thor.db");
    std::fs::create_dir_all(physical.parent().unwrap()).unwrap();
    std::fs::write(&physical, b"x").unwrap();
    let settings = settings_with_hook_db(local.path(), &short);
    assert!(events_without_a_hook_in(&settings, &physical, local.path()).is_empty(), "same file, two spellings");
    assert!(events_without_a_hook_in(&settings, &short, local.path()).is_empty());
    let other = local.path().join("elsewhere").join("thor.db");
    assert!(!events_without_a_hook_in(&settings, &other, local.path()).is_empty(), "a different memory still does not match");
}

#[test]
fn a_hook_naming_the_physical_path_matches_the_short_path() {
    let local = tempfile::tempdir().unwrap();
    let short = local.path().join("thor2").join("thor.db");
    let physical = local.path().join("Packages").join("Claude_x").join("LocalCache").join("Local").join("thor2").join("thor.db");
    std::fs::create_dir_all(physical.parent().unwrap()).unwrap();
    std::fs::write(&physical, b"x").unwrap();
    let settings = settings_with_hook_db(local.path(), &physical);
    assert!(events_without_a_hook_in(&settings, &short, local.path()).is_empty());
}

#[test]
fn an_exec_form_hook_counts_as_connected() {
    let local = tempfile::tempdir().unwrap();
    let db = local.path().join("thor2").join("thor.db");
    let hook = serde_json::json!({
        "type": "command", "command": "C:/thor2/serve.exe",
        "args": ["--db", db.display().to_string(), "hook"], "onFailure": "continue"
    });
    let entry = serde_json::json!([ { "hooks": [ hook ] } ]);
    let settings = serde_json::json!({ "hooks": { "SessionStart": entry, "PreToolUse": entry, "UserPromptSubmit": entry, "Stop": entry } });
    let path = local.path().join("settings.json");
    std::fs::write(&path, settings.to_string()).unwrap();
    assert!(events_without_a_hook_in(&path, &db, local.path()).is_empty());
    let other = local.path().join("elsewhere").join("thor.db");
    assert!(!events_without_a_hook_in(&path, &other, local.path()).is_empty(), "another memory still does not match");
}

// ------------------------------------------------------------ identity

#[test]
fn version_line_names_this_binary_and_the_workspace_version() {
    let line = version_line();
    assert!(line.starts_with("doctor "), "{line}");
    assert!(line.ends_with(env!("CARGO_PKG_VERSION")), "{line}");
}

/// A subject that holds notes and has no folder is named in the short summary (at most five
/// names, then "and N more"); a memory with every subject in a folder, or none, stays silent.
#[test]
fn the_short_summary_names_subjects_with_notes_and_no_folder() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for (n, project) in ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf"].iter().enumerate() {
            let mut r = rule(&format!("f{n}"));
            r.project = Some(project.to_string());
            legacy_declare(&mut s, &r);
        }
    }
    let note = folderless_note(&db).expect("seven subjects have no folder");
    assert!(note.contains("have notes but no folder of their own"), "{note}");
    assert_eq!(note.matches('\'').count() / 2, 5, "five names are spelled out: {note}");
    assert!(note.contains("and 2 more") && note.contains("give each a folder") && note.contains("retire the notes"), "{note}");
    let summary = plain_summary(&db, dir.path(), None, None);
    assert!(summary.iter().any(|l| l.starts_with("  NOTE: these subjects have notes but no folder")), "{summary:?}");

    let empty = dir.path().join("empty.db");
    EventStore::new(&empty).unwrap();
    assert!(folderless_note(&empty).is_none());
}

/// Two project names that are one name written two ways get one line each
/// with the one thing to do, in doctor's report and in the short summary;
/// names that differ in more than case, spaces and hyphens, and a memory
/// with no such split, are silent. Nothing is renamed or merged.
#[test]
fn doctor_names_project_names_that_differ_only_in_case_spaces_or_hyphens() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for (id, project) in [
            ("v1", "Acme tool tracking"),
            ("v2", "Acme tool tracking"),
            ("v3", "Acme-tool-tracking"),
            ("v4", "Acme-tool-tracking"),
            ("v5", "Acme-tool-tracking"),
            ("p1", "Investments"),
        ] {
            let mut r = rule(id);
            r.project = Some(project.to_string());
            legacy_declare(&mut s, &r);
        }
    }
    let lines = split_scope_lines(&db);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert!(line.contains("'Acme tool tracking' (2 item(s)) and 'Acme-tool-tracking' (3 item(s)) are one name written two ways"), "{line}");
    assert!(line.contains("THOR changed nothing"), "{line}");
    assert!(line.contains("tell your assistant to keep 'Acme-tool-tracking'") && line.contains("moves the items of 'Acme tool tracking' over"), "{line}");
    assert!(line.contains("sets project to 'Acme-tool-tracking'"), "{line}");
    assert!(!line.contains("Investments"), "{line}");

    let summary = plain_summary(&db, dir.path(), None, None);
    assert!(summary.iter().any(|l| l.starts_with("  NOTE: project names: 'Acme tool tracking'")), "{summary:?}");

    let clean = dir.path().join("clean.db");
    {
        let mut s = EventStore::new(&clean).unwrap();
        let mut r = rule("c1");
        r.project = Some("Acme".to_string());
        legacy_declare(&mut s, &r);
        let mut r = rule("c2");
        r.project = Some("Acme tracking".to_string());
        legacy_declare(&mut s, &r);
    }
    assert!(split_scope_lines(&clean).is_empty(), "different names are not a split");
}

/// THOR's own records (an evaluation start, its open points) cannot be
/// moved by an assistant, so a spelling only they use is no note, and one
/// that also holds a movable item counts only that item.
#[test]
fn the_two_spellings_note_counts_only_items_the_assistant_can_move() {
    let own = |s: &mut EventStore, id: &str, project: &str| {
        let body = format!(r#"{{"text":"THOR's own record","project":"{project}"}}"#);
        s.append_event("s", "s", "eval-machine", thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for id in ["v1", "v2"] {
            let mut r = rule(id);
            r.project = Some("Acme tool tracking".to_string());
            legacy_declare(&mut s, &r);
        }
        own(&mut s, "evaluation-start-acme-tool-tracking-7", "Acme-tool-tracking");
        let blocker = store::Blocker::WorkingTreeDiffers { path: "a.md".to_string() };
        own(&mut s, &store::machine_point_id("Acme-tool-tracking", &blocker), "Acme-tool-tracking");
    }
    assert!(split_scope_lines(&db).is_empty(), "only THOR's own records use the second spelling: {:?}", split_scope_lines(&db));
    let summary = plain_summary(&db, dir.path(), None, None);
    assert!(!summary.iter().any(|l| l.contains("one name written two ways")), "{summary:?}");

    {
        let mut s = EventStore::new(&db).unwrap();
        let mut r = rule("v3");
        r.project = Some("Acme-tool-tracking".to_string());
        legacy_declare(&mut s, &r);
    }
    let lines = split_scope_lines(&db);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("'Acme tool tracking' (2 item(s)) and 'Acme-tool-tracking' (1 item(s)) are one name written two ways"),
        "{}",
        lines[0]
    );
}

/// One connected moment is not a connected THOR: all four must name the memory, and the
/// short summary says which are missing.
#[test]
fn one_hook_alone_is_only_partly_connected_and_the_summary_names_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    crate::install::ensure_store(&db).unwrap();
    let command = format!("\"C:\\thor2\\serve.exe\" --db \"{}\" hook", db.display());
    let settings = dir.path().join("settings.json");
    let entry = serde_json::json!([ { "hooks": [ { "type": "command", "command": command } ] } ]);
    std::fs::write(&settings, serde_json::json!({ "hooks": { "SessionStart": entry } }).to_string()).unwrap();
    assert_eq!(events_without_a_hook(&settings, &db), vec!["PreToolUse", "UserPromptSubmit", "Stop"]);
    let lines = plain_summary_with(&db, dir.path(), Some(&settings), None, &SummaryInputs::default()).join("\n");
    assert!(!lines.contains("OK: THOR is connected"), "{lines}");
    assert!(lines.contains("only partly connected") && lines.contains("PreToolUse, UserPromptSubmit, Stop"), "{lines}");
}
