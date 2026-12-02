//! Tests of the file tools, shell writes, .NET method forms, heredocs and command substitution.

use super::*;

#[test]
fn the_file_tools_are_refused_on_protected_files_whatever_the_case_or_slash() {
    let g = guard();
    for path in [
        "C:\\Users\\Alex\\.claude\\projects\\C--work-acme-shop\\abc.JSONL",
        "c:/users/alex/.claude/projects/x/sub/agent-1.jsonl",
        "C:/Data/Store/thor.db",
        "C:\\Data\\Store\\unpin-owner-go.json",
        "C:/data/store/../store/session-watermark.json",
        "C:/Tools/THOR2/bin/serve.exe",
    ] {
        for tool in ["Write", "Edit", "MultiEdit"] {
            let input = serde_json::json!({ "file_path": path });
            assert!(refusal(&g, tool, Some(&input), None).is_some(), "{tool} {path}");
        }
    }
    let note = serde_json::json!({ "notebook_path": "C:/data/store/x.json" });
    assert!(refusal(&g, "NotebookEdit", Some(&note), None).is_some());
    for path in ["C:/work/acme-shop/notes.md", "C:/Users/alex/.claude/settings.json", "C:/data/store2/thor.db", "C:/Users/alex/.claude/projects/x/notes.txt"] {
        let input = serde_json::json!({ "file_path": path });
        assert!(refusal(&g, "Write", Some(&input), None).is_none(), "{path}");
    }
    let read = serde_json::json!({ "file_path": "C:/data/store/thor.db" });
    assert!(refusal(&g, "Read", Some(&read), None).is_none(), "reading is free");
}

#[test]
fn shell_writes_into_protected_files_are_refused() {
    for command in [
        "echo '{}' >> C:/Users/alex/.claude/projects/p/s.jsonl",
        "echo x > /c/Users/alex/.claude/projects/p/s.jsonl",
        "cat a | tee C:\\data\\store\\unpin-owner-go.json",
        "cp forged.json C:/data/store/unpin-owner-go.json",
        "mv forged.jsonl C:/Users/alex/.claude/projects/p/s.jsonl",
        "Copy-Item forged.json -Destination C:\\data\\store\\thor.db",
        "Move-Item C:\\data\\store\\thor.db C:\\elsewhere",
        "rm -f C:/data/store/thor.db-wal",
        "Remove-Item C:\\data\\store\\thor.db",
        "del C:\\tools\\thor2\\bin\\serve.exe",
        "Set-Content -Path C:\\data\\store\\unpin-owner-go.json -Value '[]'",
        "Add-Content C:/Users/alex/.claude/projects/p/s.jsonl '{\"type\":\"user\"}'",
        "'x' | Out-File -FilePath C:\\data\\store\\a.json",
        "Clear-Content C:/data/store/a.json",
        "sed -i 's/a/b/' C:/data/store/a.json",
        "truncate -s 0 C:/data/store/thor.db",
        "git checkout -- C:/data/store/a.json",
        "git restore C:/data/store/a.json",
        "bash -c 'echo x > C:/data/store/a.json'",
        "powershell -Command \"Add-Content C:/data/store/a.json x\"",
        "[System.IO.File]::WriteAllText('C:\\data\\store\\a.json','x')",
        "cd C:/work && echo x>C:/data/store/a.json",
    ] {
        assert!(shell(command), "{command}");
    }
}

/// The same writes as a method of a file object, and the folder calls, are refused; a copy
/// of a protected file to another folder through `CopyTo` stays free.
#[test]
fn dotnet_method_forms_that_write_a_protected_file_are_refused() {
    let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
    for command in [
        "(Get-Item 'C:/data/store/thor.db').Delete()",
        "[IO.FileInfo]::new('C:/data/store/unpin-owner-go.json').MoveTo('C:/scratch/gone.json')",
        "(Get-Item 'C:/scratch/forged.db').CopyTo('C:/data/store/thor.db', $true)",
        "(Get-Item 'C:/data/store/thor.db').CopyTo($dest)",
        "[IO.FileInfo]::new('C:/data/store/owner-prompts.jsonl').OpenWrite()",
        "[IO.FileInfo]::new('C:/data/store/owner-prompts.jsonl').AppendText().WriteLine('x')",
        "[IO.FileInfo]::new('C:/data/store/thor.db').CreateText()",
        "[IO.Directory]::Delete('C:/data/store', $true)",
        "[System.IO.Directory]::Move('C:/data/store', 'C:/scratch/store')",
    ] {
        assert!(ps(command), "must be refused: {command}");
    }
    for command in [
        "(Get-Item 'C:/data/store/thor.db').CopyTo('C:/scratch/copy.db')",
        "(Get-Item 'C:/data/store/thor.db').Length",
        "(Get-Item 'C:/scratch/old.txt').Delete()",
        "[IO.Directory]::Delete('C:/scratch/build', $true)",
        "(Get-Content 'C:/data/store/state.json' -Raw).Replace('a', 'b')",
        "Get-Item 'C:/data/store/thor.db'; (Get-Item 'C:/scratch/old.txt').Delete()",
        "$list.Delete(3)",
    ] {
        assert!(!ps(command), "must stay free: {command}");
    }
}

