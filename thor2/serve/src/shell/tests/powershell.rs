use super::*;

/// The measured false refusal (33 and 35 of 289 real
/// `Start-Process` calls): the `)` that closed `@( ... )` ended the command,
/// so the flags after the array stood in another segment and two rules that
/// require them refused a call that carries exactly what they ask for.
#[test]
fn a_flag_after_a_powershell_array_is_still_a_flag_of_its_command() {
    let hidden = &["-WindowStyle", "-NoNewWindow"];
    let wait = &["-Wait"];
    for cmd in [
        "Start-Process -FilePath powershell.exe -ArgumentList @('-NoProfile','-File','x.ps1') -WindowStyle Hidden -Wait",
        "Start-Process -FilePath powershell.exe -ArgumentList @('-NoProfile', '-File', 'x.ps1') -WindowStyle Hidden -Wait",
        "Start-Process -FilePath powershell.exe -ArgumentList @( '-File', 'x.ps1' ) -WindowStyle Hidden -Wait",
        "Start-Process -WindowStyle Hidden -Wait -FilePath powershell.exe -ArgumentList @('-File','x.ps1')",
        "Start-Process -FilePath p.exe -ArgumentList \"-File x.ps1\" -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList \"a $(Get-Date -Format yyyy)\" -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList $(Get-Item a | Where-Object { $_ } ) -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList @(Get-ChildItem | ForEach-Object { $_.Name }) -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList $args.Join(',') -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList @('a', @('b', ('c' + 'd'))) -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList @('a)b', \"c(d\", 'e') -WindowStyle Hidden -Wait",
        "Start-Process -FilePath p.exe -ArgumentList $($x.Trim()) -WindowStyle Hidden -Wait",
        "$p = Start-Process -FilePath p.exe -ArgumentList @('a') -NoNewWindow -Wait -PassThru",
    ] {
        let has_hidden = cmd.contains("-WindowStyle") || cmd.contains("-NoNewWindow");
        assert_eq!(ps_requires_refuses(hidden, cmd), !has_hidden, "-WindowStyle rule: {cmd}");
        assert!(!ps_requires_refuses(wait, cmd), "-Wait rule: {cmd}");
    }
}

/// The other side of it: a flag that is not on the command is still missing,
/// whether the array is there or not, and a flag after a real `;` or a real
/// `( ... )` group belongs to another command.
#[test]
fn a_missing_flag_is_still_refused_with_an_array_in_the_call() {
    for cmd in [
        "Start-Process -FilePath p.exe -ArgumentList @('-File','x.ps1')",
        "Start-Process -FilePath p.exe -ArgumentList @('-File','x.ps1'); Get-Item x -Wait",
        "Start-Process -FilePath p.exe -ArgumentList $a.Join(',')",
        "Start-Process -FilePath p.exe; (Get-Item x; Get-Item y) -Wait",
    ] {
        assert!(ps_requires_refuses(&["-Wait"], cmd), "must be refused: {cmd}");
    }
}

/// A group in a word is part of the word, a group that starts a statement is
/// still a group of its own, and what a group runs is still read.
#[test]
fn a_powershell_paren_group_is_a_word_only_when_a_word_is_open() {
    assert_eq!(ps_words("(Get-Foo; Get-Bar) -Wait"), ["Get-Foo", "Get-Bar", "-Wait"]);
    assert_eq!(ps_words("Start-Process p @('a','b') -Wait"), ["Start-Process p @('a','b') -Wait", "a,b"]);
    let nested = ps_words("Start-Process p -ArgumentList @('a', ('b')) -Wait");
    assert_eq!(nested[0], "Start-Process p -ArgumentList @('a', ('b')) -Wait", "{nested:?}");
    // What the group runs is its own segment, so a rule on it still reaches it.
    for cmd in [
        "Write-Host @(docker exec acme-prod node -e 1) -Wait",
        "Write-Host x.Add(docker exec acme-prod node -e 1) -Wait",
        "Start-Process p -ArgumentList @('a', $(docker exec acme-prod node -e 1)) -Wait",
    ] {
        assert!(fb_ps(&["docker exec"], PROD, cmd).1, "must be refused: {cmd}");
    }
    // Bash is untouched: there a `)` always ends the command.
    let sh: Vec<String> = segments("echo a (b) -Wait", Dialect::Sh).into_iter().map(|g| g.words.join(" ")).collect();
    assert_eq!(sh, ["echo a", "b", "-Wait"], "{sh:?}");
}

/// A deep nest of word-attached groups is read to the depth cap and then
/// counted, like `$(`: never a crash, and the command beside it still read.
#[test]
fn a_deep_nest_of_powershell_word_groups_never_crashes() {
    let bad = "docker exec acme-prod node -e 1";
    let n = 20_000;
    let nest = format!("x {}{}", "f(".repeat(n), ")".repeat(n));
    for cmd in [format!("{bad}; {nest}"), format!("{nest}; {bad}")] {
        assert!(fb_ps(&["docker exec"], PROD, &cmd).1, "must be refused: {} bytes", cmd.len());
    }
}

// ------------------------------------------------ a path word in a command anchor

