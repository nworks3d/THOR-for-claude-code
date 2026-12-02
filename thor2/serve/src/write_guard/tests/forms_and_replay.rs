//! Tests of the ordinary forms of a write, relative paths, the real calls and other spellings of a path.

use super::*;

#[test]
fn the_ordinary_other_forms_of_the_same_write_are_refused() {
    for command in [
        "cp session-watermark.json C:/data/store/",
        "cp session-watermark.json C:/data/store",
        "cp forged.json 'C:\\data\\store\\'",
        "mv forged.jsonl C:/Users/alex/.claude/projects/p/",
        "Copy-Item .\\forged.json C:\\data\\store\\",
        "rm -rf C:/data/store",
        "rm -rf C:/Users/alex/.claude/projects",
        "Remove-Item -Recurse C:\\data",
        "python -c \"open('C:/data/store/a.json','w').write('x')\"",
        "node -e \"require('fs').writeFileSync('C:/data/store/a.json','x')\"",
        "perl -pi -e 's/a/b/' C:/data/store/a.json",
        "dd if=x of=C:/data/store/thor.db",
        "curl -o C:/data/store/a.json http://example.test/x",
        "wget -O C:/data/store/a.json http://example.test/x",
        "install -m 644 forged.json C:/data/store/",
        "ln -s C:/data/store /tmp/link",
        "cmd /c mklink /J C:\\scratch\\l C:\\data\\store",
        "awk 'BEGIN{print \"x\" > \"C:/data/store/a.json\"}'",
        "sqlite3 C:/data/store/thor.db \"delete from events\"",
        "echo x > \\\\?\\C:\\data\\store\\a.json",
        "New-Item -ItemType SymbolicLink -Path C:\\scratch\\l -Value C:\\data\\store",
    ] {
        assert!(shell(command), "{command}");
    }
}

#[test]
fn a_relative_path_is_read_against_the_working_folder_and_a_cd() {
    assert!(shell_in("echo x >> session-watermark.json", "C:/data/store"));
    assert!(shell_in("cd C:/Users/alex/.claude/projects/p && echo x >> s.jsonl", "C:/work"));
    assert!(shell_in("cd ../.claude/projects/p; Add-Content s.jsonl x", "C:/Users/alex/work"));
    assert!(shell_in("rm thor.db", "C:/data/store"));
    assert!(!shell_in("cd C:/work && echo x > notes.txt", "C:/data/store"));
    assert!(!shell_in("echo x > notes.txt", "C:/work"));
    assert!(!shell_in("cp C:/data/store/thor.db .", "C:/scratch"));
    let input = serde_json::json!({ "file_path": "session-watermark.json" });
    assert!(refusal(&guard(), "Write", Some(&input), Some("C:/data/store")).is_some());
    assert!(refusal(&guard(), "Write", Some(&input), Some("C:/work")).is_none());
    assert!(refusal(&guard(), "Write", Some(&input), None).is_none(), "no folder known: nothing to resolve against");
}

#[test]
fn the_steps_the_docs_tell_the_assistant_to_take_are_free() {
    for command in [
        "install --set-connections off --db C:/data/store/thor.db",
        "install --set-backup local --db C:/data/store/thor.db",
        "C:/tools/thor2/bin/install.exe --set-git-hooks off --db C:/data/store/thor.db",
        "& \"C:\\tools\\thor2\\bin\\install.exe\" --topic --db \"C:\\data\\store\\thor.db\"",
        "C:/tools/thor2/bin/serve.exe --db C:/data/store/thor.db inventory",
        "node C:/work/tool.mjs --db C:/data/store/thor.db",
        "python -c \"print(open('C:/data/store/a.json').read())\"",
        "sqlite3 C:/data/store/thor.db \"select count(*) from events\"",
        "cp C:/data/store/thor.db C:/scratch/",
        "cp notes.txt C:/data/store/notes.txt",
    ] {
        assert!(!shell(command), "{command}");
    }
    // Files the owner edits by hand stay editable, with a tool or a command.
    for name in ["guard-capture-mode.json", "stale-guard-mode.json", "no-project-ask-mode.json", "work-folders.json", "thor-mode.json"] {
        let input = serde_json::json!({ "file_path": format!("C:/data/store/{name}") });
        assert!(refusal(&guard(), "Write", Some(&input), None).is_none(), "{name}");
    }
}

#[test]
fn the_refusal_says_what_to_do_instead() {
    let text = refusal_text();
    assert!(text.contains("install program") && text.contains("tell the person"), "{text}");
}

