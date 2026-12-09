//! A THOR program that something calls but that is not on disk.
//!
//! An antivirus (Windows Defender, as a false positive) can quarantine one of THOR's programs. The
//! hook, the tool server entry or the scheduled task that calls it then fails with no other
//! message. This reads those places and names every THOR program that is missing, with the most
//! likely cause and the steps to get it back.
//!
//! Pure where it can be: the readers take text, the check takes an `exists`
//! answer, and only `defender_names` runs a program (read-only, no window).
//! Used by `doctor` (all four places) and by the session start (hooks, tool
//! server and the programs the memory's own sidecars show it has used - a
//! scheduled-task query is too slow for a session start).

use std::path::{Path, PathBuf};

/// The file stems of THOR's own programs: the one list every reader of a command line uses.
pub const THOR_PROGRAMS: [&str; 8] = ["serve", "mcp", "doctor", "sync", "backup", "install", "initstore", "library"];

/// The program a command line runs, as its lower-case file name without `.exe`: `serve` for
/// `"C:/thor2/Serve.exe" --db x hook`. Empty for an empty command.
pub(crate) fn program_stem(command: &str) -> String {
    let program = first_word(command).unwrap_or_default();
    let name = program.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// The first word of a command line, honouring double quotes.
fn first_word(command: &str) -> Option<String> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(rest[..end].to_string());
    }
    command.split_whitespace().next().map(str::to_string)
}

