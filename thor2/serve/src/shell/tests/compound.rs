use super::*;

#[test]
fn prod_container_code_is_refused_in_every_compound_shape() {
    let cases = [
        "docker exec acme-prod node -e \"1\"",
        "cd /srv && docker exec acme-prod node -e \"1\"",
        "docker ps; docker exec acme-prod node -e \"1\"",
        "cd /srv\ndocker exec acme-prod node -e \"1\"",
        "echo x | docker exec -i acme-prod node -e \"1\"",
        "ssh nas \"docker exec acme-prod node -e 'console.log(1)'\"",
        "ssh -p 2222 admin@nas 'sudo docker exec acme-prod node -e \"1\"'",
        "bash -c \"docker exec acme-prod node -e 1\"",
        "bash -lc 'cd /x && docker exec acme-prod node -e 1'",
        "ssh nas bash -s <<'EOF'\ncd /srv\ndocker exec acme-prod node -e 1\nEOF",
        "x=$(docker exec acme-prod node -e 1)",
        "sudo -u root docker exec acme-prod node -e 1",
        "if docker exec acme-prod node -e 1; then echo ok; fi",
        "(cd /srv && docker exec acme-prod node -e 1)",
        "timeout 30 docker exec acme-prod node -e 1",
    ];
    for cmd in cases {
        assert!(fb(&["docker exec"], PROD, cmd).1, "must be refused: {cmd:?}");
    }
}

#[test]
fn mentions_and_other_containers_pass() {
    for cmd in [
        "docker exec acme-dev node -e \"1\"",
        "echo \"docker exec acme-prod node -e\"",
        "grep -n \"docker exec acme-prod node -e\" notes.md",
        "git commit -m \"doc: never docker exec acme-prod node -e; use scripts\"",
        "cat > notes.md <<'EOF'\nNever: docker exec acme-prod node -e x; ever\nEOF",
        "ssh nas \"grep 'docker exec acme-prod node -e' /var/log/x\"",
        "# docker exec acme-prod node -e\nls",
        "ls # ; docker exec acme-prod node -e x",
        "ssh nas \"echo 'docker exec acme-prod node -e'\"",
        "python - <<'EOF'\nimport subprocess\nprint('docker exec acme-prod node -e')\nEOF",
        "docker logs acme-prod | grep 'node -e'",
    ] {
        let (_, n) = fb(&["docker exec"], PROD, cmd);
        assert!(!n, "must pass: {cmd:?}");
    }
}

#[test]
fn attribution_is_refused_in_the_real_commit_shapes() {
    let cases = [
        "git commit -m \"x\n\nCo-Authored-By: C <n@a.com>\"",
        "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3)\n\nCo-Authored-By: C\nEOF\n)\"",
        "git add . && git commit -F - <<'EOF'\nfix\n\nCo-Authored-By: C\nEOF",
        "cd repo && gh pr create --title t --body \"Generated with X\"",
        "printf 'fix\\n\\nCo-Authored-By: C' | git commit -F -",
    ];
    for cmd in cases {
        assert!(fb(&["git commit", "gh pr create"], ATTR, cmd).1, "must be refused: {cmd:?}");
    }
}

#[test]
fn attribution_mentions_pass_and_a_literal_in_a_later_command_is_not_the_commits() {
    for cmd in [
        "git add -A && git commit -m \"fix: parser\"",
        "git log --grep \"Co-Authored-By\"",
        "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3)\nEOF\n)\" && git push",
    ] {
        assert!(!fb(&["git commit", "gh pr create"], ATTR, cmd).1, "must pass: {cmd:?}");
    }
    // The literal sits in a later, separate command: the commit's own unit does not hold it.
    let (_, n) = fb(&["git commit"], ATTR, "git commit -m \"fix\" && git log -1 --format=%B | grep -c \"Co-Authored-By\"");
    assert!(!n);
}

#[test]
fn the_commit_heredoc_does_not_swallow_the_push_after_it() {
    let cmd = "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3\nEOF\n)\" && git push --tags";
    assert!(fb(&["git push"], &["push --tags"], cmd).1, "the push after the commit heredoc is its own segment");
}

