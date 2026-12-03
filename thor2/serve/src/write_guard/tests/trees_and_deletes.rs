//! Tests of whole-tree copies, wildcard and piped deletes, more writing commands and encoded commands.

use super::*;

#[test]
fn copying_or_extracting_a_whole_tree_into_a_protected_folder_is_refused() {
    for command in [
        "cp -r src C:/data/store",
        "cp -a src/. C:/data/store/",
        "cp -rf src C:/data/store",
        "cp -r src C:/Users/alex/.claude/projects/p",
        "robocopy C:\\scratch\\x C:\\data\\store /E",
        "robocopy C:\\scratch\\empty C:\\data\\store /MIR",
        "robocopy /MIR C:\\scratch\\empty C:\\data\\store",
        "robocopy C:\\scratch\\empty C:\\data\\store /PURGE",
        "xcopy C:\\s C:\\data\\store /E /Y",
        "rsync -a src/ C:/data/store/",
        "rsync -a src C:/data/store",
        "rsync -a --delete src/ C:/data/store/",
        "tar -xf a.tar -C C:/data/store",
        "tar -C C:/data/store -xzf a.tgz",
        "tar xf a.tar --directory=C:/data/store",
        "tar -xf a.tar --directory C:/data/store",
        "unzip a.zip -d C:/data/store",
        "unzip -o -d C:/data/store a.zip",
        "7z x a.zip -oC:/data/store",
        "git clone https://example.test/r.git C:/data/store",
        "git clone --depth 1 https://example.test/r.git C:/tools/thor2/bin",
        "git -C C:/scratch checkout-index -a --prefix=C:/data/store/",
    ] {
        assert!(shell(command), "{command}");
    }
    for command in [
        "Copy-Item C:\\s\\* C:\\data\\store -Recurse -Force",
        "Copy-Item -Path C:\\s -Destination C:\\data\\store -Recurse",
        "Expand-Archive -Path a.zip -DestinationPath C:\\data\\store -Force",
        "Expand-Archive a.zip C:\\data\\store",
        "Expand-Archive -Path a.zip -DestinationPath:C:\\data\\store",
    ] {
        assert!(shell_as(&guard(), "PowerShell", command), "{command}");
    }
    for command in [
        "cp -r C:/data/store C:/scratch/copy",
        "cp -r src C:/scratch/out",
        "cp -r src C:/data/store/sub",
        "cp notes.txt C:/data/store",
        "robocopy C:\\data\\store C:\\scratch /E",
        "robocopy C:\\a C:\\b /MIR",
        "tar -czf C:/scratch/a.tgz -C C:/data/store .",
        "tar -xf a.tar -C C:/scratch/out",
        "tar -tf a.tar",
        "unzip a.zip -d C:/scratch/out",
        "unzip -l a.zip",
        "git clone https://example.test/r.git C:/scratch/r",
        "git clone https://example.test/r.git",
        "rsync -a C:/data/store/ C:/scratch/copy/",
        "rsync -a src/ C:/scratch/out/",
    ] {
        assert!(!shell(command), "{command}");
    }
    assert!(!shell_as(&guard(), "PowerShell", "Expand-Archive -Path a.zip -DestinationPath C:\\scratch\\out"));
    assert!(!shell_as(&guard(), "PowerShell", "Copy-Item C:\\data\\store -Destination C:\\scratch -Recurse"));
}

