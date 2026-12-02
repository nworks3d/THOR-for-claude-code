use super::*;

/// The uninstall finds Claude Code's files where Claude Code keeps them.
#[test]
fn the_uninstall_finds_claude_codes_files_in_the_config_folder_when_one_is_set() {
    use std::ffi::OsStr;
    let db = PathBuf::from("/data/thor.db");
    let home = Some(OsStr::new("/home/ann"));
    let usual = Targets::found(None, home, None, None, db.clone()).unwrap();
    assert_eq!(usual.settings, Path::new("/home/ann/.claude/settings.json"));
    assert_eq!(usual.claude_json, Path::new("/home/ann/.claude.json"));
    assert_eq!(usual.eval_command.as_deref(), Some(Path::new("/home/ann/.claude/commands/thor-eval.md")));
    let moved = Targets::found(Some(OsStr::new("/data/cfg")), home, None, None, db.clone()).unwrap();
    assert_eq!(moved.settings, Path::new("/data/cfg/settings.json"));
    assert_eq!(moved.claude_json, Path::new("/data/cfg/.claude.json"));
    assert_eq!(moved.eval_command.as_deref(), Some(Path::new("/data/cfg/commands/thor-eval.md")));
    // A file named by hand wins over both; no home folder and no config folder finds nothing.
    let named = Targets::found(Some(OsStr::new("/data/cfg")), home, Some(PathBuf::from("/x/s.json")), None, db.clone()).unwrap();
    assert_eq!(named.settings, Path::new("/x/s.json"));
    assert_eq!(named.claude_json, Path::new("/data/cfg/.claude.json"));
    assert!(Targets::found(None, None, None, None, db).is_none());
}

/// End to end: THOR's hooks in a settings file that sits in a moved config folder are
/// found and removed, not only those in `~/.claude`.
#[test]
fn hooks_in_a_moved_config_folder_are_found_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let t = Targets::found(Some(dir.path().as_os_str()), None, None, None, PathBuf::from(DB)).unwrap();
    assert_eq!(t.settings, dir.path().join("settings.json"));
    write_settings(&t);
    let git = FakeGit { current: None, unset_called: Cell::new(false) };

    let report = phase_one(&t, &git).unwrap();

    assert_eq!(report.hooks_removed, 5, "{report:?}");
}

#[test]
fn phase_one_removes_thors_hooks_in_both_forms_and_leaves_foreign_ones_identical() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    write_settings(&t);
    let git = FakeGit { current: None, unset_called: Cell::new(false) };

    let report = phase_one(&t, &git).unwrap();
    assert_eq!(report.hooks_removed, 5, "{report:?}");
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&t.settings).unwrap()).unwrap();
    assert_eq!(now["theme"], json!("dark"));
    assert_eq!(now["hooks"]["SessionStart"], json!([foreign_shell()]));
    assert_eq!(now["hooks"]["PreToolUse"], json!([foreign_exec()]));
    assert_eq!(now["hooks"]["UserPromptSubmit"], json!([foreign_shell()]));
    assert_eq!(now["hooks"]["Stop"], json!([]), "a group that held only THOR goes");
    assert!(report.plain_lines().last().unwrap().contains("finish removing THOR"));
    assert!(dir.path().join("settings.json.bak").exists(), "the first backup is kept");

    // A second run is a no-op, byte for byte.
    let before = std::fs::read(&t.settings).unwrap();
    let again = phase_one(&t, &git).unwrap();
    assert_eq!(again.hooks_removed, 0);
    assert_eq!(std::fs::read(&t.settings).unwrap(), before);
}

#[test]
fn phase_one_refuses_a_settings_file_that_does_not_parse_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    std::fs::write(&t.settings, "{ not json").unwrap();
    std::fs::write(&t.claude_json, json!({"mcpServers": {"thor": {"command": "C:\\thor2\\mcp.exe"}}}).to_string()).unwrap();
    let git = FakeGit { current: None, unset_called: Cell::new(false) };
    assert!(phase_one(&t, &git).is_err());
    assert_eq!(std::fs::read_to_string(&t.settings).unwrap(), "{ not json");
    assert!(std::fs::read_to_string(&t.claude_json).unwrap().contains("thor"), "the tool server was not touched either");
}

#[test]
fn phase_one_removes_the_thor_server_only_and_the_eval_command() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    let other = json!({"type": "stdio", "command": "npx", "args": ["x"]});
    std::fs::write(
        &t.claude_json,
        json!({"userID": "u", "mcpServers": {"thor": {"type": "stdio", "command": "C:\\thor2\\mcp.exe", "args": []}, "other": other}}).to_string(),
    )
    .unwrap();
    std::fs::write(t.eval_command.as_ref().unwrap(), "# THOR evaluation\n").unwrap();
    let git = FakeGit { current: None, unset_called: Cell::new(false) };

    let report = phase_one(&t, &git).unwrap();
    assert!(report.tool_server_removed && report.eval_command_removed);
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&t.claude_json).unwrap()).unwrap();
    assert_eq!(now["mcpServers"], json!({"other": other}));
    assert_eq!(now["userID"], json!("u"));
    assert!(!t.eval_command.as_ref().unwrap().exists());

    let again = phase_one(&t, &git).unwrap();
    assert!(!again.tool_server_removed && !again.eval_command_removed);
}

#[test]
fn a_thor_entry_that_runs_another_program_is_left_in_the_tool_server_file() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    std::fs::write(&t.claude_json, json!({"mcpServers": {"thor": {"command": "C:\\mine\\my-server.exe"}}}).to_string()).unwrap();
    assert!(!remove_thor_tool_server(&t.claude_json).unwrap());
}

#[cfg(windows)]
#[test]
fn git_hooks_path_is_cleared_only_when_it_is_thors() {
    let dir = tempfile::tempdir().unwrap();
    let t = targets(dir.path());
    let theirs = FakeGit { current: Some("C:/their/hooks".to_string()), unset_called: Cell::new(false) };
    let report = phase_one(&t, &theirs).unwrap();
    assert!(!theirs.unset_called.get(), "somebody else's folder is never unset");
    assert_eq!(report.git_hooks_path_left.as_deref(), Some("C:/their/hooks"));

    let ours = FakeGit { current: Some("C:/Users/x/AppData/Local/thor2/githooks".to_string()), unset_called: Cell::new(false) };
    let report = phase_one(&t, &ours).unwrap();
    assert!(ours.unset_called.get());
    assert!(report.git_hooks_path_cleared.is_some());
    assert!(hooks_path_is_thors(Some("C:\\Users\\x\\AppData\\Local\\thor2\\githooks\\"), Path::new(DB)));
    assert!(!hooks_path_is_thors(None, Path::new(DB)));
}
