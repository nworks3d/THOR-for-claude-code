use super::*;

#[test]
fn z4_red_prod_container_code_in_every_compound_shape() {
    let cases = [
        // (command, refused by HEAD today)
        ("docker exec acme-prod node -e \"1\"", true),
        ("cd /srv && docker exec acme-prod node -e \"1\"", false),
        ("docker ps; docker exec acme-prod node -e \"1\"", false),
        ("cd /srv\ndocker exec acme-prod node -e \"1\"", false),
        ("echo x | docker exec -i acme-prod node -e \"1\"", false),
        ("ssh nas \"docker exec acme-prod node -e 'console.log(1)'\"", false),
        ("ssh -p 2222 admin@nas 'sudo docker exec acme-prod node -e \"1\"'", false),
        ("bash -c \"docker exec acme-prod node -e 1\"", false),
        ("bash -lc 'cd /x && docker exec acme-prod node -e 1'", false),
        ("ssh nas bash -s <<'EOF'\ncd /srv\ndocker exec acme-prod node -e 1\nEOF", false),
        ("x=$(docker exec acme-prod node -e 1)", false),
        ("sudo -u root docker exec acme-prod node -e 1", false),
        ("if docker exec acme-prod node -e 1; then echo ok; fi", false),
        ("(cd /srv && docker exec acme-prod node -e 1)", false),
        ("timeout 30 docker exec acme-prod node -e 1", false),
    ];
    for (cmd, today) in cases {
        let (o, n) = fb(&["docker exec"], PROD, cmd);
        assert_eq!(o, today, "HEAD today for {cmd:?}");
        assert!(n, "must be refused: {cmd:?}");
    }
}