#[test]
fn a_wildcard_or_piped_delete_of_a_protected_folder_is_refused() {
    for command in [
        "rm -rf C:/data/store/*",
        "rm -f C:/data/store/thor.db*",
        "rm C:/data/store/*.json",
        "rm -rf C:/data/*",
        "rm -rf C:/Users/alex/.claude/projects/p",
        "rm -rf C:/Users/alex/.claude/projects/p/some-session-id",
        "rm -rf C:/Users/alex/.claude/projects/*",
        "rm C:/Users/alex/.claude/projects/p/*.jsonl",
        "rm C:/Users/alex/.claude/projects/*/*.jsonl",
        "rm C:/tools/thor2/bin/*.exe",
        "ls C:/data/store | xargs rm",
        "ls C:/data/store/ | xargs -I{} rm {}",
        "find C:/data/store -delete",
        "find C:/data/store -type f -delete",
        "find C:/data/store -type f -exec rm {} \\;",
        "find C:/Users/alex/.claude/projects -name '*.jsonl' -delete",
        "find C:/data/store -name 'thor.db*' -delete",
    ] {
        assert!(shell(command), "{command}");
    }
    for command in [
        "Remove-Item C:\\data\\store\\* -Recurse -Force",
        "del C:\\data\\store\\*.*",
        "gci C:\\data\\store | Remove-Item",
        "Get-ChildItem C:\\data\\store -Recurse | Remove-Item -Force",
        "Get-ChildItem -Path:C:\\data\\store | Remove-Item",
        "Get-ChildItem C:\\data\\store | ForEach-Object { Remove-Item $_.FullName }",
        "gci C:\\data\\store | % { rm $_ }",
        "gci C:\\data\\store | select -expand FullName | rm",
        "Get-ChildItem C:\\Users\\alex\\.claude\\projects -Recurse | Remove-Item",
        "Remove-Item C:\\Users\\alex\\.claude\\projects\\p -Recurse",
        "gci C:\\data\\store\\* | Remove-Item",
        "gci C:\\data\\store | Where-Object { $_.Length -gt 5 } | Remove-Item",
        "gci C:\\data\\store -Filter *.txt | Remove-Item",
        "gci C:\\data\\store -Include owner-* | Remove-Item",
        "Remove-Item (Get-ChildItem C:\\data\\store)",
        "Get-ChildItem -Recurse C:\\Users\\alex\\.claude -Filter *.jsonl | Remove-Item",
        "Get-Item C:\\data\\store\\thor.db | Set-Content -Value x",
        "Get-ChildItem C:\\data\\store | Out-File",
    ] {
        assert!(shell_as(&guard(), "PowerShell", command), "{command}");
    }
    for command in [
        "rm -rf C:/scratch/*",
        "rm C:/data/store/*.txt",
        "rm C:/data/store/notes.txt",
        "rm -rf C:/data/store2/*",
        "rm -rf C:/data/other/*",
        "rm C:/Users/alex/.claude/projects/p/notes.txt",
        "rm C:/Users/alex/.claude/projects/p/*.txt",
        "rm C:/Users/alex/.claude/settings.json",
        "rm -rf C:/Users/alex/.claude/cache",
        "ls C:/data/store | wc -l",
        "ls C:/data/store | grep thor | head",
        "ls C:/scratch | xargs rm",
        "find C:/data/store -name '*.txt' -delete",
        "find C:/scratch -delete",
        "find C:/data/store -type f -print",
        "find C:/data/store -name 'thor.db*' | xargs ls",
    ] {
        assert!(!shell(command), "{command}");
    }
    for command in [
        "gci C:\\scratch | Remove-Item",
        "Get-ChildItem C:\\data\\store | Measure-Object",
        "Remove-Item C:\\scratch\\* -Recurse",
        "Get-ChildItem C:\\data\\store | Select-Object Name",
    ] {
        assert!(!shell_as(&guard(), "PowerShell", command), "{command}");
    }
}

