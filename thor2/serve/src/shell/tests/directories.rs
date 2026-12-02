use super::*;

/// A `cd` moves the folder of what follows only when it certainly ran and
/// took effect in this shell. The measured exit: `(cd../beta)
/// && git push` pushed from the session's folder but was judged as run in
/// beta, so the session's push ban only advised.
#[test]
fn a_cd_that_cannot_take_effect_never_moves_what_follows() {
    let beta = Some("../beta".to_string());
    for c in [
        "cd ../beta && git push",
        "cd ../beta; git push",
        "cd ../beta\ngit push",
        "(cd ../beta && git push)",
        "cd ../beta || exit 1; git push",
    ] {
        assert_eq!(push_dirs(c), (beta.clone(), beta.clone()), "certain: {c}");
    }
    // A subshell of its own: no effect after it at all.
    for c in [
        "(cd ../beta) && git push",
        "(cd ../beta && ls); git push origin main",
        "cd ../beta | cat; git push",
        "cd ../beta & git push",
    ] {
        assert_eq!(push_dirs(c), (None, None), "no effect: {c}");
    }
    // It may not have run: the folder stays, and a write is judged in both.
    for c in [
        "false && cd ../beta; git push",
        "false && cd ../beta || git push",
        "if false; then cd ../beta; fi; git push",
        "for d in a; do cd ../beta; done; git push",
        "{ cd ../beta; }; git push",
    ] {
        assert_eq!(push_dirs(c), (None, beta.clone()), "may not have run: {c}");
    }
    // In PowerShell `( )` is no subshell: the cd holds after it.
    let segs = segments("(cd ../beta); git push", Dialect::PowerShell);
    assert_eq!(segs.last().map(|s| s.dir.as_deref().map(str::to_string)), Some(beta));
}

/// The place a `cd` names travels with the commands that run there - into a
/// wrapper too - and ends with the subshell it was typed in (the measured
/// false block: `(cd //nas-share/... && ls) && git reset --hard` was refused
/// by a place rule although the reset runs outside the share).
#[test]
fn the_place_a_cd_names_travels_into_wrappers_and_ends_with_its_subshell() {
    let lits = &["acme-prod", "nas-share"];
    for c in [
        "cd //nas-share/docker/acme-prod && bash -c 'git reset --hard origin/main'",
        "cd //nas-share/docker/acme-prod && x=$(git reset --hard origin/main)",
        "cd //nas-share/docker/acme-prod && bash <<'EOF'\ngit reset --hard origin/main\nEOF",
        "cd //nas-share/docker/acme-prod\ngit reset --hard origin/main",
    ] {
        assert!(fb(&["git reset"], lits, c).1, "must be refused: {c}");
    }
    for c in [
        "(cd //nas-share/docker/acme-prod && ls) && git reset --hard origin/main",
        "cd //nas-share/docker/acme-prod | cat; git reset --hard origin/main",
        "cd //nas-share/docker/acme-prod && ssh nas 'git reset --hard origin/main'",
    ] {
        assert!(!fb(&["git reset"], lits, c).1, "must pass: {c}");
    }
}

/// sh's `$'...'` quoting: a backslash escapes the quote inside it. Read as
/// two plain quotes, `$'it\'s'` opened a string that is not there and hid
/// the command after it.
#[test]
fn ansi_c_quoting_hides_no_command() {
    assert!(fb(&["docker exec"], PROD, "echo $'it\\'s'; docker exec acme-prod node -e 1; echo 'x'").1);
    assert!(!fb(&["docker exec"], PROD, "echo $'docker exec acme-prod node -e 1\\n'").1);
    assert_eq!(segments("echo $'a\\'b' c", Dialect::Sh)[0].words, s(&["echo", "a'b", "c"]));
}

/// A chain of `cd`s is followed to `MAX_DIR_TEXT` bytes; past that its
/// folder is one no reader resolves (so its segments keep the session's
/// project), and no chain builds ever longer folder names.
#[test]
fn a_cd_chain_past_the_length_cap_names_no_folder() {
    let c = format!("{}ls", "cd abcdefgh && ".repeat(MAX_DIR_TEXT / 8));
    let segs = segments(&c, Dialect::Sh);
    let last = segs.last().expect("segments");
    assert_eq!(last.head_text(), "ls");
    assert!(last.dir.as_deref().is_some_and(|d| d.contains('$')), "{:?}", last.dir);
    assert_eq!(segments("cd a && cd b && ls", Dialect::Sh)[2].dir.as_deref(), Some("a/b"));
}

