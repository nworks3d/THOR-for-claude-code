use super::*;

/// Whether one hook entry is THOR's own serve hook, wherever it points.
fn is_serve_hook_entry(hook: &Value) -> bool {
    hook_words(hook).is_some_and(|words| words_are_serve_hook(&words))
}

fn specs() -> Vec<HookSpec> {
    standard_hooks("C:\\fake\\serve.exe", "C:\\fake\\thor.db")
}

/// The defect this guards against, and it is the worst kind this project
/// has: a hook command that is written correctly-looking but does not
/// parse. `serve` takes `--db` as a GLOBAL option, before the subcommand.
/// With it after, every hook exits 1 with "unexpected argument '--db'" -
/// and hooks fail open, so nothing complains and the memory simply stops
/// speaking. Caught only by running the command this function writes.
#[test]
fn the_command_puts_db_before_the_subcommand() {
    let specs = standard_hooks("C:\\thor2\\bin\\serve.exe", "C:\\thor2\\thor.db");
    for spec in &specs {
        assert_eq!(
            spec.command, "\"C:\\thor2\\bin\\serve.exe\" --db \"C:\\thor2\\thor.db\" hook",
            "the {} hook must call serve the way serve's own CLI parses it",
            spec.event
        );
        let db_at = spec.command.find("--db").expect("the command must name --db");
        let sub_at = spec.command.find(" hook").expect("the command must call the hook subcommand");
        assert!(db_at < sub_at, "--db is a global option, so it comes first: {}", spec.command);
    }
}

/// A fresh write in exec form: program in `command`, one argument per
/// `args` element, and `onFailure: continue` so a hook that cannot start
/// never blocks the tool call it watches (Windows without Git Bash).
#[test]
fn a_fresh_write_in_exec_form_has_args_and_on_failure_continue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    install_hooks_as(&path, &specs(), true).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for event in ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"] {
        let hook = &written["hooks"][event][0]["hooks"][0];
        assert_eq!(hook["type"], json!("command"));
        assert_eq!(hook["command"], json!("C:\\fake\\serve.exe"), "{event}");
        assert_eq!(hook["args"], json!(["--db", "C:\\fake\\thor.db", "hook"]), "{event}");
        assert_eq!(hook["onFailure"], json!("continue"), "{event}");
    }
    assert_eq!(written["hooks"]["PreToolUse"][0]["matcher"], json!("*"));
    // The platform default is exec form on Windows and shell form elsewhere.
    let other = dir.path().join("platform.json");
    install_hooks(&other, &specs()).unwrap();
    let platform: Value = serde_json::from_str(&fs::read_to_string(&other).unwrap()).unwrap();
    assert_eq!(platform["hooks"]["Stop"][0]["hooks"][0].get("args").is_some(), cfg!(windows));
}

/// A shell-form entry of ours from an older install is rewritten in place
/// (same group, same position), and a second run changes nothing.
#[test]
fn an_old_shell_form_entry_of_ours_is_upgraded_in_place_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    install_hooks_as(&path, &specs(), false).unwrap();
    let old: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!(old["hooks"]["Stop"][0]["hooks"][0].get("args").is_none());

    let upgrade = install_hooks_as(&path, &specs(), true).unwrap();
    assert!(upgrade.results.iter().all(|(_, o)| *o == HookOutcome::Upgraded), "{:?}", upgrade.results);
    let now: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for event in ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"] {
        assert_eq!(now["hooks"][event].as_array().unwrap().len(), 1, "{event}: rewritten in place, not appended");
        let hook = &now["hooks"][event][0]["hooks"][0];
        assert_eq!(hook["command"], json!("C:\\fake\\serve.exe"));
        assert_eq!(hook["args"], json!(["--db", "C:\\fake\\thor.db", "hook"]));
        assert_eq!(hook["onFailure"], json!("continue"));
    }

    let before = fs::read(&path).unwrap();
    let again = install_hooks_as(&path, &specs(), true).unwrap();
    assert!(again.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent), "{:?}", again.results);
    assert_eq!(fs::read(&path).unwrap(), before, "a second run must not change the file");
}