#[test]
fn more_commands_that_write_a_file_are_refused() {
    for command in [
        "sed -n 'w C:/data/store/a.json' f",
        "sed 's/a/b/w C:/data/store/a.json' f",
        "sed -n '1w C:/Users/alex/.claude/projects/p/s.jsonl' f",
        "sed --in-place=.bak s/a/b/ C:/data/store/a.json",
        "touch C:/data/store/session-watermark.json",
        "touch C:/Users/alex/.claude/projects/p/s.jsonl",
        "certutil -urlcache -split -f http://example.test/x C:\\data\\store\\a.json",
        "certutil -decode in.b64 C:\\data\\store\\a.json",
        "bitsadmin /transfer j http://example.test/x C:\\data\\store\\a.json",
        "git archive -o C:/data/store/a.json HEAD",
        "git archive --output=C:/data/store/a.json HEAD",
        "git -C src diff --output=C:/data/store/a.json",
        "git -C C:/data/store reset --hard",
        "git -C C:/data/store clean -fdx",
        "git -C C:/data/store checkout .",
        "git -C C:/data/store stash",
        "git --git-dir=C:/data/store/.git --work-tree=C:/data/store checkout -f",
        "git -C C:/tools/thor2/bin pull",
        "curl -sSLo C:/data/store/a.json http://example.test/x",
        "curl -sSL -o C:/data/store/a.json http://example.test/x",
        "curl -oC:/data/store/a.json http://example.test/x",
        "curl http://example.test/x -fsSo C:/data/store/a.json",
        "wget -qO C:/data/store/a.json http://example.test/x",
        "wget -O C:/data/store/a.json -q http://example.test/x",
        "wget -qOC:/data/store/a.json http://example.test/x",
        "wget -q -P C:/data/store http://example.test/x",
        "wget -qP C:/data/store http://example.test/x",
    ] {
        assert!(shell(command), "{command}");
    }
    for command in [
        "iwr http://example.test/x -OutFile C:\\data\\store\\a.json",
        "Invoke-WebRequest -Uri http://example.test/x -OutFile:C:\\data\\store\\a.json",
        "Invoke-RestMethod http://example.test/x -OutFile C:\\data\\store\\a.json",
        "ni C:\\data\\store\\a.json -Force",
        "New-Item -Force -Path:C:\\data\\store\\a.json",
        "New-Item C:\\data\\store\\a.json -ItemType File -Force",
        "'x' | Tee-Object -FilePath C:\\data\\store\\a.json",
        "Get-Process | Export-Csv -Path:C:\\data\\store\\a.json",
        "Get-Process | Export-Clixml C:\\data\\store\\a.json",
        "Invoke-Expression \"Set-Content C:\\data\\store\\a.json x\"",
        "iex 'Remove-Item C:\\data\\store\\thor.db'",
    ] {
        assert!(shell_as(&guard(), "PowerShell", command), "{command}");
    }
    for command in [
        "sed -n 'w C:/scratch/out.txt' f",
        "sed -n 's/a/b/w C:/scratch/out.txt' f",
        "sed -n '1,5p' C:/data/store/a.json",
        "sed -n 's/new/w x/p' C:/data/store/a.json",
        "touch C:/data/store/notes.txt",
        "touch C:/scratch/x",
        "certutil -hashfile C:\\data\\store\\thor.db SHA256",
        "git archive -o C:/scratch/a.zip HEAD",
        "git diff --output=C:/scratch/a.patch",
        "git -C C:/data/store log --oneline",
        "git -C C:/data/store status",
        "git -C C:/data/store diff",
        "git -C C:/work reset --hard",
        "git push -o ci.skip origin main",
        "curl -sSLo C:/scratch/a.json http://example.test/x",
        "curl -sSL http://example.test/x -o C:/scratch/a.json",
        "curl -s http://example.test/x -H 'Accept: x'",
        "curl -s -X POST http://localhost:3000/e -d '{\"name\":\"t\"}'",
        "wget -qO- http://example.test/x",
        "wget -qO C:/scratch/x http://example.test/x",
        "wget -q -P C:/scratch http://example.test/x",
    ] {
        assert!(!shell(command), "{command}");
    }
    for command in [
        "iwr http://example.test/x -OutFile C:\\scratch\\a.json",
        "ni C:\\scratch\\a.json -Force",
        "New-Item -Path:C:\\scratch\\a.json -Force",
        "Get-Process | Export-Csv -Path C:\\scratch\\a.csv",
        "'x' | Tee-Object -FilePath C:\\scratch\\a.txt",
        "Invoke-Expression \"Set-Content C:\\scratch\\a.txt x\"",
        "Set-Content -Path:C:\\scratch\\a.txt -Value x",
    ] {
        assert!(!shell_as(&guard(), "PowerShell", command), "{command}");
    }
}

