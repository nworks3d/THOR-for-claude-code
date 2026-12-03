use super::*;

/// THE LIST FOLLOWS THE CODE. Every state file the programs declare by name (a constant whose
/// name ends in `FILE`, `FILE_NAME` or `LOCK_NAME`, holding a `.json`, `.jsonl`, `.lock` or `.stamp` name) is one the
/// uninstall removes. The list is kept by hand: a new state file fails this test until it is added.
#[test]
fn every_state_file_the_code_declares_is_removed_by_the_uninstall() {
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "../serve/src", "../model/src", "../core/src", "../mcp/src"] {
        sources(&here.join(folder), &mut files);
    }
    let mut declared: Vec<(String, String)> = Vec::new();
    for file in &files {
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let Some((head, value)) = line.split_once(": &str = \"") else {
                continue;
            };
            let Some(name) = head.trim().rsplit(' ').next() else {
                continue;
            };
            let Some(value) = value.split('"').next() else {
                continue;
            };
            let state_file = [".json", ".jsonl", ".lock", ".stamp"]
                .iter()
                .any(|ext| value.ends_with(ext));
            let file_constant = ["FILE", "FILE_NAME", "LOCK_NAME"]
                .iter()
                .any(|end| name.ends_with(end));
            if head.contains("const ") && file_constant && state_file {
                declared.push((name.to_string(), value.to_string()));
            }
        }
    }
    assert!(declared.len() > 20, "the walk found the declarations: {declared:?}");
    let missing: Vec<&(String, String)> =
        declared.iter().filter(|(_, value)| !THOR_SIDECAR_FILES.contains(&value.as_str()) && !is_tidy_sidecar(value)).collect();
    assert!(missing.is_empty(), "state files the uninstall would leave behind: {missing:?}");
    let locks_left: Vec<&(String, String)> = declared.iter().filter(|(_, value)| value.ends_with(".json") && !is_thor_state_file(&format!("{value}.lock"))).collect();
    assert!(locks_left.is_empty(), "lock files the uninstall would leave behind: {locks_left:?}");
}

/// A state file updated under a lock leaves `<name>.lock` beside the memory, and a damaged one
/// is kept as `<name>.corrupt`: deleting the memory removes exactly those, and nothing of the person's.
#[test]
fn phase_two_deletes_the_lock_files_of_thors_state_files_and_only_those() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("elsewhere");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("thor.db"), b"memory").unwrap();
    let thors = [
        "leftover-scripts.json",
        "leftover-scripts.json.lock",
        "install-choices.json.lock",
        "debt-holders.json.lock",
        "turn-violation-rules.thor.json.lock",
        "evaluation-said-progress-demo.json",
        "evaluation-said-progress-demo.json.lock",
        "ignored-rules-told.json",
        "ignored-rules-told.json.lock",
        "sweep-state.json.corrupt",
    ];
    let mine = ["notes.txt.lock", "my-tool.json.lock", "evaluation-said-progress-demo.txt", "leftover-scripts.json.bak"];
    for name in thors.iter().chain(mine.iter()) {
        std::fs::write(data.join(name), b"x").unwrap();
    }
    std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
    let t = Targets { settings: dir.path().join("settings.json"), claude_json: dir.path().join(".claude.json"), eval_command: None, db: data.join("thor.db") };
    let none = FakeProcesses(RefCell::new(vec![]));
    phase_two(&t, dir.path(), true, &none).unwrap();
    for gone in thors {
        assert!(!data.join(gone).exists(), "{gone} is THOR's and goes with the memory");
    }
    for kept in mine {
        assert!(data.join(kept).exists(), "{kept} is not THOR's and stays");
    }
}

fn data_dir_with_memory(dir: &Path) -> Targets {
    let data = dir.join("thor2");
    std::fs::create_dir_all(data.join("backup-repo")).unwrap();
    std::fs::write(data.join("thor.db"), b"memory").unwrap();
    std::fs::write(data.join("thor.db-wal"), b"wal").unwrap();
    std::fs::write(data.join("work-folders.json"), b"{}").unwrap();
    std::fs::write(data.join("library.db"), b"recipes").unwrap();
    std::fs::write(data.join("order-owner.json"), b"{}").unwrap();
    std::fs::write(data.join("loose-snapshot.json"), b"[]").unwrap();
    std::fs::write(data.join("tidy-2026-11-19-1.json"), b"{}").unwrap();
    std::fs::write(data.join("order-owner.json.lock"), b"").unwrap();
    let t = Targets {
        settings: dir.join("settings.json"),
        claude_json: dir.join(".claude.json"),
        eval_command: None,
        db: data.join("thor.db"),
    };
    std::fs::write(&t.settings, "{}").unwrap();
    std::fs::write(dir.join("settings.json.bak"), "{}").unwrap();
    std::fs::write(dir.join(".claude.json.bak"), "{}").unwrap();
    t
}