/// A hook that is not ours, in either form, is never touched by an upgrade.
#[test]
fn a_foreign_hook_stays_byte_identical_through_an_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let foreign_shell = json!({"hooks": [{"type": "command", "command": "\"C:\\\\tools\\\\other.exe\" --db \"C:\\\\fake\\\\thor.db\" hook"}]});
    let foreign_exec = json!({"hooks": [{"type": "command", "command": "node", "args": ["x.js", "hook"]}]});
    let start = json!({"hooks": {"Stop": [foreign_shell, foreign_exec]}});
    fs::write(&path, serde_json::to_string_pretty(&start).unwrap()).unwrap();

    install_hooks_as(&path, &specs(), true).unwrap();
    let now: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(now["hooks"]["Stop"][0], start["hooks"]["Stop"][0]);
    assert_eq!(now["hooks"]["Stop"][1], start["hooks"]["Stop"][1]);
    assert_eq!(now["hooks"]["Stop"].as_array().unwrap().len(), 3, "ours was appended after theirs");
}

#[test]
fn a_hook_pointing_at_a_vanished_program_is_repointed_in_exec_form() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let new_exe = dir.path().join("serve.exe");
    fs::write(&new_exe, b"x").unwrap();
    // Built from the temp folder, not written as "C:\\...": on Linux a
    // backslash is no separator, so the program name would not be found.
    let gone = dir.path().join("gone").join("serve.exe");
    install_hooks_as(&path, &standard_hooks(&gone.display().to_string(), "C:\\fake\\thor.db"), true).unwrap();
    let moved = standard_hooks(&new_exe.display().to_string(), "C:\\fake\\thor.db");
    let report = install_hooks_as(&path, &moved, true).unwrap();
    assert!(report.results.iter().all(|(_, o)| *o == HookOutcome::Replaced), "{:?}", report.results);
    let now: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let hook = &now["hooks"]["Stop"][0]["hooks"][0];
    assert_eq!(hook["command"], json!(new_exe.display().to_string()));
    assert_eq!(hook["onFailure"], json!("continue"));
}

#[test]
fn a_fresh_settings_file_gets_all_four_hooks_added() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let report = install_hooks(&path, &specs()).unwrap();
    assert_eq!(report.results.len(), 4);
    assert!(report.results.iter().all(|(_, o)| *o == HookOutcome::Added));
    assert!(report.backup_path.is_none(), "nothing existed yet, so there is nothing to back up");

    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
    assert_eq!(written["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    assert_eq!(written["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 1);
    assert_eq!(written["hooks"]["PreToolUse"][0]["matcher"], json!("*"));
    assert!(written["hooks"]["SessionStart"][0].get("matcher").is_none());
    // Surface 5: the Response Guard on the Stop hook - the one that was
    // missing and let a whole session of untidy replies through.
    assert_eq!(written["hooks"]["Stop"].as_array().unwrap().len(), 1);
}

/// The defect this guards against: a naive installer appends its group
/// unconditionally, so running `install` twice (a re-run, a second agent
/// setup pass) leaves TWO identical hook entries firing the same command
/// on every session start.
#[test]
fn a_second_install_adds_nothing_new() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    install_hooks(&path, &specs()).unwrap();
    let second = install_hooks(&path, &specs()).unwrap();

    assert!(
        second.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent),
        "the second run must recognise every hook as already installed: {:?}",
        second.results
    );
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for event in ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"] {
        assert_eq!(
            written["hooks"][event].as_array().unwrap().len(),
            1,
            "event {event} must still carry exactly one group after a second install"
        );
    }
}