/// Every word of a command line, honouring double quotes.
fn words(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Whether `path` names one of THOR's programs by its file stem.
fn is_thor_program(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    THOR_PROGRAMS.contains(&stem.as_str()) && (extension == "exe" || extension.is_empty())
}

/// `%NAME%` words expanded from the environment; `None` when one is unknown
/// (the path cannot be judged then, so it is skipped rather than reported).
fn expand_env(word: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = word;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('%')?;
        out.push_str(&std::env::var(&after[..end]).ok()?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// The command of one hook entry as one quoted line, whichever form it is in:
/// shell form (`"command"` holds the whole line) is returned as it is, exec
/// form (`"command"` is the program and `"args"` its arguments) is joined with
/// every word quoted, so a reader can treat both alike.
pub fn hook_command_line(hook: &serde_json::Value) -> Option<String> {
    let command = hook.get("command")?.as_str()?;
    let Some(args) = hook.get("args").and_then(|a| a.as_array()) else {
        return Some(command.to_string());
    };
    let mut line = format!("\"{command}\"");
    for arg in args.iter().filter_map(|a| a.as_str()) {
        line.push_str(&format!(" \"{arg}\""));
    }
    Some(line)
}

/// The THOR programs the hooks of Claude Code's settings file call, and the
/// program of the `thor` tool server in its tool-server file. Other programs'
/// hooks are never read as ours. A file that is not JSON is an error naming it: reading it as "calls
/// nothing" would report every program as present.
pub fn programs_called(settings_text: Option<&str>, mcp_text: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let parse = |text: &str, what: &str| {
        serde_json::from_str::<serde_json::Value>(thor_core::json_config::strip_bom(text)).map_err(|e| format!("{what} is not valid JSON ({e})"))
    };
    if let Some(root) = settings_text.map(|t| parse(t, "Claude Code's settings file")).transpose()? {
        if let Some(events) = root.get("hooks").and_then(|h| h.as_object()) {
            let commands = events
                .values()
                .filter_map(|groups| groups.as_array())
                .flatten()
                .filter_map(|group| group.get("hooks").and_then(|h| h.as_array()))
                .flatten()
                .filter_map(hook_command_line);
            for command in commands {
                let command = command.as_str();
                let Some(program) = first_word(command).map(PathBuf::from) else { continue };
                if is_thor_program(&program) && command.contains("--db") {
                    out.push(program);
                }
            }
        }
    }
    if let Some(text) = mcp_text.filter(|t| t.contains("thor")) {
        let root = parse(text, "Claude Code's tool-server file")?;
        let server = root.get("mcpServers").and_then(|s| s.get("thor")).and_then(|t| t.get("command")).and_then(|c| c.as_str()).map(PathBuf::from);
        if let Some(program) = server.filter(|p| is_thor_program(p)) {
            out.push(program);
        }
    }
    Ok(out)
}

/// What a script file (the body of a `.ps1`) calls: every quoted `...exe`
/// path naming a THOR program, with no variable in it.
fn programs_in_script(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for quote in ['"', '\''] {
        for (i, piece) in text.split(quote).enumerate() {
            if i % 2 == 1 && piece.to_lowercase().ends_with(".exe") && !piece.contains('$') {
                let path = PathBuf::from(piece);
                if is_thor_program(&path) {
                    out.push(path);
                }
            }
        }
    }
    out
}

/// The THOR programs and scripts the scheduled tasks call, from the XML
/// `schtasks /query /xml` prints (language independent). A THOR script is
/// followed one step: the THOR programs it names are read as called too.
pub fn task_programs(xml: &str, read_script: &dyn Fn(&Path) -> Option<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for tag in ["Command", "Arguments"] {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        for piece in xml.split(&open).skip(1) {
            let Some(end) = piece.find(&close) else { continue };
            for word in words(&piece[..end]) {
                let Some(word) = expand_env(&word) else { continue };
                let path = PathBuf::from(&word);
                let lower = word.to_lowercase();
                if is_thor_program(&path) {
                    out.push(path);
                } else if (lower.ends_with(".ps1") || lower.ends_with(".vbs") || lower.ends_with(".cmd"))
                    && lower.replace('\\', "/").contains("thor")
                {
                    if let Some(text) = read_script(&path) {
                        out.extend(programs_in_script(&text));
                    }
                    out.push(path);
                }
            }
        }
    }
    out
}

/// The programs the memory's own sidecars show it has used, each expected
/// beside the other THOR programs in `bin_dir`: the ship sidecar means the
/// sync program, the backup sidecar the backup program. A folder holding none
/// of THOR's programs is not THOR's folder, and says nothing.
pub fn used_by_sidecars(db: &Path, bin_dir: &Path, exists: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let beside = |name: &str| bin_dir.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_string() });
    if !THOR_PROGRAMS.iter().any(|p| exists(&beside(p))) {
        return Vec::new();
    }
    let dir = db.parent().unwrap_or_else(|| Path::new("."));
    let mut out = Vec::new();
    if dir.join("sync-ship-state.json").is_file() {
        out.push(beside("sync"));
    }
    if dir.join("backup-state.json").is_file() {
        out.push(beside("backup"));
    }
    out
}

/// The called programs that are not there, each named once.
pub fn missing(called: Vec<PathBuf>, exists: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in called {
        let same = |other: &PathBuf| other.display().to_string().to_lowercase().replace('\\', "/")
            == path.display().to_string().to_lowercase().replace('\\', "/");
        if !exists(&path) && !out.iter().any(same) {
            out.push(path);
        }
    }
    out
}

/// Every THOR program called by the settings file's hooks, the tool-server
/// file, the sidecars of `db` (beside `bin_dir`) and, when given, the
/// scheduled tasks' XML - and not on disk. An error names the file that could not be read or is not
/// JSON, so "could not check" never reads as "all present"; a file that is not there is no error.
pub fn find(
    db: &Path,
    settings: Option<&Path>,
    mcp_json: Option<&Path>,
    bin_dir: Option<&Path>,
    tasks_xml: Option<&str>,
) -> Result<Vec<PathBuf>, String> {
    let read = |p: Option<&Path>| -> Result<Option<String>, String> {
        let Some(p) = p else { return Ok(None) };
        match std::fs::read_to_string(p) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} cannot be read ({e})", p.display())),
        }
    };
    let exists = |p: &Path| p.is_file();
    let mut called = programs_called(read(settings)?.as_deref(), read(mcp_json)?.as_deref())?;
    if let Some(bin_dir) = bin_dir {
        called.extend(used_by_sidecars(db, bin_dir, &exists));
    }
    if let Some(xml) = tasks_xml {
        called.extend(task_programs(xml, &|p| std::fs::read_to_string(p).ok()));
    }
    Ok(missing(called, &exists))
}