#[test]
fn phase_two_refuses_while_a_thor_program_runs_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let t = data_dir_with_memory(dir.path());
    let running = FakeProcesses(RefCell::new(vec!["mcp.exe".to_string()]));
    let err = phase_two(&t, dir.path(), true, &running).unwrap_err().to_string();
    assert!(err.contains("NOTHING WAS CHANGED") && err.contains("mcp.exe"), "{err}");
    assert!(t.db.exists() && dir.path().join("settings.json.bak").exists());
}

#[test]
fn phase_two_keeps_the_memory_without_the_flag_and_removes_the_backup_copies() {
    let dir = tempfile::tempdir().unwrap();
    let t = data_dir_with_memory(dir.path());
    let none = FakeProcesses(RefCell::new(vec![]));
    let report = phase_two(&t, dir.path(), false, &none).unwrap();
    assert!(t.db.exists(), "the memory stays without --delete-memory");
    let data = t.db.parent().unwrap();
    assert!(!data.join("order-owner.json").exists() && !data.join("order-owner.json.lock").exists(), "only the owner file of the tidy step and its lock go when the memory stays");
    assert!(data.join("loose-snapshot.json").exists() && data.join("tidy-2026-11-19-1.json").exists());
    assert!(report.memory_deleted.is_empty() && report.memory_kept.is_some());
    assert_eq!(report.backup_copies_removed.len(), 2);
    assert!(!dir.path().join("settings.json.bak").exists() && !dir.path().join(".claude.json.bak").exists());
    let last = report.plain_lines().pop().unwrap();
    assert!(last.contains(&dir.path().display().to_string()) && last.contains("git, Python and the Visual C++ runtime stay"), "{last}");
}

#[test]
fn phase_two_deletes_the_memory_and_sidecars_only_with_the_flag_but_keeps_the_safety_copies() {
    let dir = tempfile::tempdir().unwrap();
    let t = data_dir_with_memory(dir.path());
    let none = FakeProcesses(RefCell::new(vec![]));
    let report = phase_two(&t, dir.path(), true, &none).unwrap();
    assert_eq!(report.memory_deleted.len(), 7, "{report:?}");
    let data = t.db.parent().unwrap();
    assert!(!t.db.exists() && !data.join("thor.db-wal").exists() && !data.join("work-folders.json").exists());
    for side in ["order-owner.json", "loose-snapshot.json", "tidy-2026-11-19-1.json"] {
        assert!(!data.join(side).exists(), "{side} goes with the memory");
    }
    assert!(data.join("backup-repo").exists(), "the safety copies are never deleted by this");
    assert!(data.join("library.db").exists(), "the personal library is not the work memory and stays");
}

#[test]
fn phase_two_deletes_the_tidy_sidecars_in_a_folder_not_named_thor2_too() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("elsewhere");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("thor.db"), b"memory").unwrap();
    std::fs::write(data.join("order-owner.json"), b"{}").unwrap();
    std::fs::write(data.join("loose-snapshot.json"), b"[]").unwrap();
    std::fs::write(data.join("tidy-2026-11-19-1.json"), b"{}").unwrap();
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    std::fs::write(data.join("tidy-plan-for-friday.json"), b"mine too").unwrap();
    std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
    let t = Targets { settings: dir.path().join("settings.json"), claude_json: dir.path().join(".claude.json"), eval_command: None, db: data.join("thor.db") };
    let none = FakeProcesses(RefCell::new(vec![]));
    phase_two(&t, dir.path(), true, &none).unwrap();
    for gone in ["thor.db", "order-owner.json", "loose-snapshot.json", "tidy-2026-11-19-1.json"] {
        assert!(!data.join(gone).exists(), "{gone}");
    }
    assert!(data.join("notes.txt").exists(), "a folder that is not THOR's own keeps what is not THOR's");
    assert!(data.join("tidy-plan-for-friday.json").exists(), "only THOR's exact undo log name goes, not any tidy-*.json");
    assert!(crate::tidy::is_undo_log_name("tidy-2026-11-19-12.json") && crate::tidy::is_undo_log_name("tidy-2026-11-19-1.undone.json"));
    assert!(!crate::tidy::is_undo_log_name("tidy-plan.json") && !crate::tidy::is_undo_log_name("tidy-2026-11-19-x.json") && !crate::tidy::is_undo_log_name("tidy-26-11-19-1.json"));
}