/// Running the installer with `C:/x/thor.db` over hooks written
/// with backslashes added a duplicate of every hook. The same program and
/// store in another spelling (separators, quoting, case on Windows) is the
/// same hook.
#[test]
fn the_same_hooks_in_another_path_spelling_are_already_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    install_hooks(&path, &standard_hooks("C:\\thor2\\bin\\serve.exe", "C:\\thor2\\thor.db")).unwrap();
    let before = fs::read(&path).unwrap();

    let slashes = install_hooks(&path, &standard_hooks("C:/thor2/bin/serve.exe", "C:/thor2/thor.db")).unwrap();
    assert!(
        slashes.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent),
        "forward slashes over backslashes must add nothing: {:?}",
        slashes.results
    );
    assert!(slashes.replaced.is_empty());
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for event in ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"] {
        assert_eq!(written["hooks"][event].as_array().unwrap().len(), 1, "{event} must not gain a duplicate");
    }
    assert_eq!(fs::read(&path).unwrap(), before, "the existing hooks must stay as they were");

    // An unquoted spelling of the same command is the same command too.
    let unquoted = vec![HookSpec {
        event: "Stop",
        matcher: None,
        command: "C:/thor2/bin/serve.exe --db C:/thor2/thor.db hook".to_string(),
    }];
    let third = install_hooks(&path, &unquoted).unwrap();
    assert_eq!(third.results[0].1, HookOutcome::AlreadyPresent);

    if cfg!(windows) {
        let shouting = install_hooks(&path, &standard_hooks("c:\\THOR2\\bin\\SERVE.EXE", "C:\\Thor2\\THOR.db")).unwrap();
        assert!(shouting.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent), "case is ignored on Windows");
    }
}

/// THOR's own serve hooks are recognised by the serve program and `hook`,
/// wherever they point: a reinstall from another program folder, or for
/// another memory, REPLACES them, never adds a second set. Another
/// program (not serve) or another flag is somebody else's and is left.
#[test]
fn a_reinstall_from_another_program_folder_or_store_replaces_thors_own_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // Real programs on disk, so the "binary is gone" repair stays out of this question.
    let first = dir.path().join("one");
    let second = dir.path().join("two");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    for folder in [&first, &second] {
        fs::write(folder.join("serve.exe"), b"x").unwrap();
    }
    let foreign = json!({"hooks": [{"type": "command", "command": "node", "args": ["guard.js", "hook"]}]});
    fs::write(&path, serde_json::to_string_pretty(&json!({"hooks": {"Stop": [foreign.clone()]}})).unwrap()).unwrap();
    let exe_one = first.join("serve.exe").display().to_string();
    let exe_two = second.join("serve.exe").display().to_string();
    install_hooks_as(&path, &standard_hooks(&exe_one, "C:\\thor2\\thor.db"), true).unwrap();

    // Another program folder, same memory.
    let moved = install_hooks_as(&path, &standard_hooks(&exe_two, "C:\\thor2\\thor.db"), true).unwrap();
    assert!(moved.results.iter().all(|(_, o)| *o == HookOutcome::Replaced), "{:?}", moved.results);
    assert_eq!(moved.replaced.len(), 4, "each replaced entry is reported: {:?}", moved.replaced);
    // And another memory from yet the first folder again.
    let other_store = install_hooks_as(&path, &standard_hooks(&exe_one, "C:/other/thor.db"), true).unwrap();
    assert!(other_store.results.iter().all(|(_, o)| *o == HookOutcome::Replaced), "{:?}", other_store.results);

    let now: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for event in ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"] {
        let serve_hooks = now["hooks"][event]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["hooks"].as_array().unwrap().iter())
            .filter(|h| is_serve_hook_entry(h))
            .count();
        assert_eq!(serve_hooks, 1, "{event} holds exactly one set of THOR's serve hooks: {now}");
    }
    assert_eq!(now["hooks"]["Stop"][0], foreign, "somebody else's hook is untouched");
    assert_eq!(now["hooks"]["SessionStart"][0]["hooks"][0]["args"][1], json!("C:/other/thor.db"));

    // Running the same install again changes nothing.
    let again = install_hooks_as(&path, &standard_hooks(&exe_one, "C:/other/thor.db"), true).unwrap();
    assert!(again.results.iter().all(|(_, o)| *o == HookOutcome::AlreadyPresent), "{:?}", again.results);

    // Two copies of THOR's own hook that were already there (an older
    // install) collapse into the one this install writes.
    let mut twice: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let extra = twice["hooks"]["Stop"][1].clone();
    twice["hooks"]["Stop"].as_array_mut().unwrap().push(json!({"hooks": [{"type": "command", "command": exe_two, "args": ["--db", "C:/old/thor.db", "hook"]}]}));
    assert_ne!(extra, Value::Null);
    fs::write(&path, serde_json::to_string_pretty(&twice).unwrap()).unwrap();
    let collapsed = install_hooks_as(&path, &standard_hooks(&exe_one, "C:/other/thor.db"), true).unwrap();
    assert!(collapsed.results.iter().any(|(e, o)| e == "Stop" && *o == HookOutcome::Replaced), "{:?}", collapsed.results);
    let after: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 2, "the foreign hook and one of ours: {after}");

    assert!(!same_spelling("\"a.exe\" --db \"b.db\" hook", "\"a.exe\" --db \"b.db\" hook --extra"));
    assert!(!same_spelling("\"C:\\a b\\x.exe\" hook", "\"C:\\a\" \"b\\x.exe\" hook"));
    // Another program is not THOR's serve hook.
    assert!(!is_serve_hook_entry(&json!({"type": "command", "command": "C:/thor2/bin/other.exe", "args": ["--db", "x", "hook"]})));
}

