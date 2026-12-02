use super::*;

/// The hook runs this on every shell call, on text nobody controls: no input,
/// however malformed (unclosed quotes, stray parentheses, heredocs with no
/// end, multi-byte characters next to operators), may make it panic. A fixed
/// pseudo-random corpus over the characters the scanner treats specially.
#[test]
fn the_scanner_never_panics_on_arbitrary_text() {
    let alphabet: Vec<char> = "\"'`$(){}[]<>|&;#\n\\ @-=*~!/:.acdegilnoprstu0129\u{e9}\u{2014}".chars().collect();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..20_000 {
        let len = (next() % 40) as usize;
        let text: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
        for d in [Dialect::Sh, Dialect::PowerShell] {
            for seg in segments(&text, d) {
                let _ = anchor_reaches("git push", &seg);
                let _ = anchor_reaches("a.exe x", &seg);
                let _ = literal_in(&seg, "--force");
                let _ = trigger_in_segment(&seg, "/thor*");
                let _ = is_pure_help_call("git", &seg);
            }
        }
        let _ = literal_at_boundary(&text, "a");
        let _ = trigger_in(&text, "e*");
    }
}

#[test]
fn a_redirect_is_not_a_word_and_is_recorded_with_its_producer() {
    let segs = segments("echo x > a.txt; : > b.txt; cat c >> d.txt; > e.txt; cmd 2>/dev/null 2>&1", Dialect::Sh);
    let shown: Vec<(Vec<String>, Vec<Redirect>)> = segs.iter().map(|s| (s.words.clone(), s.redirects.clone())).collect();
    let r = |t: &str, append: bool, producer: bool| Redirect { target: t.to_string(), append, producer };
    assert_eq!(shown[0], (s(&["echo", "x"]), vec![r("a.txt", false, true)]));
    assert_eq!(shown[1], (s(&[":"]), vec![r("b.txt", false, false)]));
    assert_eq!(shown[2], (s(&["cat", "c"]), vec![r("d.txt", true, true)]));
    assert_eq!(shown[3], (Vec::<String>::new(), vec![r("e.txt", false, false)]));
    assert_eq!(shown[4], (s(&["cmd"]), vec![r("/dev/null", false, true)]), "a file descriptor is never a word or a target");
}

/// RH1: the redirect that follows a closing `}` or `)` has a producer when
/// the group it closes ran a command, in both dialects.
#[test]
fn a_redirect_after_a_group_has_the_producer_of_the_group() {
    let redirects =
        |cmd: &str, d: Dialect| -> Vec<Redirect> { segments(cmd, d).into_iter().flat_map(|s| s.redirects).collect() };
    let r = |t: &str, producer: bool| vec![Redirect { target: t.to_string(), append: false, producer }];
    assert_eq!(redirects("{ cat n; } > f", Dialect::Sh), r("f", true));
    assert_eq!(redirects("( cat n ) > f", Dialect::Sh), r("f", true));
    assert_eq!(redirects("{ :; } > f", Dialect::Sh), r("f", false));
    assert_eq!(redirects("( : ) > f", Dialect::Sh), r("f", false));
    assert_eq!(redirects("{ cat n; }; > f", Dialect::Sh), r("f", false));
    assert_eq!(redirects("& { cat n } > f", Dialect::PowerShell), r("f", true));
    assert_eq!(redirects("(Get-Content n) > f", Dialect::PowerShell), r("f", true));
    assert_eq!(redirects("> f", Dialect::PowerShell), r("f", false));
}

// ------------------------------------------------------------ where reading stops

/// The measured exit: two thousand `$(` after a forbidden
/// command overflowed the hook's stack, the hook crashed, and a crashed hook
/// lets the call through. Nesting is now followed `MAX_NEST` deep, the call
/// is then also read flat, and the command beside the nest is refused
/// before it or after it, in every nesting form.
#[test]
fn a_deep_nest_never_crashes_and_the_command_beside_it_is_still_refused() {
    let bad = "docker exec acme-prod node -e 1";
    let n = 20_000;
    for (open, close) in [("$(", ")"), ("<(", ")"), ("\"$(", ")\"")] {
        let nest = format!(": {}{}", open.repeat(n), close.repeat(n));
        for cmd in [format!("{bad}; {nest}"), format!("{nest}; {bad}")] {
            assert!(fb(&["docker exec"], PROD, &cmd).1, "must be refused: {open} nest, {} bytes", cmd.len());
        }
    }
    let ps = format!("{bad}; {}{}", "$(".repeat(n), ")".repeat(n));
    assert!(fb_ps(&["docker exec"], PROD, &ps).1, "PowerShell subexpressions take the same road");
}