/// A memory in a folder the person named leaves nothing of THOR's behind:
/// its state files and folders go with it (they did not, and seven stayed),
/// while another file of theirs, or a folder that only has THOR's name, stays.
#[test]
fn phase_two_deletes_thors_state_files_in_a_folder_not_named_thor2_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("elsewhere");
    std::fs::create_dir_all(data.join("codeindex")).unwrap();
    std::fs::create_dir_all(data.join("eval-routine-backups")).unwrap();
    std::fs::create_dir_all(data.join("githooks")).unwrap();
    std::fs::create_dir_all(data.join("mine")).unwrap();
    std::fs::write(data.join("githooks").join("post-commit"), "#!/bin/sh\necho theirs\n").unwrap();
    std::fs::write(data.join("new.db"), b"memory").unwrap();
    for file in ["eval-routine-written.json", "guard-response-rulebook.json", "thor-bug-candidates.json", "thor-mode.json", "work-folders.json"] {
        std::fs::write(data.join(file), b"{}").unwrap();
    }
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
    let t = Targets { settings: dir.path().join("settings.json"), claude_json: dir.path().join(".claude.json"), eval_command: None, db: data.join("new.db") };
    let none = FakeProcesses(RefCell::new(vec![]));
    phase_two(&t, dir.path(), true, &none).unwrap();
    for gone in ["new.db", "codeindex", "eval-routine-backups", "eval-routine-written.json", "guard-response-rulebook.json", "thor-bug-candidates.json", "thor-mode.json", "work-folders.json"] {
        assert!(!data.join(gone).exists(), "{gone} is THOR's and goes");
    }
    assert!(data.join("notes.txt").exists() && data.join("mine").exists(), "what is not THOR's stays");
    assert!(data.join("githooks").exists(), "a githooks folder that is not THOR's (no THOR header) stays");
}

/// git's hooks folder that THOR made for ANOTHER memory is THOR's too and is
/// cleared; one somebody else made, or a missing one, never is.
#[test]
fn a_hooks_folder_thor_made_for_another_memory_is_recognised_and_nothing_else_is() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other").join("githooks");
    crate::githooks::install_git_hooks(&other, "codeindex", "index").unwrap();
    let theirs = dir.path().join("theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("pre-commit"), "#!/bin/sh\necho theirs\n").unwrap();
    let db = dir.path().join("mine").join("thor.db");
    assert!(hooks_path_is_thors(Some(&other.display().to_string()), &db), "another memory's THOR folder");
    assert!(!hooks_path_is_thors(Some(&theirs.display().to_string()), &db), "somebody else's folder");
    assert!(!hooks_path_is_thors(Some(&dir.path().join("gone").display().to_string()), &db), "a folder that is not there");
    // A folder that has one THOR dispatcher but not all is not trusted.
    std::fs::remove_file(other.join("pre-push")).unwrap();
    assert!(!hooks_path_is_thors(Some(&other.display().to_string()), &db));
}