/// The daily backup's connection moves with a reinstall from another program
/// folder (same memory), and the backup of ANOTHER memory is left alone.
#[test]
fn a_reinstall_moves_the_backup_hook_of_the_same_memory_and_not_another_memorys() {
    use crate::backup_setup::hook_spec;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // Real programs on disk, so the "binary is gone" repair stays out of this question.
    let old_exe = dir.path().join("old").join("backup.exe");
    let new_exe = dir.path().join("new").join("backup.exe");
    for exe in [&old_exe, &new_exe] {
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(exe, b"x").unwrap();
    }
    let (old_exe, new_exe) = (old_exe.display().to_string(), new_exe.display().to_string());
    let old = hook_spec(&old_exe, "C:/thor2/thor.db", "C:/thor2/backup-repo");
    let other = hook_spec(&old_exe, "C:/elsewhere/thor.db", "C:/elsewhere/backup-repo");
    install_hooks_as(&path, &[old, other], true).unwrap();
    let new = hook_spec(&new_exe, "C:/thor2/thor.db", "C:/thor2/backup-repo");
    let report = install_hooks_as(&path, std::slice::from_ref(&new), true).unwrap();
    assert_eq!(report.results[0].1, HookOutcome::Replaced, "{:?}", report.results);
    let now: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let groups: Vec<&Value> = now["hooks"]["SessionStart"].as_array().unwrap().iter().flat_map(|g| g["hooks"].as_array().unwrap().iter()).collect();
    assert_eq!(groups.len(), 2, "one backup per memory: {now}");
    let mine = groups.iter().find(|h| h["args"][1] == json!("C:/thor2/thor.db")).unwrap();
    assert_eq!(mine["command"], json!(new_exe), "this memory's backup moved: {now}");
    let theirs = groups.iter().find(|h| h["args"][1] == json!("C:/elsewhere/thor.db")).unwrap();
    assert_eq!(theirs["command"], json!(old_exe), "the other memory's backup stays: {now}");
    // The same install again changes nothing.
    let again = install_hooks_as(&path, &[new], true).unwrap();
    assert_eq!(again.results[0].1, HookOutcome::AlreadyPresent);
}

