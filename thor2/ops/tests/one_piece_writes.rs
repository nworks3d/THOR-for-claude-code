//! The files THOR replaces as a whole - the person's Claude Code settings and
//! state file, the safety copy of them, the reply rulebook, THOR's undo log, a
//! segment of the backup - are written in ONE piece, and every byte written is
//! exactly the byte the recipe gives.
//!
//! WHY. `std::fs::write` truncates the file and writes after. A crash or a full
//! disk inside that window leaves the person's Claude Code settings half written,
//! and Claude Code then starts with a settings file that does not parse; a reader
//! that looks at that moment (Claude Code reads its settings whenever it likes) sees
//! the same. A temporary file in the same folder, renamed over the target, leaves the
//! old file or the new one and nothing in between.
//!
//! WHAT IS PROVED HERE. (1) a reader never sees half a file while it is replaced;
//! (2) the settings and the state file come out byte for byte as the recipe gives, byte-order
//! mark and trailing newline included (the exact text is written out below, so a
//! change of the recipe shows); (3) the functions that hold these writes name no bare
//! `fs::write`, which is how a later edit would put the window back.

use ops::install::{install_hooks_as, install_tool_server, write_in_one_piece, HookSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const BOM: &str = "\u{feff}";

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// A reader that looks at `path` as fast as it can while `write` replaces it again and
/// again with one of two long texts. Returns (whole reads, reads that were part of a text).
fn read_while_writing(path: &Path, write: impl Fn(&Path, &[u8]) -> std::io::Result<()>) -> (u32, u32) {
    let old = vec![b'a'; 1_500_000];
    let new = vec![b'b'; 1_500_000];
    write(path, &old).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let (path, stop, old, new) = (path.to_path_buf(), stop.clone(), old.clone(), new.clone());
        std::thread::spawn(move || {
            let (mut whole, mut partial) = (0u32, 0u32);
            while !stop.load(Ordering::Relaxed) {
                // A read refused for an instant while the rename lands is no half file.
                if let Ok(bytes) = std::fs::read(&path) {
                    if bytes == old || bytes == new {
                        whole += 1;
                    } else {
                        partial += 1;
                    }
                }
            }
            (whole, partial)
        })
    };
    for round in 0..150 {
        write(path, if round % 2 == 0 { &new } else { &old }).unwrap();
    }
    stop.store(true, Ordering::Relaxed);
    reader.join().unwrap()
}

#[test]
fn a_reader_never_sees_half_a_file_while_it_is_replaced() {
    for (name, write) in [
        ("write_in_one_piece", (|p: &Path, b: &[u8]| write_in_one_piece(p, b)) as fn(&Path, &[u8]) -> std::io::Result<()>),
        ("write_always", |p: &Path, b: &[u8]| serve::store_dir::write_always(p, b)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (whole, partial) = read_while_writing(&path, write);
        assert_eq!(partial, 0, "{name}: a reader saw part of a file ({whole} whole reads)");
        assert!(whole > 0, "{name}: the reader never got to read");
        assert_eq!(names_in(dir.path()), vec!["settings.json"], "{name}: no temporary file is left behind");
    }
}

/// A settings file that is a link (a dotfiles manager keeps it so) is replaced where it
/// points, and the link stays a link.
#[cfg(unix)]
#[test]
fn a_file_that_is_a_link_is_replaced_where_it_points_and_the_link_stays() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("dotfiles").join("settings.json");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "old").unwrap();
    let link = dir.path().join("settings.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    write_in_one_piece(&link, "new").unwrap();

    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is still a link");
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
}

fn the_hook() -> HookSpec {
    HookSpec { event: "SessionStart", matcher: None, command: "\"C:/thor2/serve.exe\" --db \"C:/thor2/thor.db\" hook".to_string() }
}

/// What `install_hooks` has always written for `{"theme": "dark"}`, written out.
fn settings_after_the_install(bom: bool) -> String {
    let text = "{\n  \"hooks\": {\n    \"SessionStart\": [\n      {\n        \"hooks\": [\n          {\n            \"command\": \"\\\"C:/thor2/serve.exe\\\" --db \\\"C:/thor2/thor.db\\\" hook\",\n            \"type\": \"command\"\n          }\n        ]\n      }\n    ]\n  },\n  \"theme\": \"dark\"\n}\n";
    format!("{}{text}", if bom { BOM } else { "" })
}

#[test]
fn the_hooks_are_written_into_settings_json_with_the_bom_and_line_endings_kept() {
    for bom in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, format!("{}{{\"theme\": \"dark\"}}", if bom { BOM } else { "" })).unwrap();

        install_hooks_as(&path, &[the_hook()], false).unwrap();

        assert_eq!(String::from_utf8(std::fs::read(&path).unwrap()).unwrap(), settings_after_the_install(bom), "bom: {bom}");
        // The saved copy is the file as the person had it, byte for byte.
        assert_eq!(std::fs::read(dir.path().join("settings.json.bak")).unwrap(), format!("{}{{\"theme\": \"dark\"}}", if bom { BOM } else { "" }).into_bytes());
        assert_eq!(names_in(dir.path()), vec!["settings.json", "settings.json.bak"], "nothing else is left beside it");
        // And a second run changes nothing, byte for byte.
        let before = std::fs::read(&path).unwrap();
        install_hooks_as(&path, &[the_hook()], false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn the_tool_server_is_written_into_the_state_file_with_the_bom_and_line_endings_kept() {
    let args = vec!["--db".to_string(), "C:/thor2/thor.db".to_string()];
    for bom in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".claude.json");
        std::fs::write(&path, format!("{}{{\"userID\": \"u\"}}", if bom { BOM } else { "" })).unwrap();

        install_tool_server(&path, "thor", "C:/thor2/bin/mcp.exe", &args).unwrap();

        let want = format!(
            "{}{{\n  \"mcpServers\": {{\n    \"thor\": {{\n      \"args\": [\n        \"--db\",\n        \"C:/thor2/thor.db\"\n      ],\n      \"command\": \"C:/thor2/bin/mcp.exe\",\n      \"type\": \"stdio\"\n    }}\n  }},\n  \"userID\": \"u\"\n}}\n",
            if bom { BOM } else { "" }
        );
        assert_eq!(String::from_utf8(std::fs::read(&path).unwrap()).unwrap(), want, "bom: {bom}");
        assert_eq!(names_in(dir.path()), vec![".claude.json", ".claude.json.bak"], "nothing else is left beside it");
    }
}

