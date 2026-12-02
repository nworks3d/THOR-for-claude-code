//! Asking whether an anchor reaches ANY of many calls through the index of their first words gives
//! the answer the plain scan over every call gives (`reaches_any` on each).

use model::shell::{reaches_any, segments, tool_segment, Dialect, ReachIndex, Segment};

fn calls() -> Vec<Vec<Segment>> {
    let mut calls: Vec<Vec<Segment>> = [
        "git push origin main",
        "GIT STATUS",
        "cd sub && git push --force origin main",
        "sudo -n docker ps",
        "FOO=bar make test",
        "C:\\tools\\Push.EXE --dry-run",
        "./scripts/Deploy.sh now",
        ".\\scripts\\deploy.sh now",
        "tools/push.mjs --all",
        "tools\\push.mjs --all",
        "ssh nas 'git push --force origin main'",
        "echo git push --force",
        "node ./tools/push.mjs",
        "serve --db x search --kind report",
        "backup.exe --list",
        "Stra\u{df}e build",
        "\u{212a}elvin go",
        "",
    ]
    .iter()
    .map(|text| segments(text, Dialect::Sh))
    .collect();
    calls.push(vec![tool_segment("Agent", "a brief")]);
    calls.push(vec![tool_segment("mcp__thor__lookup", "{}")]);
    calls
}

const ANCHORS: &[&str] = &[
    "git",
    "git push",
    "GIT push",
    "git push --force",
    "git status",
    "docker",
    "docker ps",
    "sudo",
    "make",
    "make test",
    "push.exe",
    "push.exe --dry-run",
    "backup",
    "backup.exe",
    "./scripts/deploy.sh",
    "scripts/deploy.sh",
    "scripts\\deploy.sh",
    "./tools/push.mjs",
    "tools/push.mjs",
    "tools\\push.mjs",
    "push.mjs",
    "node",
    "node tools/push.mjs",
    "serve",
    "serve --db x search",
    "ssh",
    "echo",
    "echo git push",
    "Agent",
    "agent",
    "mcp__thor__lookup",
    "git push && git status",
    "git push; ls",
    "$(git push)",
    "kelvin",
    "k",
    "stra\u{df}e",
    "STRASSE",
    "never-run-this",
    "",
    "   ",
];

#[test]
fn the_index_answers_what_the_scan_answers() {
    let calls = calls();
    let index = ReachIndex::new(calls.iter().map(Vec::as_slice));
    let mut reached = 0;
    for anchor in ANCHORS {
        let scanned = calls.iter().any(|segs| reaches_any(anchor, segs));
        assert_eq!(index.reaches_any(anchor, |n| calls[n].as_slice()), scanned, "anchor {anchor:?}");
        reached += usize::from(scanned);
    }
    assert!(reached > 10 && reached < ANCHORS.len() - 5, "the anchors must both reach and miss: {reached}");
}

#[test]
fn an_index_of_no_calls_reaches_nothing() {
    let none: Vec<Vec<Segment>> = Vec::new();
    let index = ReachIndex::new(none.iter().map(Vec::as_slice));
    assert!(!index.reaches_any("git", |n| none[n].as_slice()));
    assert!(!index.reaches_any("push.exe", |n| none[n].as_slice()));
}