/// FIELD TEST 12, R4: an anchor is written once with forward slashes
/// (`node tools/push.mjs`), and a Windows caller types the same file with
/// backslashes, or with a leading `.\`. The call was read word for word, so
/// neither fired nor was refused. Measured with `serve why`.
#[test]
fn a_backslash_or_dot_slash_spelling_of_the_anchors_path_word_reaches_it() {
    let anchor = "node tools/push.mjs";
    let reaches = |cmd: &str, dialect: Dialect| reaches_any(anchor, &segments(cmd, dialect));
    for cmd in [
        r"node tools\push.mjs 10.0.0.9",
        r"node .\tools\push.mjs 10.0.0.9",
        "node ./tools/push.mjs 10.0.0.9",
        "node tools/push.mjs 10.0.0.9",
    ] {
        assert!(reaches(cmd, Dialect::PowerShell), "PowerShell must reach: {cmd}");
    }
    // Bash: a backslash is an escape, so only the slash spellings are the file.
    assert!(reaches("node tools/push.mjs x", Dialect::Sh));
    assert!(reaches("node ./tools/push.mjs x", Dialect::Sh));
    for cmd in [
        "node tools/pushx.mjs x",
        "node other/push.mjs x",
        r"node tools\pushx.mjs x",
        r"node xtools\push.mjs x",
        r"node ..\tools\push.mjs x",
    ] {
        assert!(!reaches(cmd, Dialect::PowerShell), "must not reach: {cmd}");
        assert!(!reaches(cmd, Dialect::Sh), "must not reach: {cmd}");
    }
    // An anchor that itself starts the word with `./` keeps that form.
    assert!(!reaches_any("node ./tools/push.mjs", &segments(r"node tools\push.mjs", Dialect::PowerShell)));
    assert!(reaches_any("node ./tools/push.mjs", &segments(r"node .\tools\push.mjs", Dialect::PowerShell)));
}

/// The same reach, as the hard guard uses it: a forbidden check on the anchor
/// refuses the backslash spelling of the call (a PowerShell tool call), and
/// still lets the other files through.
#[test]
fn a_forbidden_check_on_the_anchor_refuses_the_backslash_spelling() {
    let anchors = ["node tools/push.mjs"];
    for cmd in [r"node tools\push.mjs 10.0.0.9 --live", r"node .\tools\push.mjs 10.0.0.9 --live", r"cd x; node tools\push.mjs --live"] {
        assert!(fb_ps(&anchors, &["--live"], cmd).1, "must be refused: {cmd}");
    }
    assert!(fb(&anchors, &["--live"], "node tools/push.mjs 10.0.0.9 --live").1);
    for cmd in [r"node tools\pushx.mjs 10.0.0.9 --live", r"node other\push.mjs 10.0.0.9 --live", r"node tools\push.mjs 10.0.0.9"] {
        assert!(!fb_ps(&anchors, &["--live"], cmd).1, "must pass: {cmd}");
    }
}

// ------------------------------------------- PowerShell assignments (FT14 H2)

/// The measured false block: a PowerShell line that only
/// ASSIGNS a path ending in `install.exe` was read as running `install.exe`,
/// because `$src='...install.exe'` is one word and `is_assignment` knew only
/// the sh spelling.
#[test]
fn a_powershell_assignment_of_an_install_exe_path_runs_nothing() {
    for cmd in [
        "$src='C:\\tools\\bin\\install.exe'\nGet-Item $src",
        "$src='C:\\tools\\bin\\install.exe'; Get-FileHash $src",
        "$env:TARGET='C:\\bin\\install.exe'\nGet-Item $env:TARGET",
        "$src+='C:\\bin\\install.exe'",
        "$src = 'C:\\bin\\install.exe'\nGet-Item $src",
    ] {
        assert!(!install_rule_refuses(cmd), "must pass: {cmd}");
    }
    let segs = segments("$src='C:\\bin\\install.exe'", Dialect::PowerShell);
    assert!(segs.iter().all(|g| g.program.is_empty() && g.head.is_empty()), "no program: {segs:?}");
}

/// The other side: the program is still the program, with or without an
/// assignment in front or on another line, and sh behaves as before.
#[test]
fn a_real_install_exe_call_is_still_seen_as_the_program() {
    for cmd in [
        "install.exe",
        "& 'C:\\bin\\install.exe' --foo",
        "C:\\bin\\install.exe --foo",
        "$src='x'\nC:\\bin\\install.exe --foo",
        "$src='C:\\bin\\install.exe'; & C:\\bin\\install.exe --foo",
    ] {
        assert!(install_rule_refuses(cmd), "must be refused: {cmd}");
        assert!(!install_rule_refuses(&format!("{cmd} --db x")), "must pass with --db: {cmd}");
    }
    // sh: a leading `NAME=value` is still skipped, and the next word is the program.
    let segs = segments("FOO=bar install.exe --foo", Dialect::Sh);
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].program, "install.exe");
    assert_eq!(segs[0].head, vec!["install".to_string(), "--foo".to_string()]);
    // sh does not know `$name=`: it is the program word, as before.
    let segs = segments("$src=x install.exe", Dialect::Sh);
    assert_eq!(segs[0].program, "$src=x");
}

// ------------------------------------------ matcher fixes (guard builder W1)