// ------------------------------------------------------------ a cd the shell refuses

/// A `cd` the shell refuses moves nothing, as in the shell itself - each
/// form measured against Git Bash 5.3 and Windows PowerShell 5.1
/// The measured exit: `cd ../beta extra; git push` was judged
/// as run in beta, while bash refused the `cd` ("too many arguments") and
/// pushed from the session's folder.
#[test]
fn a_cd_the_shell_refuses_moves_nothing() {
    let beta = Some("../beta".to_string());
    for c in [
        "cd ../beta extra; git push",
        "cd -x ../beta; git push",
        "cd -Lx ../beta; git push",
        "cd -@ ../beta; git push",
        "cd ../beta --; git push",
        "cd ''; git push",
        "pushd ../beta extra; git push",
        "pushd -x ../beta; git push",
        "pushd +x; git push",
        "pushd -n; git push",
        "pushd ''; git push",
        // Not the shell's own cd at all: bash has no chdir, sl or
        // Set-Location, and a prefix or a folder runs a program of that name.
        "chdir ../beta; git push",
        "sl ../beta; git push",
        "Set-Location ../beta; git push",
        "sudo cd ../beta; git push",
        "env cd ../beta; git push",
        "nohup cd ../beta; git push",
        "/usr/bin/cd ../beta; git push",
    ] {
        assert_eq!(push_dirs_in(c, Dialect::Sh), (None, None), "moves nothing: {c}");
    }
    for c in [
        "cd ../beta; git push",
        "cd -P ../beta; git push",
        "cd -LP ../beta; git push",
        "cd -e ../beta; git push",
        "cd -L -P ../beta; git push",
        "cd -- ../beta; git push",
        "command cd ../beta; git push",
        "builtin cd ../beta; git push",
        "X=1 cd ../beta; git push",
        "pushd ../beta; git push",
        "pushd -- ../beta; git push",
    ] {
        assert_eq!(push_dirs_in(c, Dialect::Sh), (beta.clone(), beta.clone()), "moves: {c}");
    }
    for c in [
        "Set-Location ../beta extra; git push",
        "Set-Location -x ../beta; git push",
        "Set-Location -Pa ../beta; git push",
        "Set-Location -P ../beta; git push",
        "Set-Location -e Stop ../beta; git push",
        "Set-Location -StackName s ../beta; git push",
        "Set-Location -UseTransaction ../beta; git push",
        "cd -Path ../beta extra; git push",
        "cd -LiteralPath ../beta -Path ../alpha; git push",
        "pushd ../beta extra; git push",
        "Set-Location -Path; git push",
    ] {
        assert_eq!(push_dirs_in(c, Dialect::PowerShell), (None, None), "moves nothing: {c}");
    }
    for c in [
        "Set-Location ../beta; git push",
        "Set-Location -Path ../beta; git push",
        "Set-Location -Pat ../beta; git push",
        "Set-Location -Li ../beta; git push",
        "Set-Location -PSPath ../beta; git push",
        "Set-Location -PassThru ../beta; git push",
        "Set-Location -Verbose ../beta; git push",
        "Set-Location -Verb ../beta; git push",
        "Set-Location -ea Stop ../beta; git push",
        "Set-Location -ErrorAction:Stop ../beta; git push",
        "Set-Location -OutB 1 ../beta; git push",
        "Set-Location -Verbose:$false ../beta; git push",
        "Set-Location -Path:../beta; git push",
        "Set-Location -- ../beta; git push",
        "Set-Location ../beta --; git push",
        "cd ../beta -PassThru; git push",
        "chdir ../beta; git push",
        "sl ../beta; git push",
        "Microsoft.PowerShell.Management\\Set-Location ../beta; git push",
        "pushd ../beta; git push",
    ] {
        assert_eq!(push_dirs_in(c, Dialect::PowerShell), (beta.clone(), beta.clone()), "moves: {c}");
    }
}