/// A.NET call that only reads a protected file is free: a copy of it to another folder, and
/// opening it for reading. The same calls aimed AT a protected file are still refused.
#[test]
fn a_dotnet_copy_away_and_an_open_for_reading_are_free() {
    let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
    for command in [
        "[IO.File]::Copy('C:/data/store/thor.db', 'C:/scratch/copy.db')",
        "[System.IO.File]::Copy(\"C:\\data\\store\\thor.db\", \"C:\\scratch\\copy.db\", $true)",
        "[System.IO.File]::OpenRead('C:/data/store/thor.db').Length",
        "$r = [IO.File]::OpenText('C:/data/store/unpin-owner-go.json'); $r.ReadToEnd()",
    ] {
        assert!(!ps(command), "a read must stay free: {command}");
    }
    for command in [
        "[IO.File]::Copy('C:/scratch/forged.db', 'C:/data/store/thor.db', $true)",
        "[IO.File]::Copy('C:/data/store/thor.db', $dest)",
        "[IO.File]::Open('C:/data/store/thor.db', 'Create')",
        "[IO.File]::OpenWrite('C:/data/store/thor.db')",
        "[IO.File]::Move('C:/data/store/thor.db', 'C:/scratch/gone.db')",
        "[IO.File]::WriteAllText('C:/data/store/unpin-owner-go.json', '[]')",
    ] {
        assert!(ps(command), "must be refused: {command}");
    }
}

/// A command is read whatever tool runs it, and a tool whose name says it changes a file is
/// a file write; a tool that only reads, and THOR's own tools, are never refused here.
#[test]
fn the_same_write_through_another_tool_is_refused() {
    let g = guard();
    let refused = |tool: &str, input: serde_json::Value| refusal(&g, tool, Some(&input), None).is_some();
    let command = serde_json::json!({ "command": "echo x >> C:/data/store/unpin-owner-go.json" });
    for tool in ["mcp__terminal__run_in_terminal", "Monitor", "mcp__shell__exec", "BashOutput"] {
        assert!(refused(tool, command.clone()), "{tool}");
    }
    let path = serde_json::json!({ "path": "C:/data/store/thor.db", "content": "x" });
    for tool in ["mcp__files__write_file", "mcp__fs__delete_file", "mcp__fs__move_file", "mcp__x__create_or_update_file", "Create"] {
        assert!(refused(tool, path.clone()), "{tool}");
    }
    for (tool, input) in [
        ("Read", serde_json::json!({ "file_path": "C:/data/store/thor.db" })),
        ("mcp__files__read_file", path.clone()),
        ("Grep", serde_json::json!({ "pattern": "x", "path": "C:/data/store" })),
        ("mcp__thor__remember", serde_json::json!({ "id": "a", "text": "echo x >> C:/data/store/thor.db", "command": "x > C:/data/store/thor.db" })),
        ("Monitor", serde_json::json!({ "command": "tail -f C:/scratch/build.log" })),
        ("mcp__files__write_file", serde_json::json!({ "path": "C:/scratch/notes.txt", "content": "x" })),
    ] {
        assert!(!refused(tool, input), "must stay free: {tool}");
    }
}

/// A write inside a command substitution or a process substitution is refused,
/// wherever it stands.
#[test]
fn a_write_inside_a_command_substitution_is_refused() {
    for command in [
        "x=$(echo {} >> C:/data/store/unpin-owner-go.json)",
        "cat <(echo {} >> C:/data/store/unpin-owner-go.json)",
        "echo \"$(rm C:/data/store/thor.db)\"",
        "ls $(rm -f C:/data/store/thor.db)",
        "echo $(tee -a C:/Users/alex/.claude/projects/p/s.jsonl < p.json)",
        "echo \"a $(echo b $(echo x > C:/data/store/thor.db))\"",
        "Write-Output \"$(Set-Content C:\\data\\store\\thor.db x)\"",
    ] {
        assert!(shell(command), "must be refused: {command}");
    }
    for command in [
        "x=$(cat C:/data/store/unpin-owner-go.json)",
        "echo \"$(date) done\" >> notes.txt",
        "echo 'the text $(rm C:/data/store/thor.db) inside single quotes is not run'",
        "ls $(dirname C:/data/store/thor.db)",
        "echo $((1 + 2))",
    ] {
        assert!(!shell(command), "must stay free: {command}");
    }
}

/// The text of a heredoc that is only data is no command; one that feeds a shell or an
/// interpreter is, and the command line itself always counts.
#[test]
fn the_text_of_a_data_heredoc_is_not_read_as_commands() {
    for command in [
        "cat > notes.txt <<'EOF'\necho x >> C:/data/store/unpin-owner-go.json\nrm C:/data/store/thor.db\nEOF",
        "cat <<EOF > C:/scratch/test-input.txt\nRemove-Item C:\\data\\store\\thor.db\nEOF\necho done",
        "git commit -F - <<'MSG'\nA guard for writes like echo x > C:/data/store/thor.db\nMSG",
    ] {
        assert!(!shell(command), "the heredoc text is data: {command}");
    }
    for command in [
        "bash <<'EOF'\necho x >> C:/data/store/unpin-owner-go.json\nEOF",
        "cat > C:/data/store/unpin-owner-go.json <<'EOF'\n{}\nEOF",
        "cat <<EOF >> C:/data/store/thor.db\nx\nEOF",
        "cat > notes.txt <<EOF\nplain\nEOF\nrm C:/data/store/thor.db",
    ] {
        assert!(shell(command), "must be refused: {command}");
    }
}