/// The session start's one line: hooks, tool server and sidecars (no
/// scheduled-task query, which is too slow here). `None` when all is there,
/// and it does not read Defender's history (a session start stays fast).
pub fn session_line(db: &Path) -> Option<String> {
    // Where Claude Code really keeps the two files (`claude_dirs`: a config folder a person
    // chose moves both).
    let settings = crate::claude_dirs::settings_file()?;
    let state = crate::claude_dirs::state_file()?;
    let bin_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    match find(db, Some(&settings), Some(&state), bin_dir.as_deref(), None) {
        Ok(gone) => words_for(&gone, &[], cfg!(windows)),
        Err(why) => Some(format!("THOR could not check whether the programs Claude Code calls are there: {why}.")),
    }
}

/// The file names Windows Defender's own detection history names, from the
/// lines of resources it printed: only THOR's (a program name or a THOR
/// folder). One name once.
pub fn parse_defender(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("file:_").to_string();
        let lower = line.to_lowercase().replace('\\', "/");
        let name = lower.rsplit('/').next().unwrap_or("").to_string();
        let ours = THOR_PROGRAMS.iter().any(|p| name == format!("{p}.exe")) || lower.contains("/thor");
        if ours && !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// How long the Defender query may take before it is given up (it runs from a hook and from `doctor`).
#[cfg(windows)]
const DEFENDER_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);

/// Windows Defender's detection history, read-only and without a window, only
/// when Windows lets this user read it (it may not without administrator
/// rights; then nothing is said). The THOR file names it shows.
#[cfg(windows)]
pub fn defender_names() -> Vec<String> {
    let script = "try { Get-MpThreatDetection -ErrorAction Stop | ForEach-Object { $_.Resources } } catch {}";
    let mut command = std::process::Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    thor_core::process::windows_powershell_own_modules(&mut command);
    let Ok(mut child) = thor_core::process::without_console_window(&mut command).spawn() else { return Vec::new() };
    let Some(mut stdout) = child.stdout.take() else { return Vec::new() };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut bytes);
        let _ = sender.send(bytes);
    });
    match receiver.recv_timeout(DEFENDER_LIMIT) {
        Ok(bytes) => {
            let _ = child.wait();
            parse_defender(&String::from_utf8_lossy(&bytes))
        }
        Err(_) => {
            // A PowerShell that does not answer must not hold a hook for ever.
            let _ = child.kill();
            let _ = child.wait();
            Vec::new()
        }
    }
}

#[cfg(not(windows))]
pub fn defender_names() -> Vec<String> {
    Vec::new()
}

/// The scheduled tasks' XML (`schtasks /query /xml`), readable without
/// administrator rights. Empty where there is no such program. The file named
/// by `THOR_SCHTASKS_XML` is read instead when that is set (a test, or a
/// machine where the query is not wanted); a missing file reads as no tasks.
pub fn scheduled_tasks_xml() -> String {
    if let Ok(file) = std::env::var("THOR_SCHTASKS_XML") {
        return std::fs::read_to_string(file).unwrap_or_default();
    }
    query_scheduled_tasks()
}

#[cfg(windows)]
fn query_scheduled_tasks() -> String {
    match thor_core::process::without_console_window(std::process::Command::new("schtasks").args(["/query", "/xml"])).output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).to_string(),
        Err(_) => String::new(),
    }
}

#[cfg(not(windows))]
fn query_scheduled_tasks() -> String {
    String::new()
}