#[test]
fn z4_green_mentions_and_other_containers_pass() {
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
fn z4_red_attribution_in_the_real_commit_shapes() {
    let cases = [
        ("git commit -m \"x\n\nCo-Authored-By: C <n@a.com>\"", true),
        ("git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3)\n\nCo-Authored-By: C\nEOF\n)\"", false),
        ("git add . && git commit -F - <<'EOF'\nfix\n\nCo-Authored-By: C\nEOF", false),
        ("cd repo && gh pr create --title t --body \"Generated with X\"", false),
        ("printf 'fix\\n\\nCo-Authored-By: C' | git commit -F -", false),
    ];
    for (cmd, today) in cases {
        let (o, n) = fb(&["git commit", "gh pr create"], ATTR, cmd);
        assert_eq!(o, today, "HEAD today for {cmd:?}");
        assert!(n, "must be refused: {cmd:?}");
    }
}

#[test]
fn z4_green_attribution_mentions_pass_and_one_false_block_of_today_goes_away() {
    for cmd in [
        "git add -A && git commit -m \"fix: parser\"",
        "git log --grep \"Co-Authored-By\"",
        "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3)\nEOF\n)\" && git push",
    ] {
        assert!(!fb(&["git commit", "gh pr create"], ATTR, cmd).1, "must pass: {cmd:?}");
    }
    // HEAD refuses this today (the literal sits in a later, separate command);
    // the pipeline unit lets it through.
    let (o, n) = fb(&["git commit"], ATTR, "git commit -m \"fix\" && git log -1 --format=%B | grep -c \"Co-Authored-By\"");
    assert!(o && !n);
}

#[test]
fn z4_the_commit_heredoc_does_not_swallow_the_push_after_it() {
    let cmd = "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3\nEOF\n)\" && git push --tags";
    let (o, n) = fb(&["git push"], &["push --tags"], cmd);
    assert!(!o && n, "the push after the commit heredoc is its own segment");
}

#[test]
fn z4_loop_rule_keeps_its_reach_and_gains_the_compound_shape() {
    let a = &["until", "while", "for"];
    for (cmd, today) in [
        ("while true; do ssh nas uptime; sleep 5; done", true),
        ("for i in 1 2 3; do ssh nas \"ls /srv\"; done", true),
        ("cd /x && until ssh nas test -f /x; do sleep 2; done", false),
    ] {
        let (o, n) = fb(a, &["ssh"], cmd);
        assert_eq!(o, today, "{cmd:?}");
        assert!(n, "must be refused: {cmd:?}");
    }
    for cmd in ["for f in *.log; do grep -c ERR \"$f\"; done", "ssh nas uptime", "echo \"while true; do ssh nas; done\""] {
        assert!(!fb(a, &["ssh"], cmd).1, "must pass: {cmd:?}");
    }
    // HEAD refuses a single ssh that merely FOLLOWS a loop (the literal is
    // looked for in the whole line); the loop unit now ends at its `done`.
    let (o, n) = fb(a, &["ssh"], "for f in a b; do echo $f; done; ssh nas uptime");
    assert!(o && !n);
    // Nested loops still close at the right `done`.
    assert!(fb(a, &["ssh"], "for h in a b; do for i in 1 2; do echo $i; done; ssh $h uptime; done").1);
    // PowerShell: the body is the braces.
    assert!(fb_ps(a, &["ssh"], "while ($true) { ssh nas uptime; Start-Sleep 5 }").1);
    assert!(!fb_ps(a, &["ssh"], "foreach ($f in $files) { Get-Item $f }; ssh nas uptime").1);
}

#[test]
fn z4_requires_reaches_the_compound_and_ssh_shapes() {
    let a = &["docker exec acme-prod"];
    let w = "docker exec acme-prod";
    for (cmd, today) in [
        ("docker exec acme-prod ls /app", true),
        ("ssh nas \"docker exec acme-prod ls /app\"", false),
        ("cd x && docker exec acme-prod ls", false),
    ] {
        let (o, n) = rq(a, w, &["go-owner"], cmd);
        assert_eq!(o, today, "{cmd:?}");
        assert!(n, "must be refused: {cmd:?}");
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
fn z4_existing_inner_trigger_tests_still_hold() {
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

/// The measured misses, and the corrected diagnosis: HEAD DOES find '/thor'
/// inside an argument, at a path separator; it is the character AFTER the
/// trigger ('-', '_', '.', a letter or a digit) that hides it. The token
/// boundaries keep that decision, and the star is the one way to ask for a
/// prefix.
#[test]
fn z6_today_the_trigger_is_blind_to_a_name_that_continues_after_it() {
    let a = &["mkdir"];
    let r = &["thor2", "scratchpad"];
    assert!(rq(a, "/thor", r, "mkdir /thor").0);
    assert!(rq(a, "/thor", r, "mkdir /c/x/thor/y").0, "inside an argument, at a separator: found today");
    for cmd in ["mkdir /thor-probe-eval", "mkdir foo /thor-x", "mkdir /c/Users/dev/AppData/Local/Temp/thor-probe-eval", "mkdir Temp/thor-probe-eval"] {
        assert!(!rq(a, "/thor", r, cmd).0, "HEAD misses {cmd:?}");
        assert!(!rq(a, "/thor", r, cmd).1, "without a star the boundaries keep missing it: {cmd:?}");
    }
    assert!(rq(a, "/thor", r, "mkdir /c/x/thor/y").1, "and keep finding it at a separator");
}

#[test]
fn z6_red_and_green_for_a_prefix_trigger() {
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
    let (o, n) = fb_ps(&["tool import", "tool.exe import"], &["tool import", "tool.exe import"], "cd C:\\x; & \"C:\\bin\\tool.exe\" import --all");
    assert!(!o && n, "HEAD misses the call operator; the head of the called program reaches it now");
    let (_, n) = fb_ps(&["git push"], &["push --tags"], "Set-Location C:\\x; git push --tags");
    assert!(n);
    // A here-string body is data, even when it has an apostrophe and a command in it.
    let (_, n) = fb_ps(&["git push"], &["push --tags"], "$m = @'\nit's done; git push --tags\n'@\nSet-Content notes.md $m");
    assert!(!n);
}

#[test]
fn a_place_named_by_a_cd_travels_with_the_command_that_runs_there() {
    let lits = &["acme-dev", "acme-prod", "nas-share"];
    let (o, n) = fb(&["git reset"], lits, "cd //nas-share/docker/acme-prod && git reset --hard origin/main");
    assert!(!o && n, "HEAD misses it; the cd text is part of the unit");
    assert!(fb(&["git reset"], lits, "git -C //nas-share/docker/acme-prod reset --hard").1);
    // A cd that names no such place changes nothing.
    assert!(!fb(&["git reset"], lits, "cd C:/x/dev/repo && git reset --hard origin/main").1);
    // Only the LAST cd before the command counts.
    assert!(!fb(&["git reset"], lits, "cd //nas-share/x && cp a b; cd C:/repo && git reset --hard").1);
}

#[test]
fn an_anchor_written_with_quotes_still_matches_as_it_does_today() {
    let a = &["bws run -- 'node server.js'"];
    let (o, n) = fb(a, &["--watch"], "bws run -- 'node server.js' --watch");
    assert!(o && n);
    assert!(fb(a, &["--watch"], "cd /srv && bws run -- 'node server.js' --watch").1);
}

#[test]
fn the_quoted_windows_path_now_reaches_and_the_unquoted_one_still_does_not() {
    let a = &["git reset"];
    let (o, n) = fb(a, &["--hard"], r#""C:\Program Files\Git\git.exe" reset --hard x"#);
    assert!(!o && n, "quoted: the program is git; HEAD misses it");
    let (o, n) = fb(a, &["--hard"], r"C:\Program Files\Git\git.exe reset --hard x");
    assert!(!o && !n, "unquoted: bash itself would split it; still not reached");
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

// ------------------------------------------------------------ token boundaries
