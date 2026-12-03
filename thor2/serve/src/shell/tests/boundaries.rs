use super::*;

#[test]
fn literal_at_boundary_left_and_right() {
    // A longer flag that starts with the literal is not the literal.
    assert!(!literal_at_boundary("git push --force-with-lease origin main", "--force"));
    assert!(literal_at_boundary("git push --force origin main", "--force"));
    assert!(literal_at_boundary("git push --force=true origin main", "--force"));
    // `ssh` inside a longer name, a hidden folder or a snake name.
    for text in ["node sshKey.mjs", "cat ~/.ssh/config", "rm id_ssh", "sshd -t"] {
        assert!(!literal_at_boundary(text, "ssh"), "{text}");
    }
    for text in ["/usr/bin/ssh nas", "ssh nas", "x;ssh nas", "\"ssh\"", "(ssh nas)", "C:\\bin\\ssh nas"] {
        assert!(literal_at_boundary(text, "ssh"), "{text}");
    }
    // A colon after, and a sentence's full stop.
    assert!(literal_at_boundary("fix\n\nCo-Authored-By: C", "Co-Authored-By"));
    assert!(literal_at_boundary("signed Co-Authored-By.", "Co-Authored-By"));
    assert!(!literal_at_boundary("see ssh.config", "ssh"), "a dot followed by a letter is not a boundary");
    // Both sides: a literal that is itself a word on each end.
    assert!(literal_at_boundary("acme-prod node -e 1", "acme-prod node -e"));
    assert!(!literal_at_boundary("xacme-prod node -e 1", "acme-prod node -e"));
    assert!(!literal_at_boundary("acme-prod node -eval", "acme-prod node -e"));
    // The first occurrence is not always the one on a boundary.
    assert!(literal_at_boundary("--force-with-lease --force", "--force"));
    assert_eq!(find_at_boundary("--force-x --force", "--force"), Some(10));
    // An escaped whitespace stands for the whitespace it writes: printf and
    // `echo -e` (`\n`), PowerShell (`` `n ``).
    assert!(literal_at_boundary("printf 'fix\\n\\nCo-Authored-By: C'", "Co-Authored-By"));
    assert!(literal_at_boundary("\"fix`n`nCo-Authored-By: C\"", "Co-Authored-By"));
    assert!(literal_at_boundary("\"x Co-Authored-By`n\"", "Co-Authored-By"));
    assert!(!literal_at_boundary("printf 'fix\\qCo-Authored-By'", "Co-Authored-By"), "only whitespace escapes count");
    assert!(!literal_at_boundary("printf 'fixnCo-Authored-By'", "Co-Authored-By"), "a plain n is a letter");
}

#[test]
fn a_non_word_edge_needs_no_boundary() {
    // A literal whose edges are not word characters matches as before.
    assert!(literal_at_boundary("xx/usr/local/ yy", "/usr/local/"));
    assert!(literal_at_boundary("a\u{2014}b", "\u{2014}"));
    assert!(literal_at_boundary("--x-y", "-x-"));
    // Only a word-character edge asks for a boundary.
    assert!(literal_at_boundary("abc-", "-"));
}

#[test]
fn required_answers_and_file_checks_keep_substring_matching() {
    // A requires ANSWER is a plain substring of the call's input: `--no-deps`
    // inside `--no-deps-please` still satisfies it (strict matching there
    // would refuse more, never less).
    let items = rule(&["pip install"], Check::Requires { when: "pip install".to_string(), required: s(&["--no-deps"]), exempt: Vec::new() });
    let cmd = "pip install --no-deps-please x";
    assert!(absent_guard::find_requires_violation(&items, "Bash", Some(cmd), cmd).is_none());
    // A file-content check (an always-bound forbidden literal in content)
    // still matches inside a longer word.
    let mut always = rule(&["unused"], Check::Forbidden { literals: s(&["TODO"]) });
    always[0].item.bindings = vec![Binding::Always];
    assert!(absent_guard::find_forbidden_violation(&always, "a TODOLIST line").is_some());
}