/// A settings file that starts with a UTF-8 byte order mark (an editor, or
/// Windows PowerShell 5.1's Set-Content -Encoding UTF8, writes one) is read,
/// and written back WITH it, the foreign content unchanged.
#[test]
fn a_settings_file_with_a_byte_order_mark_is_read_and_keeps_its_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let start = serde_json::to_string_pretty(&json!({"theme": "dark", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "other"}]}]}})).unwrap();
    fs::write(&path, format!("\u{feff}{start}\n")).unwrap();
    install_hooks(&path, &specs()).unwrap();
    let bytes = fs::read(&path).unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF], "the byte order mark is kept");
    let text = String::from_utf8(bytes).unwrap();
    let now: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(now["theme"], json!("dark"));
    assert_eq!(now["hooks"]["Stop"][0]["hooks"][0]["command"], json!("other"));
    assert_eq!(now["hooks"]["Stop"].as_array().unwrap().len(), 2);
    // The saved copy is the file exactly as it was, mark included.
    assert!(fs::read(dir.path().join("settings.json.bak")).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
    // A second run changes nothing, byte for byte.
    let before = fs::read(&path).unwrap();
    install_hooks(&path, &specs()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    // A file without a mark gets none.
    let plain = dir.path().join("plain.json");
    fs::write(&plain, "{}").unwrap();
    install_hooks(&plain, &specs()).unwrap();
    assert!(!fs::read(&plain).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
}

#[test]
fn a_tool_server_file_with_a_byte_order_mark_keeps_its_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".claude.json");
    fs::write(&path, "\u{feff}{\"userID\": \"u\"}").unwrap();
    install_tool_server(&path, "thor", "C:/thor2/bin/mcp.exe", &server_args("C:/thor2/thor.db")).unwrap();
    let bytes = fs::read(&path).unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
    let now: Value = serde_json::from_str(String::from_utf8(bytes).unwrap().trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(now["userID"], json!("u"));
    assert!(now["mcpServers"]["thor"].is_object());
}

/// The tool server entry in the user's `.claude.json` gets the same
/// treatment: another spelling of the same program and store is left alone
/// (no rewrite, no backup), a different store is still replaced.
#[test]
fn the_tool_server_in_another_path_spelling_is_already_registered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".claude.json");
    install_tool_server(&path, "thor", "C:\\thor2\\bin\\mcp.exe", &server_args("C:\\thor2\\thor.db")).unwrap();
    let before = fs::read(&path).unwrap();

    let same = install_tool_server(&path, "thor", "C:/thor2/bin/mcp.exe", &server_args("C:/thor2/thor.db")).unwrap();
    assert_eq!(same.outcome, ServerOutcome::AlreadyPresent);
    assert!(same.backup_path.is_none());
    assert_eq!(fs::read(&path).unwrap(), before, "the file must not be rewritten");

    let other = install_tool_server(&path, "thor", "C:/thor2/bin/mcp.exe", &server_args("C:/other/thor.db")).unwrap();
    assert_eq!(other.outcome, ServerOutcome::Replaced, "a different store is a real change");
}

/// The other defect this guards against: an installer that "cleans up"
/// or rewrites the hooks array wholesale would silently delete another
/// tool's hook (or an earlier hand-written one) the moment it runs.
#[test]
fn install_leaves_a_foreign_hook_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "hooks": {
                "SessionStart": [
                    { "hooks": [ { "type": "command", "command": "\"C:\\\\some\\\\other-tool.exe\" backup" } ] }
                ]
            },
            "permissions": { "allow": ["Bash(ls:*)"] }
        }))
        .unwrap(),
    )
    .unwrap();

    let report = install_hooks(&path, &specs()).unwrap();
    assert_eq!(
        report.results.iter().find(|(e, _)| e == "SessionStart").unwrap().1,
        HookOutcome::Added,
        "our own SessionStart hook must still be added alongside the foreign one"
    );

    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let session_start = written["hooks"]["SessionStart"].as_array().unwrap();
    assert_eq!(session_start.len(), 2, "the foreign hook must survive, plus our own");
    assert!(
        session_start.iter().any(|g| group_has_command(g, "\"C:\\\\some\\\\other-tool.exe\" backup")),
        "the pre-existing foreign hook must be byte-identical, not merged or rewritten"
    );
    // Unrelated top-level keys must survive completely untouched too.
    assert_eq!(written["permissions"]["allow"][0], json!("Bash(ls:*)"));
}