/// The finding in plain words, or `None` when nothing is missing. `windows`
/// adds the Windows Security steps and the exclusion the assistant may OFFER
/// (never run unasked). `detected` is what Defender's history named, if it
/// could be read.
pub fn words_for(missing: &[PathBuf], detected: &[String], windows: bool) -> Option<String> {
    let first = missing.first()?;
    let names: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
    let folder = first.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let mut out = format!(
        "PROBLEM: THOR program missing: {}. Something calls it and it is not there, so that part of THOR cannot run (a hook or a scheduled task then fails with no other message).",
        names.join(", ")
    );
    if windows {
        out.push_str(
            " Most likely cause: an antivirus (usually Windows Defender) quarantined it as a false positive. To check and get it back: open Windows Security > Virus & threat protection > Protection history, look for an entry naming the file, open it and choose Actions > Restore. If there is no such entry, ask the assistant to run THOR's one-line download command from the install page again (the install program on its own does not bring a missing program back): it unpacks all the programs again and so puts this one back.",
        );
        if !detected.is_empty() {
            out.push_str(&format!(" Windows Defender's own history names: {}.", detected.join(", ")));
        }
        out.push_str(&format!(
            " FOR THE ASSISTANT: you may OFFER, never do it unasked, to add a Defender exclusion for the THOR program folder {folder}. Say plainly: it makes Defender stop scanning every file in that folder, so a bad file placed there would not be caught; Windows shows one administrator prompt; saying no is fine. Only after a clear yes in this conversation run: Start-Process powershell -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList '-NoProfile -Command Add-MpPreference -ExclusionPath \"{folder}\"' and then check it with (Get-MpPreference).ExclusionPath. THOR itself never changes a Windows security setting."
        ));
    } else {
        out.push_str(
            " Most likely cause: an antivirus or a cleanup removed it. Ask the assistant to run THOR's one-line download command from the install page again (the install program on its own does not bring a missing program back): it unpacks all the programs again and so puts this one back.",
        );
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const SETTINGS: &str = r#"{"hooks":{
        "SessionStart":[{"hooks":[{"type":"command","command":"\"C:\\Users\\a\\thor2\\serve.exe\" --db \"C:\\x\\thor.db\" hook"}]}],
        "Stop":[{"hooks":[{"type":"command","command":"C:/other/tool.exe --db y hook"}]}]}}"#;
    #[cfg(windows)]
    const MCP: &str = r#"{"mcpServers":{"thor":{"command":"C:\\Users\\a\\thor2\\mcp.exe","args":["--db","C:\\x\\thor.db"]},"other":{"command":"C:\\z\\serve.exe"}}}"#;

    #[test]
    fn a_config_file_that_is_not_json_is_an_error_not_an_empty_list() {
        let err = programs_called(Some("{ not json"), None).unwrap_err();
        assert!(err.contains("settings file") && err.contains("not valid JSON"), "{err}");
        let err = programs_called(None, Some("{ thor")).unwrap_err();
        assert!(err.contains("tool-server file"), "{err}");
        assert_eq!(programs_called(None, Some("{}")).unwrap(), Vec::<PathBuf>::new(), "no thor in it: nothing to read");
    }

    #[test]
    fn find_names_a_settings_file_that_is_not_json() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, "{ not json").unwrap();
        let db = dir.path().join("thor.db");
        assert!(find(&db, Some(&settings), None, None, None).is_err());
        assert_eq!(find(&db, Some(&dir.path().join("absent.json")), None, None, None).unwrap(), Vec::<PathBuf>::new());
    }

    // The fixtures use Windows paths, which only count as absolute on Windows.
    #[cfg(windows)]
    #[test]
    fn the_hook_and_tool_server_programs_are_found_and_other_hooks_are_not() {
        let found = programs_called(Some(SETTINGS), Some(MCP)).unwrap();
        assert_eq!(found, vec![PathBuf::from("C:\\Users\\a\\thor2\\serve.exe"), PathBuf::from("C:\\Users\\a\\thor2\\mcp.exe")]);
    }

    #[cfg(windows)]
    #[test]
    fn a_missing_program_is_named_once_and_a_present_one_is_not() {
        let called = programs_called(Some(SETTINGS), Some(MCP)).unwrap();
        let only_mcp = |p: &Path| p.ends_with("mcp.exe");
        let gone = missing([called.clone(), called].concat(), &only_mcp);
        assert_eq!(gone, vec![PathBuf::from("C:\\Users\\a\\thor2\\serve.exe")]);
        assert!(missing(vec![PathBuf::from("mcp.exe")], &only_mcp).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_scheduled_task_and_the_script_it_runs_are_followed_to_the_program() {
        let xml = r#"<Task><Actions><Exec><Command>powershell.exe</Command>
            <Arguments>-NoProfile -File "C:\Users\a\thor2\ship-hourly.ps1" -Db x</Arguments></Exec></Actions></Task>
            <Task><Actions><Exec><Command>C:\Windows\notepad.exe</Command></Exec></Actions></Task>"#;
        let script = |p: &Path| p.ends_with("ship-hourly.ps1").then(|| "$bin = \"C:\\Users\\a\\thor2\\sync.exe\"\n& $bin ship".to_string());
        let found = task_programs(xml, &script);
        assert!(found.contains(&PathBuf::from("C:\\Users\\a\\thor2\\sync.exe")), "{found:?}");
        assert!(found.contains(&PathBuf::from("C:\\Users\\a\\thor2\\ship-hourly.ps1")), "{found:?}");
        assert!(!found.iter().any(|p| p.ends_with("notepad.exe")));
    }

    #[test]
    fn the_sidecars_say_which_programs_the_memory_has_used() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let db = dir.path().join("thor.db");
        let serve = bin.join(if cfg!(windows) { "serve.exe" } else { "serve" });
        std::fs::write(&serve, b"x").unwrap();
        assert!(used_by_sidecars(&db, &bin, &|p| p.is_file()).is_empty(), "no ship sidecar: sync is not expected");
        std::fs::write(dir.path().join("sync-ship-state.json"), b"{}").unwrap();
        let expected = used_by_sidecars(&db, &bin, &|p| p.is_file());
        assert_eq!(expected.len(), 1);
        assert!(expected[0].file_stem().unwrap() == "sync");
        // A folder with none of THOR's programs is not THOR's folder.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(used_by_sidecars(&db, &elsewhere, &|p| p.is_file()).is_empty());
    }

    /// The Windows installer writes a hook as a program plus an argument list, not one line.
    #[test]
    fn a_hook_written_as_a_program_and_an_argument_list_is_read_like_a_command_line() {
        let exec = serde_json::json!({"type": "command", "command": "C:/Users/a/thor2/serve.exe", "args": ["--db", "C:/x/thor.db", "hook"]});
        assert_eq!(hook_command_line(&exec).as_deref(), Some("\"C:/Users/a/thor2/serve.exe\" \"--db\" \"C:/x/thor.db\" \"hook\""));
        let shell = serde_json::json!({"type": "command", "command": "serve --db x hook"});
        assert_eq!(hook_command_line(&shell).as_deref(), Some("serve --db x hook"), "shell form is returned as it is");
        assert_eq!(hook_command_line(&serde_json::json!({"type": "command"})), None, "no command, no line");

        let settings = serde_json::json!({"hooks": {
            "SessionStart": [{"hooks": [exec]}],
            "Stop": [{"hooks": [{"type": "command", "command": "C:/other/tool.exe", "args": ["--db", "y"]}]}],
        }})
        .to_string();
        let mcp = r#"{"mcpServers":{"thor":{"command":"C:/Users/a/thor2/mcp.exe"},"other":{"command":"C:/z/serve.exe"}}}"#;
        assert_eq!(
            programs_called(Some(&settings), Some(mcp)).unwrap(),
            vec![PathBuf::from("C:/Users/a/thor2/serve.exe"), PathBuf::from("C:/Users/a/thor2/mcp.exe")],
            "other programs' hooks and servers are not ours"
        );
    }

    #[test]
    fn a_command_line_is_read_by_its_program_stem_and_environment_words() {
        assert_eq!(program_stem("\"C:/thor2/Serve.exe\" --db x hook"), "serve");
        assert_eq!(program_stem("/opt/thor2/sync ship"), "sync");
        assert_eq!(program_stem(""), "");
        assert_eq!(expand_env("plain/word"), Some("plain/word".to_string()));
        assert_eq!(expand_env("%THOR_SURELY_UNSET_VARIABLE%/serve.exe"), None, "an unknown variable cannot be judged");
        assert_eq!(expand_env("%unterminated"), None);
        let path = std::env::var("PATH").expect("PATH is set");
        assert_eq!(expand_env("%PATH%"), Some(path));
    }

    #[test]
    fn a_scheduled_task_with_forward_slash_paths_is_followed_to_the_program() {
        let xml = "<Task><Actions><Exec><Command>powershell.exe</Command><Arguments>-File \"C:/Users/a/thor2/ship-hourly.ps1\"</Arguments></Exec></Actions></Task>";
        let script = |p: &Path| p.ends_with("ship-hourly.ps1").then(|| "& \"C:/Users/a/thor2/sync.exe\" ship".to_string());
        let found = task_programs(xml, &script);
        assert_eq!(found, vec![PathBuf::from("C:/Users/a/thor2/sync.exe"), PathBuf::from("C:/Users/a/thor2/ship-hourly.ps1")]);
    }

    #[test]
    fn the_backup_sidecar_means_the_backup_program_is_expected() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let db = dir.path().join("thor.db");
        std::fs::write(bin.join(if cfg!(windows) { "serve.exe" } else { "serve" }), b"x").unwrap();
        std::fs::write(dir.path().join("backup-state.json"), b"{}").unwrap();
        let expected = used_by_sidecars(&db, &bin, &|p| p.is_file());
        assert_eq!(expected.iter().map(|p| p.file_stem().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>(), vec!["backup"]);
    }

    #[test]
    fn defender_history_lines_keep_only_thor_files() {
        let text = "file:_C:\\Users\\a\\thor2\\sync.exe\nfile:_C:\\Users\\a\\Downloads\\game.exe\nfile:_C:\\Users\\a\\thor2\\sync.exe\n";
        assert_eq!(parse_defender(text), vec!["sync.exe".to_string()]);
        let in_thor_folder = "file:_C:\\Users\\a\\thor2\\helper.dll\nfile:_C:\\Users\\a\\Documents\\notes.txt";
        assert_eq!(parse_defender(in_thor_folder), vec!["helper.dll".to_string()], "any file in a THOR folder counts");
    }

    #[test]
    fn the_windows_advice_with_forward_slash_paths_offers_the_exclusion_for_the_program_folder() {
        let line = words_for(&[PathBuf::from("C:/Users/a/thor2/sync.exe")], &["sync.exe".to_string()], true).unwrap();
        for must in ["THOR program missing: C:/Users/a/thor2/sync.exe", "history names: sync.exe", "OFFER, never do it unasked", "Add-MpPreference -ExclusionPath"] {
            assert!(line.contains(must), "missing '{must}' in: {line}");
        }
        assert!(line.contains("THOR program folder C:/Users/a/thor2."), "{line}");
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_line_names_the_cause_the_steps_and_the_consented_exclusion() {
        let line = words_for(&[PathBuf::from("C:\\Users\\a\\thor2\\sync.exe")], &["sync.exe".to_string()], true).unwrap();
        for must in [
            "THOR program missing: C:\\Users\\a\\thor2\\sync.exe",
            "quarantined",
            "Windows Security > Virus & threat protection > Protection history",
            "one-line download command",
            "history names: sync.exe",
            "OFFER, never do it unasked",
            "stop scanning every file in that folder",
            "one administrator prompt",
            "saying no is fine",
            "Start-Process powershell -Verb RunAs -WindowStyle Hidden",
            "Add-MpPreference -ExclusionPath \"C:\\Users\\a\\thor2\"",
            "(Get-MpPreference).ExclusionPath",
        ] {
            assert!(line.contains(must), "missing '{must}' in: {line}");
        }
        assert!(line.is_ascii(), "plain ASCII only: {line}");
    }

    #[test]
    fn off_windows_there_is_no_defender_advice_and_nothing_missing_is_silent() {
        let line = words_for(&[PathBuf::from("/opt/thor2/sync")], &[], false).unwrap();
        assert!(!line.contains("Defender") && !line.contains("Add-MpPreference"), "{line}");
        assert!(line.contains("one-line download command"));
        assert_eq!(words_for(&[], &[], true), None);
    }
}