#[test]
fn a_loop_rule_reaches_the_compound_shape() {
    let a = &["until", "while", "for"];
    for cmd in [
        "while true; do ssh nas uptime; sleep 5; done",
        "for i in 1 2 3; do ssh nas \"ls /srv\"; done",
        "cd /x && until ssh nas test -f /x; do sleep 2; done",
    ] {
        assert!(fb(a, &["ssh"], cmd).1, "must be refused: {cmd:?}");
    }
    for cmd in ["for f in *.log; do grep -c ERR \"$f\"; done", "ssh nas uptime", "echo \"while true; do ssh nas; done\""] {
        assert!(!fb(a, &["ssh"], cmd).1, "must pass: {cmd:?}");
    }
    // A single ssh that merely FOLLOWS a loop is not part of it: the loop unit ends at its `done`.
    assert!(!fb(a, &["ssh"], "for f in a b; do echo $f; done; ssh nas uptime").1);
    // Nested loops still close at the right `done`.
    assert!(fb(a, &["ssh"], "for h in a b; do for i in 1 2; do echo $i; done; ssh $h uptime; done").1);
    // PowerShell: the body is the braces.
    assert!(fb_ps(a, &["ssh"], "while ($true) { ssh nas uptime; Start-Sleep 5 }").1);
    assert!(!fb_ps(a, &["ssh"], "foreach ($f in $files) { Get-Item $f }; ssh nas uptime").1);
}

#[test]
fn requires_reaches_the_compound_and_ssh_shapes() {
    let a = &["docker exec acme-prod"];
    let w = "docker exec acme-prod";
    for cmd in [
        "docker exec acme-prod ls /app",
        "ssh nas \"docker exec acme-prod ls /app\"",
        "cd x && docker exec acme-prod ls",
    ] {
        assert!(rq(a, w, &["go-owner"], cmd).1, "must be refused: {cmd:?}");
    }
    for cmd in [
        "ssh nas \"docker exec acme-dev ls /app\"",
        "ssh nas \"docker exec acme-prod ls\" # go-owner 2026-09-28",
        "docker logs acme-prod",
        "echo 'docker exec acme-prod ls'",
    ] {
        assert!(!rq(a, w, &["go-owner"], cmd).1, "must pass: {cmd:?}");
    }
}

#[test]
fn an_inner_trigger_matches_whole_words_only() {
    let a = &["ssh"];
    let w = "-p acme-dev";
    let r = &["-f docker-compose.dev.yml"];
    assert!(rq(a, w, r, "ssh admin@host \"cd /srv/app && docker compose -p acme-dev up -d\"").1);
    assert!(!rq(a, w, r, "ssh admin@host \"cd /srv/app && docker compose -f docker-compose.dev.yml -p acme-dev up -d\"").1);
    for cmd in [
        "ssh admin@host \"docker ps\"",
        "ssh admin@host \"cd /srv/app && docker compose -p acme-prod up -d\"",
        "ssh admin@host \"docker compose -p acme-dev-old logs\"",
        "ssh admin@host uptime",
        "scp -p acme-dev host:/x .",
    ] {
        assert!(!rq(a, w, r, cmd).1, "{cmd:?}");
    }
    // /health inside a URL, /healthz not
    let a = &["curl"];
    assert!(rq(a, "/health", &["cb="], "curl -s http://10.0.0.5:3002/health").1);
    assert!(!rq(a, "/health", &["cb="], "curl -s http://10.0.0.5:3002/healthz").1);
}

/// An inner trigger narrows the REACHED segment: the literal has to sit in
/// the unit of a segment the binding reaches, never in another command of
/// the same line.
#[test]
fn an_inner_trigger_must_sit_in_the_reached_segment() {
    let a = &["ssh"];
    let w = "-p acme-dev";
    let r = &["-f docker-compose.dev.yml"];
    assert!(!rq(a, w, r, "ssh admin@host uptime; docker compose -p acme-dev up -d").1, "the trigger is in a local command, not the ssh one");
    assert!(rq(a, w, r, "ls; ssh admin@host \"docker compose -p acme-dev up -d\"").1);
}

/// A trigger is found inside an argument, at a path separator; the character
/// AFTER it ('-', '_', '.', a letter or a digit) hides it. The token boundaries
/// keep that decision, and the star is the one way to ask for a prefix.
#[test]
fn a_trigger_without_a_star_does_not_match_a_name_that_continues_after_it() {
    let a = &["mkdir"];
    let r = &["thor2", "scratchpad"];
    assert!(rq(a, "/thor", r, "mkdir /thor").1);
    for cmd in ["mkdir /thor-probe-eval", "mkdir foo /thor-x", "mkdir /c/Users/dev/AppData/Local/Temp/thor-probe-eval", "mkdir Temp/thor-probe-eval"] {
        assert!(!rq(a, "/thor", r, cmd).1, "without a star the boundaries keep missing it: {cmd:?}");
    }
    assert!(rq(a, "/thor", r, "mkdir /c/x/thor/y").1, "and keep finding it at a separator");
}