/// The directory stack, as bash and PowerShell keep it: `pushd -n` and
/// `popd -n` leave the folder, a bare `pushd` swaps in sh and saves in
/// PowerShell, and a rotation or a named stack leaves a folder no reader
/// resolves - never one this reader only guessed.
#[test]
fn the_directory_stack_is_followed_as_the_shell_keeps_it() {
    let beta = Some("../beta".to_string());
    let unknown = Some(UNKNOWN_DIR.to_string());
    let sh = |c: &str| push_dirs_in(c, Dialect::Sh).0;
    assert_eq!(sh("pushd ../beta; popd -n; git push"), beta, "popd -n keeps the folder");
    assert_eq!(sh("pushd ../beta; popd extra; git push"), beta, "a popd bash refuses keeps the folder");
    assert_eq!(sh("pushd ../beta; popd -- x; git push"), None, "after -- bash reads nothing more");
    assert_eq!(sh("pushd -n ../beta; git push"), None, "pushd -n does not move");
    assert_eq!(sh("cd ../beta; pushd .; pushd -n ../alpha; popd; git push"), unknown, "what pushd -n saved is no known folder");
    assert_eq!(sh("pushd ../beta; pushd; git push"), None, "a bare pushd swaps back");
    assert_eq!(sh("pushd ../beta; pushd; popd; git push"), beta);
    assert_eq!(sh("pushd ../beta; pushd +1; git push"), unknown, "a rotation");
    assert_eq!(sh("pushd ../beta; pushd +1; popd; git push"), unknown, "and after it");
    assert_eq!(sh("pushd ../beta; popd +0; git push"), unknown);
    let ps = |c: &str| push_dirs_in(c, Dialect::PowerShell).0;
    assert_eq!(ps("cd ../beta; pushd; cd ../gamma; popd; git push"), beta, "a bare pushd saves the folder");
    assert_eq!(ps("pushd ../beta; popd extra; git push"), beta, "a popd PowerShell refuses keeps the folder");
    assert_eq!(ps("pushd ../beta; popd -StackName s; git push"), unknown, "a named stack");
    assert_eq!(ps("pushd -StackName s ../beta; git push"), unknown, "a named stack");
    assert_eq!(ps("pushd ../beta; Pop-Location; git push"), None);
}

/// The repository git acts on decides the folder, never its work tree:
/// `git --work-tree=../beta push` pushes the repository of the folder it
/// runs in (`git rev-parse --git-dir` says so).
#[test]
fn the_repository_decides_the_folder_never_the_work_tree() {
    let dir = |c: &str| push_dirs_in(c, Dialect::Sh).0;
    assert_eq!(dir("git --work-tree=../beta push"), None);
    assert_eq!(dir("git --work-tree ../beta push"), None);
    assert_eq!(dir("GIT_WORK_TREE=../beta git push"), None);
    assert_eq!(dir("cd ../beta && git --work-tree=../alpha push").as_deref(), Some("../beta"));
    assert_eq!(dir("git --git-dir=.git --work-tree=../beta push").as_deref(), Some(".git"));
    assert_eq!(dir("git -C ../beta --work-tree=../gamma push").as_deref(), Some("../beta"));
    assert_eq!(dir("GIT_DIR=../beta/.git GIT_WORK_TREE=. git push").as_deref(), Some("../beta/.git"));
    assert_eq!(dir("GIT_DIR=../gamma/.git git --git-dir=../beta/.git push").as_deref(), Some("../beta/.git"), "the option wins");
    let segs = segments("git --work-tree=../beta --git-dir ../beta/.git push --force", Dialect::Sh);
    assert_eq!(segs[0].head_text(), "git push --force", "git's own options still leave the head");
}

// ------------------------------------------------------------ arithmetic

