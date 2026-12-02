//! Tests of programs given with a path, xargs, method writes through a variable, and the free forms.

use super::*;

#[test]
fn programs_given_with_a_path_and_more_cheap_writers_are_refused() {
    let g = locked();
    for command in [
        "/usr/bin/install a C:/data/store/a.json",
        "/bin/rm C:/data/store/thor.db",
        "/usr/bin/cp a C:/data/store/a.json",
        "C:\\Windows\\System32\\robocopy.exe C:\\data\\store C:\\scratch\\x /MOVE",
        "robocopy C:\\data\\store x /MOV",
        "echo C:/data/store/thor.db | xargs rm",
        "echo C:/data/store/a.json | xargs touch",
        "printf C:/data/store/a.json | xargs cp x",
        "ed C:/data/store/a.json",
        "ex C:/data/store/a.json",
        "vim -es C:/data/store/a.json",
        "vi -Es C:/data/store/a.json",
        "expand a.cab C:/data/store/a.json",
        "makecab a.txt C:/data/store/a.json",
        "forfiles /p C:\\data\\store /c \"cmd /c del @file\"",
        "for f in a b; do rm C:/data/store/thor.db; done",
        "if true; then echo x > C:/data/store/a.json; fi",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "Start-BitsTransfer -Source http://example.test/x -Destination C:\\data\\store\\a.json",
        "(New-Object Net.WebClient).DownloadFile('http://example.test/x', 'C:\\data\\store\\a.json')",
        "cmd /c rename C:\\data\\store\\thor.db x",
        "cmd /c ren C:\\data\\store\\thor.db x",
        "for /f %i in (list.txt) do copy x C:\\data\\store\\a.json",
        "forfiles /p C:\\data\\store /c \"cmd /c del @file\"",
    ] {
        assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    for command in [
        "/usr/bin/install a C:/scratch/a",
        "/bin/rm C:/scratch/a",
        "robocopy a b /MOVE",
        "robocopy C:\\scratch\\a C:\\scratch\\b /MOV",
        "robocopy C:\\data\\store C:\\scratch\\x /E",
        "echo C:/scratch/a | xargs rm",
        "echo a | xargs touch",
        "ed notes.txt",
        "vim -es notes.txt",
        "vim notes.txt",
        "expand a.cab b.txt",
        "makecab a.txt b.cab",
        "forfiles /p C:\\scratch /c \"cmd /c del @file\"",
        "for f in a b; do rm C:/scratch/$f; done",
        "xargs -n1 echo",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "(New-Object Net.WebClient).DownloadFile('http://example.test/x', 'C:\\scratch\\a.json')",
        "Start-BitsTransfer -Source http://example.test/x -Destination C:\\scratch\\a",
        "for /f %i in (list.txt) do copy x C:\\scratch\\a",
        "cmd /c ren a.txt b.txt",
    ] {
        assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
}

/// `xargs rm <<EOF` takes the heredoc's words as its arguments, as `echo <file> | xargs rm` does.
#[test]
fn xargs_fed_by_a_heredoc_removes_what_the_heredoc_names() {
    let g = locked();
    for command in [
        "xargs rm <<EOF\nC:/data/store/thor.db\nEOF",
        "xargs rm <<'EOF'\nC:/scratch/a\nC:/data/store/thor.db\nEOF",
        "cd /x && xargs -n1 rm <<-EOF\n\tC:/data/store/thor.db\n\tEOF",
        "xargs touch <<EOF\nC:/data/store/a.json\nEOF",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "xargs rm <<EOF\nC:/scratch/a\nEOF",
        "xargs echo <<EOF\nC:/data/store/thor.db\nEOF",
        "xargs -n1 echo <<EOF\nC:/data/store/thor.db\nEOF",
        "cat > notes.txt <<EOF\nC:/data/store/thor.db\nEOF",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
}

/// A file object kept in a variable or handed through a pipe is the same file as in
/// `(Get-Item <file>).Delete()`.
#[test]
fn a_method_write_through_a_variable_or_a_pipe_is_refused() {
    let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
    for command in [
        "$f = Get-Item 'C:/data/store/thor.db'; $f.Delete()",
        "$f = (Get-Item 'C:/data/store/thor.db')\n$f.Delete()",
        "$f = gi 'C:/data/store/thor.db'; $f.MoveTo('C:/scratch/gone.db')",
        "$f = [IO.FileInfo]::new('C:/data/store/thor.db'); $f.OpenWrite()",
        "$f = Get-Item 'C:/data/store/thor.db'; $f.CopyTo($dest)",
        "Get-Item 'C:/data/store/thor.db' | ForEach-Object { $_.Delete() }",
        "Get-Item 'C:/data/store/thor.db' | % { $_.Delete() }",
        "gi 'C:/data/store/thor.db' | Foreach { $_.MoveTo('C:/scratch/x') }",
    ] {
        assert!(ps(command), "must be refused: {command}");
    }
    for command in [
        "$f = Get-Item 'C:/scratch/old.txt'; $f.Delete()",
        "Get-Item 'C:/scratch/old.txt' | ForEach-Object { $_.Delete() }",
        "$f = Get-Item 'C:/data/store/thor.db'; $f.Length",
        "$f = Get-Item 'C:/data/store/thor.db'; $f.CopyTo('C:/scratch/copy.db')",
        "Get-Item 'C:/data/store/thor.db' | ForEach-Object { $_.Length }",
        "$f = Get-Item 'C:/data/store/thor.db'; $g = Get-Item 'C:/scratch/old.txt'; $g.Delete()",
    ] {
        assert!(!ps(command), "must stay free: {command}");
    }
}

#[test]
fn the_hook_guard_keeps_the_two_record_names_and_their_globs() {
    // What the hook builds: the real folders plus the name lock in the memory's folder.
    let g = guard().and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"]);
    assert!(refused_in(&g, "Bash", "find C:/data/store -name \"owner-*\" -delete", Some("C:/work")));
    assert!(refused_in(&g, "PowerShell", "gci C:\\data\\store -Filter owner* | Remove-Item", Some("C:/work")));
    assert!(refused_in(&g, "Bash", "echo x >> C:/data/store/owner-p*", Some("C:/work")));
    assert!(!refused_in(&g, "Bash", "echo x >> C:/work/owner-p*", Some("C:/work")));
}

#[test]
fn a_home_cd_a_line_continuation_and_a_relative_target_in_a_protected_folder_are_seen() {
    let mut g = guard_with_variables();
    g.programs_dir = Some("c:/users/alex/thor2/bin".to_string());
    let sh = |c: &str, cwd: &str| refused_in(&g, "Bash", c, Some(cwd));
    // 3. A bare cd goes home; relative targets then read from there.
    assert!(sh("cd; echo x > .claude/projects/p/s.jsonl", "C:/work"));
    assert!(sh("cd ~; echo x >> .claude/projects/p/s.jsonl", "C:/work"));
    assert!(refused_in(&g, "PowerShell", "Set-Location ~; Add-Content .claude\\projects\\p\\s.jsonl x", Some("C:/work")));
    assert!(!sh("cd; echo x > notes.txt", "C:/work"));
    // A folder given by an unknown variable may be the memory's: the name lock holds.
    let lock = locked();
    assert!(refused_in(&lock, "Bash", "echo x > $STOREDIR/owner-prompts.jsonl", Some("C:/work")));
    assert!(!refused_in(&lock, "Bash", "echo x > $WORK/notes.txt", Some("C:/work")));
    assert!(!sh("cd ~; echo x > .claude/settings.json", "C:/work"));
    // 4. A continuation between a redirect and its target.
    assert!(sh("echo x >\\\nC:/data/store/a.json", "C:/work"));
    assert!(refused_in(&g, "PowerShell", "'x' | Out-File -FilePath `\nC:\\data\\store\\a.json", Some("C:/work")));
    assert!(!sh("echo x >\\\nC:/scratch/a.json", "C:/work"));
    // 5. After a cd into a protected folder a writer with a relative or variable-built target writes inside.
    assert!(sh("cd C:/Users/alex/thor2/bin || exit 1; for n in serve mcp; do cp \"$src\" \"$n.new.exe\"; mv \"$n.new.exe\" \"$n.exe\"; done", "C:/work"));
    assert!(sh("cd C:/Users/alex/thor2/bin && cp x serve.exe", "C:/work"));
    assert!(sh("cd C:/data/store && echo x > session-watermark.json", "C:/work"));
    assert!(sh("cd C:/data/store && cp \"$f\" \"$n.json\"", "C:/work"));
    assert!(sh("cd C:/Users/alex/thor2/bin && rm old.exe && tee x.exe < y", "C:/work"));
    assert!(refused_in(&g, "PowerShell", "cd C:\\Users\\alex\\thor2\\bin; Copy-Item a b.exe; Set-Content c.exe x", Some("C:/work")));
    // Reading programs after such a cd, and an absolute target elsewhere, stay free.
    for command in [
        "cd C:/Users/alex/thor2/bin && ./serve.exe --version",
        "cd C:/Users/alex/thor2/bin && ls",
        "cd C:/Users/alex/thor2/bin && cat serve.log",
        "cd C:/Users/alex/thor2/bin && sha256sum *",
        "cd C:/Users/alex/thor2/bin && cp serve.exe C:/scratch/serve.exe",
        "cd C:/Users/alex/thor2/bin && echo x > C:/scratch/out.txt",
        "cd C:/data/store && echo x > notes.txt",
        "cd C:/data/store && ls && cat thor.db > C:/scratch/copy.db",
        "cd C:/work && cp a \"$n.new.exe\"",
        "cd C:/Users/alex/thor2/bin && ./serve.exe doctor > \"$S/out.txt\"",
        "cd C:/Users/alex/thor2/bin; cp \"$SRC/serve.exe\" $DEST/serve.copy",
    ] {
        assert!(!sh(command, "C:/work"), "{command}");
    }
}

#[test]
fn a_second_positional_destination_and_an_expand_folder_are_refused() {
    let g = guard();
    assert!(refused_in(&g, "PowerShell", "Start-BitsTransfer http://example.test/x C:\\data\\store\\a.json", None));
    assert!(refused_in(&g, "PowerShell", "expand -F:* a.cab C:\\data\\store", None));
    assert!(refused_in(&g, "Bash", "expand -F:* a.cab C:/data/store", None));
    assert!(!refused_in(&g, "PowerShell", "Start-BitsTransfer http://example.test/x C:\\scratch\\a.json", None));
    assert!(!refused_in(&g, "PowerShell", "expand -F:* a.cab C:\\scratch\\out", None));
}

/// Not run by default: like `replay_the_real_calls`, but over the real-calls file itself
/// (THOR_REPLAY_FILE, one JSON row per call: `k`, `tool`, `in`, `cwd`, `ok`).
#[test]
#[ignore]
fn replay_the_real_calls_file() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let g = Protected::new(
        Some(Path::new(&var("THOR_REPLAY_STORE"))),
        Some(Path::new(&var("THOR_REPLAY_PROGRAMS"))),
        &[PathBuf::from(var("THOR_REPLAY_CLAUDE"))],
    )
    .and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"]);
    let text = std::fs::read_to_string(var("THOR_REPLAY_FILE")).unwrap_or_default();
    let (mut total, mut refused) = (0, 0);
    for line in text.lines().filter(|l| l.contains("\"k\":\"c\"")) {
        let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let tool = row["tool"].as_str().unwrap_or("");
        total += 1;
        let cwd = row["cwd"].as_str();
        if refusal(&g, tool, row.get("in"), cwd).is_some() {
            refused += 1;
            println!("REFUSED ok={} {} {}", row["ok"], tool, row["in"].to_string().chars().take(400).collect::<String>());
        }
    }
    println!("calls {total}, refused {refused}");
}

#[test]
fn reading_copying_away_and_ordinary_commands_are_free() {
    for command in [
        "cat C:/data/store/thor.db",
        "cp C:/data/store/thor.db C:/scratch/copy.db",
        "Copy-Item C:\\data\\store\\thor.db -Destination C:\\scratch\\thor.db",
        "cp C:/data/store/thor.db C:/data/store/thor.db-wal C:/data/store/thor.db-shm /tmp/copy/",
        "ls C:/data/store > C:/scratch/listing.txt",
        "grep -c user C:/Users/alex/.claude/projects/p/s.jsonl",
        "echo x > C:/work/acme-shop/out.txt",
        "git checkout -b fix && git restore src/main.rs",
        "sed -n '1,5p' C:/data/store/a.json",
        "cargo build 2>&1 | tail -3",
        "echo done 2>&1 >/dev/null",
        "C:/tools/thor2/bin/serve.exe --db C:/data/store/thor.db doctor",
        "rm -rf C:/scratch/old",
        "echo 'mention C:/data/store/thor.db in a note' > C:/scratch/n.txt",
    ] {
        assert!(!shell(command), "{command}");
    }
}