#[test]
fn a_star_trigger_matches_the_names_that_start_with_it() {
    let a = &["mkdir"];
    let r = &["thor2", "scratchpad"];
    let w = "/thor*";
    for cmd in [
        "mkdir /thor-probe-eval",
        "mkdir foo /thor-x",
        "cd /tmp && mkdir -p /thor3",
        "ssh nas 'mkdir /thor-copy'",
    ] {
        assert!(rq(a, w, r, cmd).1, "must be refused: {cmd:?}");
    }
    for cmd in [
        "mkdir C:/x/thor2/code-index",
        "mkdir -p /c/tmp/claude/x/scratchpad/thor-x",
        "mkdir /c/tmp/authority",
        "mkdir thor-notes",
        "mkdir /c/tmp/thor-probe-eval",
        "mkdir Temp/thor-probe-eval",
        "mkdir -p /tmp/thor_new",
        "ssh nas 'mkdir /srv/thor-copy'",
        "echo mkdir /thor-x",
    ] {
        assert!(!rq(a, w, r, cmd).1, "must pass: {cmd:?}");
    }
    // A path part on the same stem is no slash command.
    assert!(!rq(a, w, r, "mkdir build/thorough").1);
    // Without the star nothing changes for existing whole-word triggers.
    assert!(!rq(&["ssh"], "-p acme-dev", &["-f x"], "ssh h \"docker compose -p acme-dev-old up\"").1);
}

#[test]
fn powershell_call_operator_and_here_string() {
    // `& "C:\...\tool.exe" import` is a ban in PowerShell form.
    let (_, n) = fb_ps(&["tool import", "tool.exe import"], &["tool import", "tool.exe import"], "cd C:\\x; & \"C:\\bin\\tool.exe\" import --all");
    assert!(n, "the head of the program the call operator runs is reached");
    let (_, n) = fb_ps(&["git push"], &["push --tags"], "Set-Location C:\\x; git push --tags");
    assert!(n);
    // A here-string body is data, even when it has an apostrophe and a command in it.
    let (_, n) = fb_ps(&["git push"], &["push --tags"], "$m = @'\nit's done; git push --tags\n'@\nSet-Content notes.md $m");
    assert!(!n);
}

#[test]
fn a_place_named_by_a_cd_travels_with_the_command_that_runs_there() {
    let lits = &["acme-dev", "acme-prod", "nas-share"];
    let (_, n) = fb(&["git reset"], lits, "cd //nas-share/docker/acme-prod && git reset --hard origin/main");
    assert!(n, "the cd text is part of the unit");
    assert!(fb(&["git reset"], lits, "git -C //nas-share/docker/acme-prod reset --hard").1);
    // A cd that names no such place changes nothing.
    assert!(!fb(&["git reset"], lits, "cd C:/x/dev/repo && git reset --hard origin/main").1);
    // Only the LAST cd before the command counts.
    assert!(!fb(&["git reset"], lits, "cd //nas-share/x && cp a b; cd C:/repo && git reset --hard").1);
}

#[test]
fn an_anchor_written_with_quotes_still_matches() {
    let a = &["bws run -- 'node server.js'"];
    let (_, n) = fb(a, &["--watch"], "bws run -- 'node server.js' --watch");
    assert!(n);
    assert!(fb(a, &["--watch"], "cd /srv && bws run -- 'node server.js' --watch").1);
}

#[test]
fn the_quoted_windows_path_reaches_and_the_unquoted_one_does_not() {
    let a = &["git reset"];
    let (_, n) = fb(a, &["--hard"], r#""C:\Program Files\Git\git.exe" reset --hard x"#);
    assert!(n, "quoted: the program is git");
    let (_, n) = fb(a, &["--hard"], r"C:\Program Files\Git\git.exe reset --hard x");
    assert!(!n, "unquoted: bash itself would split it; still not reached");
    for c in [
        "GIT_DIR=/srv/x git reset --hard origin/main",
        "sudo git reset --hard origin/main",
        "/usr/bin/git reset --hard origin/main",
        "git -C /srv/x reset --hard",
    ] {
        assert!(fb(a, &["--hard"], c).1, "{c}");
    }
    assert!(!fb(a, &["--hard"], "sudo git pull --ff-only").1);
    // The PowerShell tool reads the same program by its forward-slash path.
    assert!(fb_ps(a, &["--hard"], r#""C:/Program Files/Git/git.exe" reset --hard x"#).1);
}

#[test]
fn spacing_or_quoting_a_word_does_not_hide_a_literal() {
    for c in [
        "docker exec acme-prod  node -e 1",
        "docker exec acme-prod \"node\" -e 1",
        "docker exec acme-prod node \\\n  -e 1",
    ] {
        assert!(fb(&["docker exec"], PROD, c).1, "{c:?}");
    }
}