/// The text a settings file holds after a rewrite: pretty JSON, one newline at the end, the
/// byte-order mark only when the file had one.
fn rewritten(value: &Value, bom: bool) -> String {
    format!("{}{}\n", if bom { BOM } else { "" }, serde_json::to_string_pretty(value).unwrap())
}

#[test]
fn the_uninstall_rewrites_the_settings_and_the_state_file_with_the_bom_and_line_endings_kept() {
    let ours = json!({"type": "command", "command": "\"C:/thor2/serve.exe\" --db \"C:/thor2/thor.db\" hook"});
    let foreign = json!({"type": "command", "command": "other-tool"});
    for bom in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let before = json!({"theme": "dark", "hooks": {"SessionStart": [{"hooks": [foreign.clone()]}, {"hooks": [ours.clone()]}]}});
        std::fs::write(&settings, rewritten(&before, bom)).unwrap();

        assert_eq!(ops::uninstall::remove_thor_hooks(&settings).unwrap(), 1);

        let after = json!({"theme": "dark", "hooks": {"SessionStart": [{"hooks": [foreign.clone()]}]}});
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), rewritten(&after, bom), "settings, bom: {bom}");

        let state = dir.path().join(".claude.json");
        let thor = json!({"type": "stdio", "command": "C:/thor2/bin/mcp.exe", "args": ["--db", "C:/thor2/thor.db"]});
        let before = json!({"userID": "u", "mcpServers": {"thor": thor, "mine": {"command": "mine.exe"}}});
        std::fs::write(&state, rewritten(&before, bom)).unwrap();

        assert!(ops::uninstall::remove_thor_tool_server(&state).unwrap());

        let after = json!({"userID": "u", "mcpServers": {"mine": {"command": "mine.exe"}}});
        assert_eq!(std::fs::read_to_string(&state).unwrap(), rewritten(&after, bom), "state file, bom: {bom}");
    }
}

#[test]
fn switching_the_backup_off_rewrites_the_settings_with_the_bom_and_line_endings_kept() {
    let db = "C:/thor2/thor.db";
    let backup = json!({"type": "command", "command": "\"C:/thor2/backup.exe\" --db \"C:/thor2/thor.db\" --repo \"C:/thor2/backup-repo\""});
    let foreign = json!({"type": "command", "command": "other-tool"});
    for bom in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let before = json!({"hooks": {"SessionStart": [{"hooks": [foreign.clone(), backup.clone()]}]}});
        std::fs::write(&settings, rewritten(&before, bom)).unwrap();

        assert_eq!(ops::backup_setup::remove_backup_hook(&settings, Path::new(db)).unwrap(), 1);

        let after = json!({"hooks": {"SessionStart": [{"hooks": [foreign.clone()]}]}});
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), rewritten(&after, bom), "bom: {bom}");
    }
}

fn source(relative: &str) -> String {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The text of the top-level function `name`: from `fn name(` to the first line that is just `}`.
fn function(source: &str, name: &str) -> String {
    let start = source.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("no function {name}"));
    let rest = &source[start..];
    let end = rest.find("\n}\n").unwrap_or_else(|| panic!("{name} never ends"));
    rest[..end].to_string()
}

#[test]
fn the_functions_that_replace_a_whole_file_hold_no_bare_write_any_more() {
    let guarded: [(&str, &[&str]); 11] = [
        ("src/githooks.rs", &["install_git_hooks"]),
        ("src/install/store_and_rulebook.rs", &["seed_response_rulebook"]),
        ("src/install/eval_command.rs", &["seed_eval_command", "write_eval_routine_record"]),
        ("src/install/hooks.rs", &["backup_once", "install_hooks_as"]),
        ("src/install/tool_server.rs", &["install_tool_server"]),
        ("src/install/project_marker.rs", &["write_project_marker"]),
        ("src/uninstall.rs", &["remove_hooks", "remove_thor_tool_server"]),
        ("src/backup_setup.rs", &["remove_backup_hook"]),
        ("src/pull.rs", &["carry_rulebook", "restore_rulebook", "install_rulebook"]),
        ("src/tidy.rs", &["save_log"]),
        ("../core/src/backup/export.rs", &["export_segments"]),
    ];
    for (file, names) in guarded {
        let text = source(file);
        for name in names {
            let body = function(&text, name);
            assert!(!body.contains("fs::write("), "{file}: {name} replaces a file with a bare fs::write again");
            assert!(!body.contains("fs::copy("), "{file}: {name} replaces a file with a bare fs::copy again");
        }
    }
}