/// Refusal test: invalid JSON must never be silently replaced with a
/// fresh `{}` (that would look like a successful install while quietly
/// discarding every setting the file held).
#[test]
fn install_refuses_invalid_json_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let original = "{ this is not valid json ,,, ";
    fs::write(&path, original).unwrap();

    let err = install_hooks(&path, &specs());
    assert!(err.is_err(), "invalid JSON must be refused, not repaired or replaced");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original,
        "a refused install must leave the file exactly as it was"
    );
}

#[test]
fn install_refuses_a_non_object_hooks_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, serde_json::to_string(&json!({ "hooks": "not-an-object" })).unwrap()).unwrap();
    let err = install_hooks(&path, &specs());
    assert!(err.is_err(), "an unrecognised \"hooks\" shape must be refused, not overwritten");
}

#[test]
fn install_backs_up_the_original_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let original = serde_json::to_string_pretty(&json!({ "hooks": {}, "marker": "original" })).unwrap();
    fs::write(&path, &original).unwrap();

    let report = install_hooks(&path, &specs()).unwrap();
    let backup = report.backup_path.expect("an existing file must be backed up");
    assert_eq!(fs::read_to_string(&backup).unwrap(), original, "the backup must hold the pre-install content");
}

/// A second install must not replace the user's pristine backup with the
/// already-wired file: the "Remove THOR completely" steps rely on it.
#[test]
fn a_second_install_keeps_the_first_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, "{}").unwrap();

    let first = install_hooks(&path, &specs()).unwrap();
    let backup = first.backup_path.expect("an existing file must be backed up");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{}");

    let second = install_hooks(&path, &specs()).unwrap();
    assert_eq!(second.backup_path.as_ref(), Some(&backup), "the report still names the one backup");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{}", "the backup must still hold the pre-THOR file");
}

/// The same rule for the tool-server file, when a later write does change it.
#[test]
fn a_replaced_tool_server_entry_keeps_the_first_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".claude.json");
    fs::write(&path, "{}").unwrap();
    install_tool_server(&path, "thor", "mcp.exe", &server_args("a.db")).unwrap();
    let second = install_tool_server(&path, "thor", "mcp.exe", &server_args("b.db")).unwrap();
    let backup = second.backup_path.expect("a changed file has a backup");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{}");
}

/// The defect this guards against, and it is this project's worst class:
/// move the binaries, run install again, and the old hooks stayed. They
/// call a binary that is gone, and a hook that cannot run fails OPEN - so
/// the agent carries on and the memory simply never speaks again, with
/// nothing reporting it and no uninstall to clean it up.
#[test]
fn a_hook_whose_binary_is_gone_is_repointed_not_duplicated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // A real binary at the new location, so only the OLD one is missing.
    let new_exe = dir.path().join("serve.exe");
    fs::write(&new_exe, b"not really a binary, but it exists").unwrap();
    // The GONE binary's path uses THIS platform's own separators, never a
    // Windows literal. `stale_thor_command` decides staleness with
    // `Path::file_name`, and on Linux a backslash is an ordinary character:
    // "C:\gone\serve.exe" is then ONE filename component, not
    // ".../serve.exe", so it never matched our file name and the repoint
    // silently did not fire. That made this test pass on Windows and fail on
    // the Linux CI runner - caught the first time a v2 tag actually built,
    let gone = dir.path().join("gone");
    let old_command =
        format!("\"{}\" --db \"{}\" hook", gone.join("serve.exe").display(), gone.join("thor.db").display());
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "hooks": { "SessionStart": [ { "hooks": [ { "type": "command", "command": old_command } ] } ] }
        }))
        .unwrap(),
    )
    .unwrap();

    let specs =
        standard_hooks(&new_exe.display().to_string(), &dir.path().join("thor.db").display().to_string());
    let report = install_hooks(&path, &specs).unwrap();

    assert_eq!(
        report.results.iter().find(|(e, _)| e == "SessionStart").unwrap().1,
        HookOutcome::Replaced
    );
    assert!(
        report.replaced.iter().any(|c| c == &old_command),
        "the replacement must be reported, or the move happened silently: {:?}",
        report.replaced
    );
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let groups = written["hooks"]["SessionStart"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "it must be repointed in place, never appended beside the dead one");
    assert!(!format!("{groups:?}").contains("gone"), "the dead path must be gone: {groups:?}");
}