#[test]
fn an_exe_anchor_needs_the_exe_in_the_call() {
    let a = &["install.exe"];
    for c in ["\"C:/x/bin/install.exe\" --all", "./install.exe --all", "C:/x/bin/install.exe --all"] {
        assert!(fb(a, &["--all"], c).1, "{c}");
    }
    assert!(fb_ps(a, &["--all"], "& \"C:\\x\\bin\\install.exe\" --all").1);
    assert!(!fb(a, &["--all"], "install -m 644 a b --all").1, "coreutils install is another program");
    // An anchor written without.exe reaches both spellings, as before.
    assert!(fb(&["install"], &["--all"], "install --all").1);
    assert!(fb(&["install"], &["--all"], "./install.exe --all").1);
}

#[test]
fn a_pure_help_or_version_call_is_never_refused_by_requires() {
    let a = &["install.exe"];
    let w = "install.exe";
    let r = &["--db"];
    for c in ["\"C:/x/bin/install.exe\" --help", "install.exe -h", "install.exe --version", "install.exe -V", "install.exe /?"] {
        assert!(!rq(a, w, r, c).1, "a pure help call must pass: {c}");
    }
    assert!(!rq(a, w, r, "install.exe --help --all").1, "--help on the segment: it prints help");
    assert!(rq(a, w, r, "install.exe --help && install.exe --all").1, "the flag is on another segment");
    assert!(rq(a, w, r, "install.exe --all -- --help").1, "after -- it is an operand");
    assert!(rq(a, w, r, "install.exe").1, "the bare call is not a help call");
    assert!(rq(a, w, r, "\"C:/x/bin/install.exe\" --register-root").1);
    // A forbidden check does not refuse a help call either, only the call that runs.
    assert!(!fb(&["install.exe"], &["install.exe"], "install.exe --help").1);
    assert!(fb(&["install.exe"], &["install.exe"], "install.exe --help && install.exe").1);
}

#[test]
fn a_git_call_carries_its_own_folder_and_a_cd_chain_is_followed() {
    let dirs = |c: &str| {
        segments(c, Dialect::Sh).into_iter().map(|s| (s.head_text(), s.dir.as_deref().map(str::to_string))).collect::<Vec<_>>()
    };
    let got = dirs("cd ../B && git -C ../A push");
    assert_eq!(got[1], ("git push".to_string(), Some("../B/../A".to_string())));
    let got = dirs("cd a && cd b && ls");
    assert_eq!(got[2].1.as_deref(), Some("a/b"));
    let got = dirs("cd ../B && GIT_DIR=../A/.git git push");
    assert_eq!(got[1].1.as_deref(), Some("../B/../A/.git"));
    // The repository decides, never the work tree (`--work-tree` names only
    // where the files are).
    let got = dirs("git --work-tree=/srv/x --git-dir /srv/x/.git status");
    assert_eq!(got[0].1.as_deref(), Some("/srv/x/.git"));
    let got = dirs("cd /tmp && git push");
    assert_eq!(got[1].1.as_deref(), Some("/tmp"));
    let got = dirs("pushd /x && popd && ls");
    assert_eq!(got[2].1, None, "popd returns to where pushd started");
    let got = dirs("cd && ls");
    assert_eq!(got[1].1.as_deref(), Some("~"), "a bare cd is the home folder, which no reader resolves");
}

#[test]
fn an_ssh_command_is_remote_and_a_local_wrapper_is_not() {
    let remote = |c: &str| segments(c, Dialect::Sh).into_iter().map(|s| (s.head_text(), s.remote)).collect::<Vec<_>>();
    let got = remote("ssh nas 'rm /srv/x' && bash -lc 'rm y'");
    assert!(got.contains(&("rm /srv/x".to_string(), true)), "{got:?}");
    assert!(got.contains(&("rm y".to_string(), false)), "{got:?}");
}

#[test]
fn cmd_and_invoke_expression_are_descended() {
    assert!(fb_ps(&["docker exec"], PROD, "cmd /c \"docker exec acme-prod node -e 1\"").1);
    assert!(fb_ps(&["docker exec"], PROD, "Invoke-Expression \"docker exec acme-prod node -e 1\"").1);
    assert!(fb_ps(&["docker exec"], PROD, "iex 'docker exec acme-prod node -e 1'").1);
    assert!(!fb_ps(&["docker exec"], PROD, "cmd /c \"echo docker exec acme-prod node -e 1\"").1);
}
