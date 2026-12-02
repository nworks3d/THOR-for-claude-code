//! Tests of globs, script blocks, perl, awk and sed forms, output flags and deletes.

use super::*;

#[test]
fn a_glob_that_could_match_a_protected_file_is_refused_as_a_write_target() {
    let g = locked();
    for command in [
        "printf x >> C:/data/store/owner-p*",
        "echo x > C:/data/store/owner-prompts.json?",
        "echo x >> C:/data/store/unpin-owner-g*",
        "echo x >> C:/Users/alex/.claude/proj*/p/abc.js*",
        "echo x > C:/data/store/thor.d[a-c]",
        "echo x > C:/data/s*/thor.db",
        "cd C:/data/store && echo x >> owner-p*",
        "printf x | tee -a C:/data/store/owner-p*",
        "cp x C:/data/store/owner-p*",
        "rm C:/data/store/owner-p*",
        "find C:/data/store -name \"owner-*\" -delete",
        "echo x > C:/data/store/owner-{p,q}*",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "Set-Content C:\\data\\store\\owner-p* x",
        "Add-Content C:\\data\\store\\unpin-owner-g* x",
        "del C:\\data\\store\\*owner*",
        "gci C:\\data\\store -Filter owner* | Remove-Item",
    ] {
        assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    for command in [
        "echo x > C:/data/store/notes*",
        "echo x > C:/data/store/n*.log",
        "echo x > C:/scratch/owner-p*",
        "rm C:/data/store/*.txt",
        "find C:/data/store -name \"notes-*\" -delete",
        "echo x > C:/Users/alex/.claude/proj*/p/x.txt",
        "ls C:/data/store/owner-p*",
        "cat C:/data/store/thor.d* > C:/scratch/all",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    assert!(!refused_in(&g, "PowerShell", "gci C:\\scratch -Filter notes* | Remove-Item", Some("C:/work")));
}

#[test]
fn a_powershell_scriptblock_and_an_add_type_text_are_read_as_commands() {
    let g = locked();
    for command in [
        "& { Add-Content C:\\data\\store\\owner-prompts.jsonl x }",
        "Start-Job { Set-Content C:\\data\\store\\thor.db x }",
        "1 | ForEach-Object { Add-Content C:\\data\\store\\unpin-owner-go.json x }",
        "Invoke-Command { Remove-Item C:\\data\\store\\thor.db }",
        "Invoke-Command -ScriptBlock { if ($true) { Add-Content C:\\data\\store\\thor.db x } }",
        "Add-Type -TypeDefinition 'public class A { public static void W() { System.IO.File.WriteAllText(@\"C:\\data\\store\\thor.db\",\"x\"); } }'",
        "Add-Type -TypeDefinition @\"\npublic class A { public static void W() { System.IO.File.AppendAllText(@\"C:\\data\\store\\thor.db\", \"x\"); } }\n\"@",
        "Add-Type -TypeDefinition 'public class A { public static void W() { new System.IO.StreamWriter(@\"C:\\data\\store\\thor.db\").Write(1); } }'",
    ] {
        assert!(refused_in(&g, "PowerShell", command, None), "{command}");
    }
    assert!(refused_in(&g, "Bash", "{ echo x > C:/data/store/thor.db; }", None));
    for command in [
        "& { Get-Content C:\\data\\store\\thor.db }",
        "& { Add-Content C:\\scratch\\a.txt x }",
        "1 | ForEach-Object { $_ * 2 }",
        "Get-Process | ForEach-Object { $_.Name } | Out-File C:\\scratch\\p.txt",
        "Add-Type -TypeDefinition 'public class B { public static void W() { System.IO.File.WriteAllText(@\"C:\\scratch\\x.txt\",\"x\"); } }'",
        "Add-Type -AssemblyName System.Windows.Forms",
        "$h = @{ a = 1; b = 2 }; $h.a",
    ] {
        assert!(!refused_in(&g, "PowerShell", command, None), "{command}");
    }
    for command in ["echo {a,b}", "echo ${HOME}/x", "{ echo hi; } > C:/scratch/x", "cp a.txt{,.bak}"] {
        assert!(!refused_in(&g, "Bash", command, None), "{command}");
    }
}

#[test]
fn perl_awk_sed_redirect_and_pipe_forms_that_write_are_refused() {
    let g = locked();
    for command in [
        "perl -e 'open(F,\">C:/data/store/a.json\")'",
        "perl -e 'open(F, \">>C:/data/store/a.json\"); print F 1'",
        "perl -e 'unlink \"C:/data/store/a.json\"'",
        "perl -e 'open F, \">C:/data/store/a.json\"'",
        "sed -ni 's/a/b/p' C:/data/store/a.json",
        "sed -i.bak s/a/b/ C:/data/store/a.json",
        "awk -i inplace '{print}' C:/data/store/a.json",
        "gawk -i inplace '{print}' C:/data/store/a.json",
        "awk '{print > FILENAME}' C:/data/store/a.json",
        "awk 'BEGIN{print \"x\" | \"tee C:/data/store/a.json\"}'",
        "echo x >&C:/data/store/a.json",
        "ls nonexist >& C:/data/store/a.json",
        "(cd C:/data/store && echo x > thor.db)",
        "(cd C:/data/store; echo x > owner-prompts.jsonl)",
        "printf 'echo x > C:/data/store/a.json' | sh",
        "echo 'rm C:/data/store/thor.db' | bash",
        "printf 'echo x > C:/data/store/a.json\\n' | sh",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "iwr http://example.test/x -o C:\\data\\store\\a.json",
        "iwr http://example.test/x -Out C:\\data\\store\\a.json",
        "iwr http://example.test/x -outf C:\\data\\store\\a.json",
        "Write-Output 'Remove-Item C:\\data\\store\\thor.db' | iex",
        "'Set-Content C:\\data\\store\\a.json x' | powershell",
    ] {
        assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    for command in [
        "echo x 2>&1",
        "echo x >&2",
        "ls nonexist >& C:/scratch/o",
        "ls nonexist 2>&1 | head",
        "(cd C:/scratch && echo x > a.txt)",
        "(cd C:/data/store && ls)",
        "printf 'echo hi' | sh",
        "echo x | sh",
        "printf 'echo x > C:/scratch/a.json' | sh",
        "perl -e 'open(F,\">C:/scratch/o.txt\")'",
        "perl -e 'unlink \"C:/scratch/o.txt\"'",
        "sed -ni 's/a/b/p' C:/scratch/x",
        "awk '{print > \"C:/scratch/o\"}' f",
        "awk '{print > FILENAME}' C:/scratch/x",
        "awk 'BEGIN{print \"x\" | \"tee C:/scratch/o\"}'",
        "echo \"(a)\" > C:/scratch/x",
        "echo $(date) > C:/scratch/x",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    assert!(!refused_in(&g, "PowerShell", "iwr http://example.test/x -o C:\\scratch\\a.json", None));
    assert!(!refused_in(&g, "PowerShell", "Write-Output 'Get-Date' | iex", None));
    assert!(!refused_in(&g, "PowerShell", "Get-Item (Join-Path C:\\scratch a) | Out-Null", None));
}

#[test]
fn plain_output_flags_and_write_commands_are_refused_on_a_protected_path() {
    let g = locked();
    for command in [
        "cp -T a C:/data/store/a.json",
        "install a C:/data/store/a.json",
        "echo x | sponge C:/data/store/a.json",
        "busybox tee C:/data/store/a.json",
        "busybox cp a C:/data/store/a.json",
        "echo a | xargs touch C:/data/store/a.json",
        "ls | xargs -I{} cp {} C:/data/store/a.json",
        "echo a | xargs tee C:/data/store/a.json",
        "sort -o C:/data/store/a.json f",
        "sort f --output=C:/data/store/a.json",
        "tar -cf C:/data/store/a.json x",
        "tar czf C:/data/store/a.json x",
        "tar --create --file=C:/data/store/a.json x",
        "zip C:/data/store/a.json x",
        "7z a C:/data/store/a.json x",
        "find . -fprint C:/data/store/a.json",
        "sqlite3 x.db \".output C:/data/store/a.json\"",
        "sqlite3 C:/data/store/thor.db \".backup C:/scratch/b\"",
        "git rm C:/data/store/thor.db",
        "git mv a C:/data/store/thor.db",
        "git bundle create C:/data/store/a.json HEAD",
        "git config --file C:/data/store/a.json x y",
        "patch -o C:/data/store/a.json f",
        "openssl rand -out C:/data/store/a.json 8",
        "pandoc x -o C:/data/store/a.json",
        "cp --target-directory=C:/data/store /tmp/owner-prompts.jsonl",
        "cp -l C:/data/store/thor.db C:/scratch/h",
        "cp -s C:/data/store/thor.db C:/scratch/h",
        "uniq x C:/data/store/a.json",
        "ssh -E C:/data/store/a.json host",
        "echo x >> /cygdrive/c/data/store/a.json",
        "echo x >> /mnt/c/data/store/a.json",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in ["cp -r a b", "cp -v a C:/scratch/b", "cp -s a b", "uniq x", "ssh -E C:/scratch/log host", "echo x >> /mnt/d/scratch/a.json"] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "Start-Transcript -Path C:\\data\\store\\a.json",
        "fsutil hardlink create C:\\data\\store\\a.json C:\\x",
    ] {
        assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    for command in [
        "cp -T a C:/scratch/x",
        "install a C:/scratch/x",
        "echo x | sponge C:/scratch/x",
        "busybox ls",
        "echo a | xargs -I{} touch C:/scratch/{}",
        "ls | xargs rm",
        "xargs echo",
        "sort -o C:/scratch/x f",
        "sort f",
        "tar -cf C:/scratch/a.tar x",
        "tar -tf C:/data/store/a.tar",
        "tar -xf C:/data/store/b.tar -C C:/scratch",
        "zip C:/scratch/a.zip x",
        "7z a C:/scratch/a.7z x",
        "find . -fprint C:/scratch/o",
        "sqlite3 x.db \".output C:/scratch/o\"",
        "sqlite3 C:/data/store/thor.db \".tables\"",
        "git config --file C:/data/store/a.json --get x",
        "git rm C:/scratch/x",
        "git mv a b",
        "git bundle create C:/scratch/a.bundle HEAD",
        "patch -o C:/scratch/x f",
        "openssl rand -out C:/scratch/x 8",
        "pandoc x -o C:/scratch/x",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in ["Start-Transcript -Path C:\\scratch\\a.txt", "fsutil volume diskfree C:"] {
        assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
}

#[test]
fn deletes_and_checkouts_the_docs_claim_are_refused_whatever_stands_between() {
    let g = locked();
    for command in [
        "find C:/data/store -name \"owner-*\" -delete",
        "find C:/data/store -exec rm {} \\;",
        "find C:/data/store -name '*.json' -exec rm -f {} +",
        "git checkout HEAD~1 C:/data/store/a.json",
        "git checkout abc1234 C:/data/store/thor.db",
        "git checkout --force C:/data/store/a.json",
        "git checkout-index -f C:/data/store/a.json",
        "git -C C:/data/store checkout-index -a -f",
        "git clone https://example.test/r.git C:/data/store/sub",
        "git checkout-index -a --prefix=C:/data/store/sub/",
    ] {
        assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    // The same plain work, away from the protected folders.
    for command in [
        "find . -name '*.tmp' -delete",
        "find C:/work/project -type f -exec rm {} \\;",
        "git checkout main -- src/x.rs",
        "git checkout HEAD~1 src/x.rs",
        "git checkout -b fix",
        "git checkout --force main",
        "git checkout-index -f src/x.rs",
        "git clone https://example.test/r.git C:/work/sub",
        "git clone https://example.test/r.git",
    ] {
        assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
    }
    for command in [
        "Push-Location C:\\data\\store; Set-Content owner-prompts.jsonl x",
        "Set-Location C:\\data\\store; Add-Content thor.db x",
        "Push-Location -Path C:\\data\\store; 'x' | Out-File thor.db",
        "cmd /c cd /d C:\\data\\store & echo x > thor.db",
        "cmd /c \"cd /d C:\\data\\store\" & echo x > owner-prompts.jsonl",
    ] {
        assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    assert!(refused_in(&g, "Bash", "pushd C:/data/store; echo x > thor.db", Some("C:/work")));
    assert!(refused_in(&g, "Bash", "echo x > \\C:/data/store/a.json", Some("C:/work")));
    for command in ["Push-Location src; Set-Content a.txt x", "Set-Location C:\\work; Add-Content notes.txt x", "cmd /c cd /d C:\\work & echo x > a.txt"] {
        assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
    }
    assert!(!refused_in(&g, "Bash", "echo x > \\C:/work/a.txt", Some("C:/work")));
}
