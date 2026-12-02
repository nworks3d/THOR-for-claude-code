use super::*;

#[test]
fn a_fresh_file_gets_the_tool_server() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    let report =
        install_tool_server(&path, "thor", "C:\\thor2\\bin\\mcp.exe", &server_args("C:\\thor2\\thor.db")).unwrap();

    assert_eq!(report.outcome, ServerOutcome::Added);
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["mcpServers"]["thor"]["command"], json!("C:\\thor2\\bin\\mcp.exe"));
    assert_eq!(written["mcpServers"]["thor"]["type"], json!("stdio"));
    assert_eq!(written["mcpServers"]["thor"]["args"][1], json!("C:\\thor2\\thor.db"));
}

/// The defect this guards against: a re-run that rewrites an already
/// correct file, which churns its formatting and writes a `.bak` that says
/// something changed when nothing did.
#[test]
fn a_second_registration_leaves_the_file_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    install_tool_server(&path, "thor", "mcp.exe", &server_args("thor.db")).unwrap();
    let after_first = fs::read(&path).unwrap();

    let second = install_tool_server(&path, "thor", "mcp.exe", &server_args("thor.db")).unwrap();
    assert_eq!(second.outcome, ServerOutcome::AlreadyPresent);
    assert!(second.backup_path.is_none(), "nothing changed, so nothing may be backed up");
    assert_eq!(fs::read(&path).unwrap(), after_first, "an unchanged run must not rewrite the file");
}

/// The upgrade case, and the reason this one replaces rather than refuses:
/// a 1.0 entry left in place would keep answering while the person believes
/// 2.0 is installed. Replacing is right; replacing SILENTLY is not, so the
/// old command has to come back in the report.
#[test]
fn an_older_registration_is_replaced_and_the_old_command_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "mcpServers": { "thor": { "command": "C:\\old\\thor.exe", "args": ["mcp"] } }
        }))
        .unwrap(),
    )
    .unwrap();

    let report = install_tool_server(&path, "thor", "C:\\thor2\\bin\\mcp.exe", &server_args("thor.db")).unwrap();
    assert_eq!(report.outcome, ServerOutcome::Replaced);
    assert_eq!(
        report.replaced.as_deref(),
        Some("C:\\old\\thor.exe"),
        "the report must name what it replaced, or the upgrade happened silently"
    );
    assert!(report.backup_path.is_some(), "replacing an entry must back the file up first");
}

/// The defect this guards against: an installer that writes its own
/// `mcpServers` object wholesale deletes every other tool the person had
/// registered, and they find out one at a time over the following days.
#[test]
fn registration_leaves_a_foreign_server_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "mcpServers": { "something-else": { "command": "other.exe", "args": ["run"] } },
            "unrelated": { "kept": true }
        }))
        .unwrap(),
    )
    .unwrap();

    install_tool_server(&path, "thor", "mcp.exe", &server_args("thor.db")).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["mcpServers"]["something-else"]["command"], json!("other.exe"));
    assert_eq!(written["mcpServers"]["something-else"]["args"][0], json!("run"));
    assert_eq!(written["unrelated"]["kept"], json!(true));
    assert_eq!(written["mcpServers"]["thor"]["command"], json!("mcp.exe"));
}

#[test]
fn registration_refuses_invalid_json_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    let original = "{ not json at all ,,,";
    fs::write(&path, original).unwrap();

    assert!(install_tool_server(&path, "thor", "mcp.exe", &server_args("thor.db")).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), original, "a refused run must leave the file exactly as it was");
}