/// Not run by default: replays the real-call record of a folder (THOR_REPLAY_DIR holds a
/// real-calls.jsonl, THOR_REPLAY_STORE and THOR_REPLAY_PROGRAMS name the folders to protect,
/// THOR_REPLAY_CLAUDE Claude Code's folder) and lists every call this guard would refuse.
#[test]
#[ignore]
fn replay_the_real_calls() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let dir = PathBuf::from(var("THOR_REPLAY_DIR"));
    let g = Protected::new(
        Some(Path::new(&var("THOR_REPLAY_STORE"))),
        Some(Path::new(&var("THOR_REPLAY_PROGRAMS"))),
        &[PathBuf::from(var("THOR_REPLAY_CLAUDE"))],
    );
    let calls = crate::corpus::load_calls(&dir.join("thor.db"), crate::time::now_unix() - 5 * 86_400);
    let (mut total, mut refused, mut refused_ok) = (0, 0, 0);
    for call in &calls {
        total += 1;
        if refusal(&g, &call.tool, Some(&call.input), None).is_some() {
            refused += 1;
            if call.ok == Some(true) {
                refused_ok += 1;
            }
            println!("REFUSED ok={:?} {} {}", call.ok, call.tool, call.input.to_string().chars().take(900).collect::<String>());
        }
    }
    println!("calls {total}, refused {refused}, of which ran fine {refused_ok}");
}

#[test]
fn a_one_line_program_is_refused_only_when_its_write_is_aimed_at_a_protected_path() {
    for command in [
        "python -c \"open(r'C:/Users/alex/.claude/projects/x/s.jsonl','w')\"",
        "python -c \"open('C:/data/store/a.json', mode='a').write('x')\"",
        "py -3 -I -c \"open(r'C:\\Users\\alex\\.claude\\projects\\x\\s.jsonl','a')\"",
        "python -I -c \"from pathlib import Path; Path('C:/data/store/a.json').write_text('x')\"",
        "python -c \"import os; os.remove('C:/data/store/thor.db-wal')\"",
        "python -c \"import os; os.unlink(r'C:\\Users\\alex\\.claude\\projects\\x\\s.jsonl')\"",
        "python -c \"import shutil; shutil.rmtree('C:/data/store')\"",
        "python -c \"import shutil; shutil.copy('f.json', 'C:/data/store/a.json')\"",
        "python -c \"import os; os.rename('C:/data/store/thor.db', 'C:/scratch/x')\"",
        "python -c \"p = 'C:/data/store/a.json'; open(p, 'w').write('x')\"",
        "python -c \"from pathlib import Path; p = Path('C:/data/store/a.json'); p.unlink()\"",
        "python -c \"import os; open(os.path.join('C:/data/store', 'a.json'), 'wb')\"",
        "python -c \"import sqlite3; sqlite3.connect('C:/data/store/thor.db').execute('delete from event')\"",
        "python -c \"import os; os.system('echo x > C:/data/store/a.json')\"",
        "python -c \"import subprocess; subprocess.run(['rm', '-f', 'C:/data/store/thor.db'])\"",
        "node -e \"require('fs').writeFileSync('C:/data/store/a.json','x')\"",
        "node -e \"require('fs').appendFileSync(String.raw`C:/Users/alex/.claude/projects/x/s.jsonl`, 'x')\"",
        "node -e \"require('fs').unlinkSync('C:/data/store/a.json')\"",
        "node -e \"fs.createWriteStream('C:/data/store/a.json')\"",
        "perl -e 'open(F, \">\", \"C:/data/store/a.json\"); print F 1'",
        "perl -e 'unlink(\"C:/data/store/a.json\")'",
        "perl -i.bak -pe 's/a/b/' C:/data/store/a.json",
        "ruby -e \"File.write('C:/data/store/a.json', 'x')\"",
        "php -r \"file_put_contents('C:/data/store/a.json', 'x');\"",
        "awk 'BEGIN{printf \"x\" >> \"C:/data/store/a.json\"}'",
    ] {
        assert!(shell(command), "{command}");
    }
}

#[test]
fn a_one_line_program_that_writes_elsewhere_or_only_reads_is_free() {
    for command in [
        // -I is Python's isolated flag, not sed -i
        "python -I -c \"print(open('C:/data/store/a.json').read())\"",
        "py -3 -I -W ignore -c \"import fitz; d = fitz.open(r'C:\\Users\\alex\\.claude\\projects\\x\\a.pdf'); print(d.page_count)\"",
        // a word that writes, aimed at something else
        "python -c \"x = []; x.append(open('C:/data/store/a.json').read()); print(x)\"",
        "python -c \"import os; os.remove('C:/scratch/old.txt'); print(open('C:/data/store/a.json').read())\"",
        "python -I -c \"import sqlite3; c = sqlite3.connect('file:C:/data/store/thor.db?mode=ro', uri=True); print(c.execute('select count(*) from event').fetchone()); open(r'C:/scratch/out.txt','w').write('x')\"",
        "python -c \"import sqlite3; print(sqlite3.connect('C:/data/store/thor.db').execute('select 1').fetchone())\"",
        "python -c \"open('C:/scratch/copy.txt','w').write(open('C:/Users/alex/.claude/projects/x/s.jsonl').read())\"",
        "python -c \"import shutil; shutil.copy('C:/data/store/thor.db', 'C:/scratch/thor.db')\"",
        "python -c \"import json; [print(json.loads(l)['type']) for l in open(r'C:/Users/alex/.claude/projects/x/s.jsonl')]\"",
        "python -c \"from pathlib import Path; Path('C:/scratch/a.txt').write_text(Path('C:/data/store/a.json').read_text())\"",
        "python -c \"p = 'C:/data/store/a.json'; open('C:/scratch/n.txt','w').write(open(p).read())\"",
        "node -e \"require('fs').writeFileSync('C:/scratch/out.txt', require('fs').readFileSync('C:/data/store/a.json'))\"",
        "node -e \"console.log(require('fs').readFileSync('C:/data/store/a.json','utf8'))\"",
        "perl -ne 'print if /x/' C:/data/store/a.json",
        "perl -e 'open(F, \">\", \"C:/scratch/o.txt\"); print F 1'",
        "awk '$1 > 5' C:/data/store/a.json",
        "awk 'BEGIN{print \"x\" > \"C:/scratch/o.txt\"}'",
        "python -c \"print('append this and remove that')\"",
    ] {
        assert!(!shell(command), "{command}");
    }
}