/// The commands folder goes with THOR's routine only when nothing else is in it.
#[test]
fn the_commands_folder_goes_only_when_thors_routine_was_all_it_held() {
    let dir = tempfile::tempdir().unwrap();
    let git = FakeGit { current: None, unset_called: Cell::new(false) };
    let mut t = targets(dir.path());
    std::fs::write(&t.settings, "{}").unwrap();
    let alone = dir.path().join("commands-alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::write(alone.join("thor-eval.md"), "# THOR evaluation\n").unwrap();
    t.eval_command = Some(alone.join("thor-eval.md"));
    let report = phase_one(&t, &git).unwrap();
    assert!(report.eval_command_removed && report.commands_folder_removed && !alone.exists(), "{report:?}");
    assert!(report.plain_lines().iter().any(|l| l.contains("empty commands folder")));

    let shared = dir.path().join("commands-shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("thor-eval.md"), "# THOR evaluation\n").unwrap();
    std::fs::write(shared.join("mine.md"), "my own command").unwrap();
    t.eval_command = Some(shared.join("thor-eval.md"));
    let report = phase_one(&t, &git).unwrap();
    assert!(report.eval_command_removed && !report.commands_folder_removed, "{report:?}");
    assert!(shared.join("mine.md").exists(), "somebody else's command stays with its folder");
}

/// The other memory is named as it was written, never in lower case.
#[test]
fn the_connected_memory_is_shown_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let written = "C:\\Users\\Someone\\AppData\\Local\\Thor2\\Thor.db";
    let hook = json!({"type": "command", "command": "C:\\thor2\\serve.exe", "args": ["--db", written, "hook"]});
    std::fs::write(&settings, json!({"hooks": {"Stop": [{"hooks": [hook]}]}}).to_string()).unwrap();
    assert_eq!(connected_memories(&settings).unwrap(), vec![written.to_string()]);
}

/// A settings file that starts with a byte order mark is read, the hooks are
/// removed, and the mark is still there.
#[test]
fn a_byte_order_mark_is_read_and_kept_when_the_hooks_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    let settings = json!({"theme": "dark", "hooks": {"Stop": [shell_thor(), foreign_exec()]}});
    std::fs::write(&t.settings, format!("\u{feff}{}", serde_json::to_string_pretty(&settings).unwrap())).unwrap();
    let git = FakeGit { current: None, unset_called: Cell::new(false) };
    let report = phase_one(&t, &git).unwrap();
    assert_eq!(report.hooks_removed, 1);
    let bytes = std::fs::read(&t.settings).unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
    let now: Value = serde_json::from_str(String::from_utf8(bytes).unwrap().trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(now["hooks"]["Stop"], json!([foreign_exec()]));
    assert_eq!(now["theme"], json!("dark"));
}

#[test]
fn phase_two_refuses_while_thors_hooks_are_still_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = data_dir_with_memory(dir.path());
    t.db = PathBuf::from(DB);
    write_settings(&t);
    let none = FakeProcesses(RefCell::new(vec![]));
    let err = phase_two(&t, dir.path(), false, &none).unwrap_err().to_string();
    assert!(err.contains("still connected"), "{err}");
}

/// The folder is called `thor2`, but it can hold the person's own files and THOR's programs
/// (the memory sits beside `bin` on a default install): only what THOR itself wrote goes.
#[test]
fn phase_two_deletes_nothing_in_a_folder_named_thor2_that_thor_did_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let t = data_dir_with_memory(dir.path());
    let data = t.db.parent().unwrap();
    std::fs::create_dir_all(data.join("bin")).unwrap();
    std::fs::write(data.join("bin").join("serve.exe"), b"program").unwrap();
    std::fs::write(data.join("notes-of-the-owner.txt"), b"mine").unwrap();
    std::fs::write(data.join("transcript-cursors.json"), b"{}").unwrap();
    let none = FakeProcesses(RefCell::new(vec![]));
    phase_two(&t, dir.path(), true, &none).unwrap();
    assert!(
        data.join("bin").join("serve.exe").exists(),
        "the programs are not the memory"
    );
    assert!(
        data.join("notes-of-the-owner.txt").exists(),
        "a file THOR did not write stays"
    );
    assert!(
        !t.db.exists() && !data.join("transcript-cursors.json").exists(),
        "what THOR wrote goes"
    );
}

/// A removal that fails is said so and never reported as done.
#[test]
fn a_memory_file_that_could_not_be_deleted_is_reported_not_claimed() {
    let mut report = PhaseTwoReport::default();
    let path = PathBuf::from("thor.db-shm");
    report.record_deletion(&path, Err(std::io::Error::other("in use")));
    assert!(report.memory_deleted.is_empty(), "{report:?}");
    let lines = report.plain_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("! ") && l.contains("thor.db-shm") && l.contains("in use")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("deleted your memory")),
        "{lines:?}"
    );
}