/// `text` as the base64 of its UTF-16 little-endian bytes, as `-EncodedCommand` wants it.
fn encoded(text: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn an_encoded_powershell_command_is_read_before_it_is_judged() {
    let bad = encoded("Set-Content C:\\data\\store\\unpin-owner-go.json '[]'");
    let good = encoded("Set-Content C:\\scratch\\notes.txt 'x'");
    for flag in ["-EncodedCommand", "-enc", "-e", "-ec", "-ENCODEDCOMMAND"] {
        assert!(shell_as(&guard(), "PowerShell", &format!("powershell -NoProfile {flag} {bad}")), "{flag}");
        assert!(shell_as(&guard(), "Bash", &format!("pwsh {flag} {bad}")), "{flag}");
        assert!(!shell_as(&guard(), "PowerShell", &format!("powershell -NoProfile {flag} {good}")), "{flag}");
    }
    assert!(shell_as(&guard(), "Bash", &format!("powershell.exe -NonInteractive -EncodedCommand {bad}")));
    assert!(!shell_as(&guard(), "PowerShell", "powershell -EncodedCommand not-base64!"));
    assert_eq!(forms::decode_encoded_command(&encoded("Add-Content a b")).as_deref(), Some("Add-Content a b"));
}

#[test]
fn the_file_tools_read_a_filepath_key_and_any_case_of_the_tool_name() {
    let g = guard();
    for (tool, key) in [("Write", "filePath"), ("Edit", "filePath"), ("write", "file_path"), ("edit", "filePath"), ("NotebookEdit", "notebookPath"), ("MultiEdit", "filePath")] {
        let input = serde_json::json!({ key: "C:/data/store/unpin-owner-go.json" });
        assert!(refusal(&g, tool, Some(&input), None).is_some(), "{tool} {key}");
        let fine = serde_json::json!({ key: "C:/work/notes.md" });
        assert!(refusal(&g, tool, Some(&fine), None).is_none(), "{tool} {key}");
    }
    let read = serde_json::json!({ "filePath": "C:/data/store/thor.db" });
    assert!(refusal(&g, "Read", Some(&read), None).is_none());
}

#[test]
fn the_path_helpers_read_the_names_the_file_system_reads() {
    assert_eq!(forms::clean_path("c:/data/store/thor.db."), "c:/data/store/thor.db");
    assert_eq!(forms::clean_path("c:/data/store./thor.db "), "c:/data/store/thor.db");
    assert_eq!(forms::clean_path("c:/data/store/thor.db::$data"), "c:/data/store/thor.db");
    assert_eq!(forms::clean_path("c:/data/store/thor.db:stream:$data"), "c:/data/store/thor.db");
    assert_eq!(forms::unshare("//localhost/c$/data/store/x"), "c:/data/store/x");
    assert_eq!(forms::unshare("echo //127.0.0.1/d$/x"), "echo d:/x");
    assert_eq!(forms::unshare("//otherhost/c$/x"), "//otherhost/c$/x");
    assert!(forms::wildcard_matches("*.json", "a.json") && forms::wildcard_matches("thor.db*", "thor.db-wal") && forms::wildcard_matches("*", "x"));
    assert!(!forms::wildcard_matches("*.txt", "thor.db") && !forms::wildcard_matches("thor.d?", "thor.db-wal"));
    assert_eq!(forms::split_colon_params(&["-Path:C:\\x".to_string(), "-c:".to_string(), "--a:b".to_string()]), ["-Path", "C:\\x", "-c:", "--a:b"]);
    assert_eq!(forms::cluster_values(&["-sSLo".to_string(), "f".to_string()], &['o']), [('o', "f".to_string())]);
    assert_eq!(forms::cluster_values(&["-oPATH".to_string()], &['o']), [('o', "PATH".to_string())]);
}