/// Arithmetic is read as bash reads it (each form measured against Git Bash
/// 5.3): a `<<` in `((...))`, `$[...]`, `for ((...))` or
/// `$((...))` is a shift, never a heredoc, so every line after it is still a
/// command; a `$(...)` or backtick command inside arithmetic still runs;
/// and `((cmd) )` and `$((cmd) )` are commands, as bash runs them.
#[test]
fn arithmetic_hides_no_command() {
    let bad = "docker exec acme-prod node -e 1";
    for c in [
        format!("(( x = 1 << 2 ))\n{bad}"),
        format!("((x=1<<2)); {bad}"),
        format!("echo $[1<<2]\n{bad}"),
        format!("for ((i=0; i<<1; i++)); do :; done\n{bad}"),
        format!("if ((1<<2)); then :; fi\n{bad}"),
        format!("while (( i << 1 )); do :; done\n{bad}"),
        format!("echo $((1<<2))\n{bad}"),
        format!("echo \"$((1<<2))\"\n{bad}"),
        format!("(( $({bad}) ))"),
        format!("(( x = $({bad}) << 2 ))"),
        format!("echo $(( $({bad}) + 1 ))"),
        format!("echo $[ $({bad}) + 1 ]"),
        format!("(( `{bad}` ))"),
        format!("(( \"$({bad})\" ))"),
        format!("echo $(( $(( $({bad}) )) ))"),
        format!("(({bad}) )"),
        format!("echo $(({bad}) )"),
    ] {
        assert!(fb(&["docker exec"], PROD, &c).1, "must be refused: {c:?}");
    }
    // Arithmetic is data: what it merely holds runs nowhere, and bash
    // refuses `((docker exec ...))` as an arithmetic error.
    for c in [format!("(({bad}))"), format!("echo $(({bad}))"), format!("echo $[{bad}]"), "(( x << 2 ))".to_string()] {
        assert!(!fb(&["docker exec"], PROD, &c).1, "must pass: {c:?}");
    }
    assert_eq!(segments("(( x = 1 << 2 ))\nls", Dialect::Sh).last().map(|s| s.head_text()), Some("ls".to_string()));
}

/// Deciding whether `((` is arithmetic reads ahead to its matching `)`, and
/// a nested command read ahead is met again after it: each is found once per
/// text, so a run of `((` or a nest of `$((` never reads the same text again
/// at every step. About 200 KB each; the bound is far above a linear
/// reading, debug build included.
#[test]
fn deciding_what_is_arithmetic_costs_time_linear_in_the_call() {
    let bad = "\ndocker exec acme-prod node -e 1";
    let shapes = [
        format!("{}x{}", "(".repeat(60_000), " )".repeat(60_000)),
        format!("{}x{}", "((".repeat(40_000), ") ".repeat(80_000)),
        "((x) ".repeat(40_000),
        format!(": {}{}", "$((".repeat(30_000), ") )".repeat(30_000)),
        format!(": {}{}", "$( (( ".repeat(20_000), " )) )".repeat(20_000)),
        format!(": {}", "$[".repeat(60_000)),
    ];
    for shape in shapes {
        let cmd = format!("{shape}{bad}");
        let started = std::time::Instant::now();
        let refused = fb(&["docker exec"], PROD, &cmd).1;
        let spent = started.elapsed();
        assert!(refused, "the command after {:?}... must still be refused", &shape[..12]);
        let bound = std::time::Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 5 });
        assert!(spent < bound, "{:?}... took {spent:?}", &shape[..12]);
    }
}

// ------------------------------------------------------------ memory

/// A folder is shared, never copied: every segment in the same folder, and
/// every group saved open around it, holds one copy of it. The measured
/// exit: a 200 KB `cd` before ten thousand open `(` cost the
/// hook 1.9 GB (a 1 KiB `pushd` stack 4 GB), and under a memory cap the
/// hook aborted with no decision - a crashed hook lets the call through.
#[test]
fn a_folder_is_shared_by_every_segment_never_copied() {
    let long = format!("cd /{}", "a".repeat(900));
    let segs = segments(&format!("{long}; ( : ); {{ :; }}; :; x=$(:)"), Dialect::Sh);
    let dirs: Vec<&std::sync::Arc<str>> = segs.iter().filter(|s| s.head_text() == ":").filter_map(|s| s.dir.as_ref()).collect();
    assert_eq!(dirs.len(), 4, "{segs:?}");
    assert!(dirs.iter().all(|d| std::sync::Arc::ptr_eq(d, dirs[0])), "one copy of the folder for every segment");
    let any: Vec<&std::sync::Arc<str>> = segs.iter().filter_map(|s| s.any_cd_dir.as_ref()).collect();
    assert!(any.iter().all(|d| std::sync::Arc::ptr_eq(d, dirs[0])), "the any-cd folder is the same copy");
}

/// A stack of three hundred thousand `pushd`s is dropped frame by frame:
/// dropped by recursion it overflowed the stack, and a crashed hook lets
/// the call through.
#[test]
fn a_deep_directory_stack_never_crashes_the_reader() {
    let cmd = format!("{}docker exec acme-prod node -e 1", "pushd /x; ".repeat(300_000));
    assert!(fb(&["docker exec"], PROD, &cmd).1);
}

// ------------------------------------------------ PowerShell paren groups