/// A command nested deeper than the reader descends is no way past a rule:
/// the call is then read flat as well, and the flat reading finds the
/// command wherever it stands. One level less is read in full, and gets no
/// flat reading at all.
#[test]
fn a_command_nested_past_the_depth_cap_is_read_flat_and_refused() {
    let bad = "docker exec acme-prod node -e 1";
    let deep = format!("x={}{bad}{}", "$(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
    assert!(fb(&["docker exec"], PROD, &deep).1, "{deep}");
    assert!(segments(&deep, Dialect::Sh).iter().any(|s| s.flat), "read flat as well");
    let hops = format!("{}{bad}", "ssh h ".repeat(MAX_DEPTH + 2));
    assert!(fb(&["docker exec"], PROD, &hops).1, "{hops}");
    // `docker exec` is itself a wrapper now: its own command is one level deeper, so the deepest
    // call that is still read in full sits one level higher than for a plain command.
    let inside = format!("x={}{bad}{}", "$(".repeat(MAX_DEPTH - 2), ")".repeat(MAX_DEPTH - 2));
    let segs = segments(&inside, Dialect::Sh);
    assert!(segs.iter().all(|s| !s.flat), "read in full: no flat reading");
    assert!(segs.iter().any(|s| s.head_text() == bad && s.depth == MAX_DEPTH - 2), "{segs:?}");
}

/// Only a call that could not be read in full is read flat: an ordinary
/// call is never refused on a word it merely mentions.
#[test]
fn an_ordinary_call_is_never_read_flat() {
    for cmd in ["echo \"docker exec acme-prod node -e\"", "git commit -m \"docker exec acme-prod node -e 1\""] {
        assert!(segments(cmd, Dialect::Sh).iter().all(|s| !s.flat), "{cmd}");
        assert!(!fb(&["docker exec"], PROD, cmd).1, "{cmd}");
    }
}

/// Reading costs time linear in the call's length. Before, twenty thousand
/// `$(:)` in a row took 15 seconds in the hook (each `$(` copied the whole
/// call), a line of unclosed `if`s searched the rest of the line once per
/// `if`, a long pipeline copied its whole text into every one of its
/// segments, and a chain of `cd a` built ever longer folder names - and a
/// call that runs the hook past its timeout goes through as surely as a
/// crash. Each shape here is about 160 KB; the bound is far above what a
/// linear reading takes, even in a debug build.
#[test]
fn reading_a_crafted_call_costs_time_linear_in_its_length() {
    let bad = "\ndocker exec acme-prod node -e 1";
    let shapes = [
        ("$(:)".repeat(40_000), Dialect::Sh),
        ("echo a | ".repeat(18_000), Dialect::Sh),
        ("if a; ".repeat(27_000), Dialect::Sh),
        ("for x in a; do ".repeat(10_000), Dialect::Sh),
        ("cd a && ".repeat(20_000), Dialect::Sh),
        ("cat <<E\nx\nE\n".repeat(14_000), Dialect::Sh),
        ("foreach ($x in $y) { ".repeat(8_000), Dialect::PowerShell),
        ("Get-Item a | ".repeat(12_000), Dialect::PowerShell),
    ];
    for (shape, d) in shapes {
        let cmd = format!("{shape}{bad}");
        let started = std::time::Instant::now();
        let refused = fb_in(&["docker exec"], PROD, &cmd, d).1;
        let spent = started.elapsed();
        assert!(refused, "the command after {:?}... must still be refused", &shape[..12]);
        assert!(spent < std::time::Duration::from_secs(5), "{:?}... took {spent:?}", &shape[..12]);
    }
}

/// A line of unclosed `if`s opens one group per `if`, all of them closing at
/// the line's end. Every command must not search the whole stack of open
/// groups for one closing right there, which cost the hook 12 seconds on a
/// 600 KB line; a closer now only searches when a group of its kind is open.
/// About 900 KB here; the bound is far above a linear reading, debug build
/// included.
#[test]
fn a_line_of_unclosed_openers_costs_no_search_per_command() {
    let cmd = format!("{}\ndocker exec acme-prod node -e 1", "if a; ".repeat(150_000));
    let started = std::time::Instant::now();
    assert!(fb(&["docker exec"], PROD, &cmd).1, "the command after the line must still be refused");
    let bound = std::time::Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 5 });
    assert!(started.elapsed() < bound, "took {:?}", started.elapsed());
}

/// Every line of a heredoc body must not be found by walking the call's
/// characters from the very start, so a call of many small heredocs cost
/// the square of its length. About 720 KB here; the bound is far above a
/// linear reading, debug build included.
#[test]
fn a_call_of_many_heredocs_is_read_in_one_pass() {
    let cmd = format!("{}docker exec acme-prod node -e 1", "cat <<E\nx\nE\n".repeat(60_000));
    let started = std::time::Instant::now();
    assert!(fb(&["docker exec"], PROD, &cmd).1, "the command after the heredocs must still be refused");
    let bound = std::time::Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 5 });
    assert!(started.elapsed() < bound, "took {:?}", started.elapsed());
}

// ------------------------------------------------------------ the folder