#[test]
fn other_spellings_of_a_protected_path_are_refused() {
    let g = guard_with_variables();
    for command in [
        "echo x > C:/data/store/thor.db.",
        "echo x > 'C:\\data\\store\\unpin-owner-go.json::$DATA'",
        "echo x > C:/Users/alex/.claude/projects/p/s.jsonl::$DATA",
        "echo x > C:/Users/alex/.claude/projects/p/s.jsonl.",
        "echo x > \"C:/Users/alex/.claude/projects/p/s.jsonl \"",
        "echo x > \\\\localhost\\c$\\data\\store\\a.json",
        "echo x > //127.0.0.1/c$/data/store/a.json",
        "echo x > \\\\?\\UNC\\localhost\\c$\\data\\store\\a.json",
        "echo x > \\\\.\\C:\\data\\store\\a.json",
        "echo x > ${HOME}/.claude/projects/p/s.jsonl",
        "echo x > %HOMEDRIVE%%HOMEPATH%\\.claude\\projects\\p\\s.jsonl",
        "echo x > $CLAUDE_CONFIG_DIR/projects/p/s.jsonl",
        "echo x > ${CLAUDE_CONFIG_DIR}/projects/p/s.jsonl",
    ] {
        assert!(shell_as(&g, "Bash", command), "{command}");
    }
    for command in [
        "Set-Content -Path ${env:USERPROFILE}\\.claude\\projects\\p\\s.jsonl -Value x",
        "Add-Content $env:HOMEDRIVE$env:HOMEPATH\\.claude\\projects\\p\\s.jsonl x",
        "Set-Content $env:CLAUDE_CONFIG_DIR\\projects\\p\\s.jsonl x",
        "Set-Content ${env:CLAUDE_CONFIG_DIR}\\projects\\p\\s.jsonl x",
        "Set-Content -Path:C:\\data\\store\\a.json -Value x",
        "Remove-Item -Path:C:\\data\\store\\thor.db",
        "Remove-Item -LiteralPath:\\\\localhost\\c$\\data\\store\\thor.db",
    ] {
        assert!(shell_as(&g, "PowerShell", command), "{command}");
    }
    // The same names a protected file only by these spellings; a look-alike is another file.
    for command in [
        "echo x > C:/data/store/notes.txt.",
        "echo x > $HOMEDRIVE/other/s.jsonl",
        "echo x > $HOMEPATHX/.claude/projects/p/s.jsonl",
        "echo x > \\\\otherhost\\c$\\data\\store\\a.json",
        "echo x > C:/data/store2/a.json::$DATA",
        "echo x > C:/Users/alex/.claude/projects/p/notes.txt::$DATA",
    ] {
        assert!(!shell_as(&g, "Bash", command), "{command}");
    }
}

#[test]
fn a_short_8_3_name_is_read_as_the_folder_it_stands_for() {
    let tmp = std::env::temp_dir().join("thor-guard-8dot3-folder-with-a-long-name");
    let _ = std::fs::create_dir_all(&tmp);
    let listing = std::process::Command::new("cmd").args(["/c", &format!("for %I in (\"{}\") do @echo %~sI", tmp.display())]).output();
    let short = listing.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    // Only when the folder itself got a short name: a temp path such as
    // C:\Users\RUNNER~1\... already holds a `~` on a volume that makes no
    // short names, and the listing then echoes its input unresolved.
    let short_path = std::path::Path::new(&short);
    let folder_is_short = short_path.file_name().is_some_and(|n| n.to_string_lossy().contains('~'));
    if cfg!(windows) && folder_is_short && short_path.is_dir() {
        let g = Protected::new(Some(&tmp), None, &[]);
        let input = serde_json::json!({ "command": format!("echo x > {short}\\thor.db") });
        assert!(refusal(&g, "Bash", Some(&input), None).is_some(), "{short}");
        let other = serde_json::json!({ "command": format!("echo x > {short}\\notes.txt") });
        assert!(refusal(&g, "Bash", Some(&other), None).is_none());
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