/// One THOR per account: a hook of ours whose binary still EXISTS but
/// points at another memory is replaced too, never left beside a second
/// set. Recognised by the serve program and `hook`, wherever it points.
#[test]
fn a_hook_of_ours_whose_binary_still_exists_is_replaced_not_duplicated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let other_exe = dir.path().join("serve.exe");
    fs::write(&other_exe, b"exists").unwrap();
    let their_command = format!("\"{}\" --db \"C:\\\\other\\\\thor.db\" hook", other_exe.display());
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "hooks": { "SessionStart": [ { "hooks": [ { "type": "command", "command": their_command } ] } ] }
        }))
        .unwrap(),
    )
    .unwrap();

    let specs = standard_hooks(&other_exe.display().to_string(), "C:\\mine\\thor.db");
    let report = install_hooks(&path, &specs).unwrap();

    assert_eq!(report.results.iter().find(|(e, _)| e == "SessionStart").unwrap().1, HookOutcome::Replaced);
    assert_eq!(report.replaced.len(), 1, "the older hook is reported: {:?}", report.replaced);
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        written["hooks"]["SessionStart"].as_array().unwrap().len(),
        1,
        "one set only, pointing at this memory"
    );
}

/// A foreign tool's hook is never touched, dead or alive: the file name
/// has to match ours before anything is considered.
#[test]
fn a_foreign_hook_with_a_dead_path_is_still_not_ours_to_repoint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let new_exe = dir.path().join("serve.exe");
    fs::write(&new_exe, b"exists").unwrap();
    let foreign = "\"C:\\gone\\other-tool.exe\" backup";
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "hooks": { "SessionStart": [ { "hooks": [ { "type": "command", "command": foreign } ] } ] }
        }))
        .unwrap(),
    )
    .unwrap();

    let report = install_hooks(&path, &standard_hooks(&new_exe.display().to_string(), "db")).unwrap();
    assert!(report.replaced.is_empty());
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        format!("{:?}", written["hooks"]["SessionStart"]).contains("other-tool.exe"),
        "somebody else's hook must survive untouched"
    );
}

/// A group whose first hook carries no string command must not hide a stale THOR hook after
/// it: the later hook is still examined and repointed.
#[test]
fn a_hook_without_a_command_does_not_hide_a_stale_one_after_it() {
    let gone = "C:/thor2-gone-folder/serve.exe";
    let stale = format!("\"{gone}\" --db \"C:/x/thor.db\" hook");
    let group = json!({"hooks": [
        {"type": "command"},
        {"type": "command", "command": stale},
    ]});
    assert_eq!(stale_thor_command(&group, "C:/thor2-now/serve.exe"), Some(stale));
}

/// A program that never answers is reported instead of holding the installer for ever.
#[test]
fn a_program_that_never_answers_is_reported_as_hung() {
    #[cfg(windows)]
    let mut command = {
        let mut c = std::process::Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut c = std::process::Command::new("sleep");
        c.arg("30");
        c
    };
    let began = std::time::Instant::now();
    let problem = launch_problem_of(&mut command, Path::new("serve"), std::time::Duration::from_millis(300))
        .expect("a hung program is a problem");
    assert!(problem.contains("did not answer"), "{problem}");
    assert!(began.elapsed() < std::time::Duration::from_secs(20), "the limit ended the wait");
}
