//! THE STRUCTURE GATE. Behaviour tests never see how code is laid out, so a copy of an
//! existing helper, a comment that tells the story of a defect or a stray typographic
//! character passes every one of them. This gate walks the sources and fails with the
//! file, the line and the fix.
//!
//! Checks: (a) no history comment, (b) no forbidden typographic character in any
//! tracked text file, (c) no unfinished-work marker in a comment, (d) the shared
//! helpers are the only home of the no-window flag and of the memory-name fallback,
//! (e) every helper `ARCHITECTURE.md` names exists, (f) no Rust file is longer than
//! 800 lines. Each check has a unit test that feeds it a bad sample and expects a
//! refusal, so a check cannot go quietly blind.
//!
//! No allow list: the code is fixed instead. The exemptions are this file, which has
//! to spell the forbidden patterns out to look for them (`THE_GATE_ITSELF`), and the
//! length check's own list (`LONG_FILE_ALLOWANCES`), which is empty and would hold a
//! file only with a written reason.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const THE_GATE_ITSELF: &str = "ops/tests/structure_gate.rs";

/// The longest a Rust file may be: past it a file holds more than one responsibility.
const MAX_FILE_LINES: usize = 800;

/// Files allowed above `MAX_FILE_LINES`, each as (path, the reason it cannot be split).
/// Empty: a long file is split by responsibility instead.
const LONG_FILE_ALLOWANCES: &[(&str, &str)] = &[];

/// Deliberate examples of a path that does not exist, each as (file, the path it names).
/// Empty: a comment or a document names a real file, or none.
const EXAMPLE_PATHS: &[(&str, &str)] = &[];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("ops sits in the workspace").to_path_buf()
}

fn repo_root() -> PathBuf {
    workspace().parent().expect("the workspace sits in the repository").to_path_buf()
}

fn walk(dir: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != ".git" && name != "node_modules" {
                walk(&path, extensions, out);
            }
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e)) {
            out.push(path);
        }
    }
}

/// The Rust sources of the workspace that belong to the repository: a file git ignores (a local
/// scratch or evaluation folder) is not the code this gate guards.
fn rust_sources() -> Vec<PathBuf> {
    let workspace = workspace();
    let mut out: Vec<PathBuf> = text_files()
        .into_iter()
        .filter(|p| p.starts_with(&workspace) && p.extension().and_then(|e| e.to_str()) == Some("rs"))
        .collect();
    out.sort();
    assert!(out.iter().any(|p| p.ends_with("ops/tests/structure_gate.rs")), "the walker found no Rust sources under {}", workspace.display());
    out
}

/// The text of a file the gate reads; a file that cannot be read is a failure, never an empty file.
fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The text files of the repository: what git tracks plus new files it does not ignore, else
/// every such file on disk.
fn text_files() -> Vec<PathBuf> {
    let extensions = ["rs", "md", "ps1", "sh", "toml", "json"];
    let mut command = std::process::Command::new("git");
    command.args(["ls-files", "--cached", "--others", "--exclude-standard"]).current_dir(repo_root());
    thor_core::process::without_console_window(&mut command);
    if let Ok(output) = command.output() {
        if output.status.success() {
            let files: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| repo_root().join(line))
                .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e)) && p.is_file())
                .collect();
            if !files.is_empty() {
                return files;
            }
        }
    }
    let mut out = Vec::new();
    walk(&repo_root(), &extensions, &mut out);
    assert!(!out.is_empty(), "the walker found no text files under {}", repo_root().display());
    out
}

fn shown(path: &Path) -> String {
    let relative = path.strip_prefix(repo_root()).unwrap_or(path);
    relative.to_string_lossy().replace('\\', "/")
}

fn is_the_gate(path: &Path) -> bool {
    shown(path).ends_with(THE_GATE_ITSELF)
}

/// Every line comment of a Rust source: its 1-based line and its text from the slashes on.
/// Strings (also raw and multi-line ones), character literals and block comments are
/// stepped over, so a `//` inside a string is no comment.
fn line_comments(source: &str) -> Vec<(usize, String)> {
    let c: Vec<char> = source.chars().collect();
    let n = c.len();
    let (mut i, mut line) = (0, 1);
    let mut out = Vec::new();
    while i < n {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            let mut j = i;
            while j < n && c[j] != '\n' {
                j += 1;
            }
            out.push((line, c[i..j].iter().collect()));
            i = j;
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    if c[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
        } else if ch == 'r' && (i == 0 || !(c[i - 1].is_alphanumeric() || c[i - 1] == '_')) && raw_string_start(&c, i).is_some() {
            let (hashes, open) = raw_string_start(&c, i).unwrap_or((0, i));
            let mut k = open + 1;
            while k < n && !(c[k] == '"' && (0..hashes).all(|x| c.get(k + 1 + x) == Some(&'#'))) {
                if c[k] == '\n' {
                    line += 1;
                }
                k += 1;
            }
            i = (k + 1 + hashes).min(n);
        } else if ch == '"' {
            let mut j = i + 1;
            while j < n && c[j] != '"' {
                if c[j] == '\\' {
                    j += 1;
                }
                if j < n && c[j] == '\n' {
                    line += 1;
                }
                j += 1;
            }
            i = j + 1;
        } else if ch == '\'' {
            if c.get(i + 1) == Some(&'\\') {
                let mut j = i + 3;
                while j < n && c[j] != '\'' {
                    j += 1;
                }
                i = j + 1;
            } else if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// `r"`, `r#"`, ... at `i`: the number of hashes and where the opening quote is.
fn raw_string_start(c: &[char], i: usize) -> Option<(usize, usize)> {
    let mut j = i + 1;
    let mut hashes = 0;
    while c.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    (c.get(j) == Some(&'"')).then_some((hashes, j))
}

struct Finding {
    file: String,
    line: usize,
    what: String,
}

fn refuse(check: &str, fix: &str, findings: &[Finding]) {
    if findings.is_empty() {
        return;
    }
    let list: Vec<String> = findings.iter().map(|f| format!("  {}:{}: {}", f.file, f.line, f.what)).collect();
    panic!("structure gate, {check}: {} finding(s).\nFix: {fix}\n{}", findings.len(), list.join("\n"));
}

fn without_code_spans(text: &str) -> String {
    static SPAN: OnceLock<Regex> = OnceLock::new();
    SPAN.get_or_init(|| Regex::new("`[^`]*`").expect("a valid pattern")).replace_all(text, "").into_owned()
}

/// The history stories a comment must not tell: a date, a "since <year>", an audit label,
/// a defect label, "used to", a numbered label such as (4.8), a step number, a count of
/// rewrites, a build brief, a "Before," or "The first version" opening, a release number
/// told as a story ("printed 2.5.0") and an owner's ruling quoted as the reason.
fn history_in_comment(text: &str) -> Option<&'static str> {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        let sources: [(&str, &str); 14] = [
            (r"(?:^|[^\w-])20\d\d-[01]\d-[0-3]\d(?:$|[^\w-])", "a date"),
            (r"\b(?:Until|Since|until|since) 20\d\d", "a \"since <year>\" story"),
            (r"audit of|\baudit \d", "an audit label"),
            (r"THE (?:DEFECT|HOLE|HANG|FALSE BLOCK|ASYMMETRY|BUG) (?:THIS|THESE)", "a defect label"),
            (r"(?i)\bused to\b", "\"used to\""),
            (r"\(\d{1,2}\.\d{1,2}\)", "a numbered label"),
            (r"(?i)\bstep \d+\b", "a step number"),
            (r"\bREWRIT(?:E|TEN)\b", "a count of rewrites"),
            (r"(?i)\brewritten (?:once|twice|\w+ times)\b", "a count of rewrites"),
            (r"(?i)\bbuild brief\b", "a build brief"),
            (r"\bBefore,|\bOPTION\d", "a \"before\" story"),
            (r"(?i)\bthe first version\b", "a \"first version\" story"),
            (r"(?i)\b(?:printed|printing|reported|reporting|introduced in|added in|since|until) v?\d+\.\d+\.\d+", "a version-number story"),
            (r"\(the owner'?s (?:ruling|decision|call|go)\)", "an owner's ruling as the reason"),
        ];
        sources.iter().map(|(pattern, what)| (Regex::new(pattern).expect("a valid pattern"), *what)).collect()
    });
    let plain = without_code_spans(text);
    patterns.iter().find(|(pattern, _)| pattern.is_match(&plain)).map(|(_, what)| *what)
}

fn history_findings(file: &str, source: &str) -> Vec<Finding> {
    line_comments(source)
        .into_iter()
        .filter_map(|(line, text)| history_in_comment(&text).map(|what| Finding { file: file.to_string(), line, what: format!("{what}: {}", text.trim()) }))
        .collect()
}

/// Typographic characters that must be written as a plain hyphen, straight quotes or three dots.
fn forbidden_glyph(ch: char) -> bool {
    matches!(ch, '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}' | '\u{2026}')
}

fn glyph_findings(file: &str, text: &str) -> Vec<Finding> {
    text.lines()
        .enumerate()
        .filter_map(|(at, line)| {
            line.chars().find(|c| forbidden_glyph(*c)).map(|c| Finding { file: file.to_string(), line: at + 1, what: format!("the character U+{:04X}", c as u32) })
        })
        .collect()
}

fn unfinished_findings(file: &str, source: &str) -> Vec<Finding> {
    let pattern = Regex::new(r"\bTODO\b|\bFIXME\b|(?i:known limitation)|(?i:\bfor now\b)").expect("a valid pattern");
    line_comments(source)
        .into_iter()
        .filter(|(_, text)| pattern.is_match(&without_code_spans(text)))
        .map(|(line, text)| Finding { file: file.to_string(), line, what: format!("an unfinished-work marker: {}", text.trim()) })
        .collect()
}

/// The shared helpers own two details; a second copy elsewhere is a duplicate.
fn duplicate_findings(file: &str, source: &str) -> Vec<Finding> {
    let owned: [(&str, &str, &str); 3] = [
        ("core/src/process.rs", "0x0800_0000", "the no-window flag: call thor_core::process::without_console_window"),
        ("core/src/process.rs", "0x08000000", "the no-window flag: call thor_core::process::without_console_window"),
        ("core/src/sidecar.rs", "unwrap_or(\"thor.db\")", "the memory-name fallback: call thor_core::sidecar::beside or named_after"),
    ];
    let mut out = Vec::new();
    for (home, needle, fix) in owned {
        if file.ends_with(home) {
            continue;
        }
        for (at, line) in source.lines().enumerate() {
            if line.contains(needle) {
                out.push(Finding { file: file.to_string(), line: at + 1, what: fix.to_string() });
            }
        }
    }
    out
}

/// A finding for a file longer than `MAX_FILE_LINES`, unless `allowances` names it.
fn long_file_findings(file: &str, source: &str, allowances: &[(&str, &str)]) -> Vec<Finding> {
    let lines = source.lines().count();
    if lines <= MAX_FILE_LINES || allowances.iter().any(|(path, _)| file.ends_with(path)) {
        return Vec::new();
    }
    vec![Finding { file: file.to_string(), line: 1, what: format!("{lines} lines, the limit is {MAX_FILE_LINES}") }]
}

/// The places a source file can be named from: a crate-relative path, or a bare file name.
struct SourceFiles {
    paths: std::collections::HashSet<String>,
    names: std::collections::HashSet<String>,
}

impl SourceFiles {
    fn of(files: &[PathBuf]) -> Self {
        let paths = files.iter().filter_map(|p| p.strip_prefix(workspace()).ok()).map(|p| p.to_string_lossy().replace('\\', "/")).collect();
        let names = files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        Self { paths, names }
    }
}

/// Every Rust file a comment of a Rust file, or any line of a Markdown file, names and that
/// `known` does not have: a crate-relative path (a crate folder, then `src`, `tests` or
/// `examples`) anywhere, and in a Rust comment also a bare file name ending in `.rs`. A string literal is no
/// comment, so a fixture path in test code is never looked at. `allowances` holds (file,
/// mention) pairs for deliberate examples.
fn dangling_path_findings(file: &str, source: &str, known: &SourceFiles, allowances: &[(&str, &str)]) -> Vec<Finding> {
    static PATH: OnceLock<Regex> = OnceLock::new();
    static BARE: OnceLock<Regex> = OnceLock::new();
    let path = PATH.get_or_init(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9_/]|thor2/)((?:core|codeindex|library|model|serve|mcp|ops)/(?:src|tests|examples)/[A-Za-z0-9_/\-]*\.rs)\b")
            .expect("a valid pattern")
    });
    let bare = BARE.get_or_init(|| Regex::new(r"(?:^|[^A-Za-z0-9_/.\-])([A-Za-z][A-Za-z0-9_]*\.rs)\b").expect("a valid pattern"));
    let in_rust = file.ends_with(".rs");
    let lines: Vec<(usize, String)> = if in_rust {
        line_comments(source)
    } else {
        source.lines().enumerate().map(|(at, line)| (at + 1, line.to_string())).collect()
    };
    let mut out = Vec::new();
    for (line, text) in lines {
        let allowed = |mention: &str| allowances.iter().any(|(f, m)| file.ends_with(f) && *m == mention);
        let mut missing = Vec::new();
        for found in path.captures_iter(&text) {
            if !known.paths.contains(&found[1]) {
                missing.push(found[1].to_string());
            }
        }
        if in_rust {
            for found in bare.captures_iter(&text) {
                if !known.names.contains(&found[1]) {
                    missing.push(found[1].to_string());
                }
            }
        }
        for mention in missing.into_iter().filter(|m| !allowed(m)) {
            out.push(Finding { file: file.to_string(), line, what: format!("names {mention}, which does not exist") });
        }
    }
    out
}

/// The helpers `ARCHITECTURE.md` lists: every bullet of its "Shared helpers" section names a
/// file and then the functions, traits or macros in it.
fn architecture_findings(map: &str, workspace: &Path) -> Vec<Finding> {
    let spans = Regex::new("`([^`]+)`").expect("a valid pattern");
    let mut out = Vec::new();
    let mut inside = false;
    for (at, line) in map.lines().enumerate() {
        if line.starts_with("## ") {
            inside = line.contains("Shared helpers");
            continue;
        }
        if !inside || !line.starts_with("- `") {
            continue;
        }
        let head = line.split(" - ").next().unwrap_or(line);
        let mut names = spans.captures_iter(head).map(|c| c[1].to_string());
        let Some(path) = names.next() else { continue };
        let file = workspace.join(path.trim_end_matches(':'));
        let finding = |what: String| Finding { file: "ARCHITECTURE.md".to_string(), line: at + 1, what };
        let Ok(source) = std::fs::read_to_string(&file) else {
            out.push(finding(format!("the file {path} does not exist")));
            continue;
        };
        for name in names {
            let last = name.rsplit("::").next().unwrap_or(&name);
            let defined = Regex::new(&format!(r"\b(?:fn|trait|struct|enum|macro_rules!)\s+{}\b", regex::escape(last))).expect("a valid pattern");
            if !defined.is_match(&source) {
                out.push(finding(format!("{path} defines no `{last}`")));
            }
        }
    }
    out
}

#[test]
fn no_comment_tells_the_history_of_the_code() {
    let mut findings = Vec::new();
    for path in rust_sources().iter().filter(|p| !is_the_gate(p)) {
        findings.extend(history_findings(&shown(path), &read(path)));
    }
    refuse(
        "history comments",
        "rewrite the comment to say what the code does and why, in the present tense; the story belongs in the commit message",
        &findings,
    );
}

#[test]
fn no_tracked_text_file_holds_a_forbidden_typographic_character() {
    let mut findings = Vec::new();
    for path in text_files().iter().filter(|p| !is_the_gate(p)) {
        findings.extend(glyph_findings(&shown(path), &read(path)));
    }
    refuse("typography", "use a hyphen, straight quotes and three dots; in code write an escape such as \\u{2014}", &findings);
}

#[test]
fn no_comment_carries_an_unfinished_work_marker() {
    let mut findings = Vec::new();
    for path in rust_sources().iter().filter(|p| !is_the_gate(p)) {
        findings.extend(unfinished_findings(&shown(path), &read(path)));
    }
    refuse("unfinished work", "fix it, or do not ship it", &findings);
}

#[test]
fn the_shared_helpers_are_the_only_home_of_what_they_own() {
    let mut findings = Vec::new();
    for path in rust_sources().iter().filter(|p| !is_the_gate(p)) {
        findings.extend(duplicate_findings(&shown(path), &read(path)));
    }
    refuse("duplicated helper", "call the shared helper named in ARCHITECTURE.md instead of writing a copy", &findings);
}

#[test]
fn every_helper_the_architecture_map_names_exists() {
    let map = std::fs::read_to_string(workspace().join("ARCHITECTURE.md")).expect("thor2/ARCHITECTURE.md exists");
    let findings = architecture_findings(&map, &workspace());
    refuse("architecture map", "correct ARCHITECTURE.md, or restore the helper it names", &findings);
    assert!(map.lines().any(|l| l.starts_with("- `core/src/file_write.rs`")), "the map lists the shared helpers");
}

#[test]
fn no_rust_file_is_longer_than_800_lines() {
    let mut findings = Vec::new();
    for path in rust_sources() {
        let source = read(&path);
        findings.extend(long_file_findings(&shown(&path), &source, LONG_FILE_ALLOWANCES));
    }
    refuse("file length", "split it by responsibility into files of at most 800 lines", &findings);
    for (path, reason) in LONG_FILE_ALLOWANCES {
        assert!(reason.split_whitespace().count() >= 6, "the allowance for {path} must give a real reason, as a sentence");
    }
}

#[test]
fn no_comment_or_document_names_a_source_file_that_does_not_exist() {
    let known = SourceFiles::of(&rust_sources());
    let mut findings = Vec::new();
    for path in text_files().iter().filter(|p| p.extension().is_some_and(|e| e == "rs" || e == "md")) {
        findings.extend(dangling_path_findings(&shown(path), &read(path), &known, EXAMPLE_PATHS));
    }
    refuse("dangling file mention", "name the file where the thing lives now, or drop the path", &findings);
}

#[cfg(test)]
mod each_check_bites {
    use super::*;

    fn bad(findings: Vec<Finding>) -> usize {
        findings.len()
    }

    #[test]
    fn a_history_comment_is_found_and_a_plain_one_is_not() {
        let stories = [
            "// measured on 2026-11-30: the call was slow",
            "// Until 2026-11-29 this was ignored",
            "/// found by the audit of the memory",
            "// THE DEFECT THIS CLOSES: a hang",
            "// the old code used to retry",
            "// the rule (4.8) says",
            "//! since step 14 the record is written twice",
            "// REWRITTEN FOUR TIMES: the guard",
            "// the SEVENTH REWRITE of the guard",
            "// from the build brief of the filing",
            "// Before, the hook read the file twice",
            "// The first version of the hook failed open",
            "// the build printed 2.5.0 here",
            "// 4.6 (the owner's ruling) says so",
        ];
        for story in stories {
            assert_eq!(bad(history_findings("x.rs", &format!("fn a() {{}}\n{story}\n"))), 1, "{story}");
        }
        for fine in ["// the memory file is read once", "// a `2026-03-02T10:00:30Z` timestamp", "// is used to build a path", "// the first step runs", "// rewrite the text and run it again", "// the printed text is 2.5 cm wide", "// before the first read, the file is empty", "// the version 2.5.0 is a fixture value"] {
            let found = history_findings("x.rs", &format!("{fine}\n"));
            assert!(found.len() <= usize::from(fine.contains("used to")), "{fine}: {}", found.len());
        }
        assert_eq!(bad(history_findings("x.rs", "let s = \"// used to be\";\nlet t = r#\"// 2026-01-01\"#;\n")), 0, "a string is no comment");
        assert_eq!(history_findings("x.rs", "fn a() {}\n\n// used to\n")[0].line, 3);
    }

    #[test]
    fn a_forbidden_character_is_found_with_its_line() {
        let text = format!("fine\nan em dash {} here\n", '\u{2014}');
        let found = glyph_findings("a.md", &text);
        assert_eq!((found.len(), found[0].line), (1, 2));
        for glyph in ['\u{2013}', '\u{2212}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2026}'] {
            assert_eq!(glyph_findings("a.md", &format!("x {glyph} y")).len(), 1, "U+{:04X}", glyph as u32);
        }
        assert_eq!(glyph_findings("a.md", "a plain - hyphen, 'quotes', \"quotes\" and ...").len(), 0);
    }

    #[test]
    fn an_unfinished_work_marker_in_a_comment_is_found() {
        for marker in ["// TODO: later", "// FIXME the thing", "// a known limitation of this", "// ignored for now"] {
            assert_eq!(unfinished_findings("x.rs", &format!("{marker}\n")).len(), 1, "{marker}");
        }
        assert_eq!(unfinished_findings("x.rs", "// done\nlet todo = \"TODO\";\n").len(), 0);
    }

    #[test]
    fn a_second_copy_of_a_shared_detail_is_found_and_its_home_is_not() {
        let flag = "command.creation_flags(0x0800_0000);\n";
        assert_eq!(duplicate_findings("serve/src/x.rs", flag).len(), 1);
        assert_eq!(duplicate_findings("core/src/process.rs", flag).len(), 0);
        let name = "let n = db.file_name().and_then(|n| n.to_str()).unwrap_or(\"thor.db\");\n";
        assert_eq!(duplicate_findings("ops/src/x.rs", name).len(), 1);
        assert_eq!(duplicate_findings("core/src/sidecar.rs", name).len(), 0);
    }

    #[test]
    fn a_file_over_the_line_limit_is_found_unless_it_has_a_written_allowance() {
        let at_limit = "x\n".repeat(MAX_FILE_LINES);
        let over = "x\n".repeat(MAX_FILE_LINES + 1);
        assert_eq!(long_file_findings("a/src/x.rs", &at_limit, &[]).len(), 0);
        let found = long_file_findings("a/src/x.rs", &over, &[]);
        assert_eq!(found.len(), 1);
        assert!(found[0].what.contains("801 lines"), "{}", found[0].what);
        let allowed = [("a/src/x.rs", "it is generated from a table and cannot be cut by responsibility")];
        assert_eq!(long_file_findings("thor2/a/src/x.rs", &over, &allowed).len(), 0);
        assert_eq!(long_file_findings("thor2/a/src/y.rs", &over, &allowed).len(), 1);
    }

    fn known(paths: &[&str]) -> SourceFiles {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        let names = paths.iter().filter_map(|p| p.rsplit('/').next()).map(str::to_string).collect();
        SourceFiles { paths: paths.into_iter().collect(), names }
    }

    #[test]
    fn a_comment_naming_a_missing_file_is_found_and_a_string_is_not() {
        let exists = known(&["serve/src/real.rs"]);
        let comment = "fn a() {}\n// see serve/src/gone.rs for the rest\n";
        let found = dangling_path_findings("x.rs", comment, &exists, &[]);
        assert_eq!((found.len(), found[0].line), (1, 2));
        assert_eq!(dangling_path_findings("x.rs", "// see serve/src/real.rs\n", &exists, &[]).len(), 0);
        assert_eq!(dangling_path_findings("x.rs", "let p = \"serve/src/gone.rs\";\n", &exists, &[]).len(), 0, "a string is no comment");
        assert_eq!(dangling_path_findings("a.md", "Read `mcp/tests/gone.rs` first.\n", &exists, &[]).len(), 1);
        assert_eq!(dangling_path_findings("a.md", "no path, only src/gone.rs\n", &exists, &[]).len(), 0);
        let allowed = [("a.md", "mcp/tests/gone.rs")];
        assert_eq!(dangling_path_findings("docs/a.md", "Read `mcp/tests/gone.rs` first.\n", &exists, &allowed).len(), 0);
    }

    #[test]
    fn a_bare_file_name_in_a_comment_must_name_a_file_that_exists() {
        let exists = known(&["serve/src/real.rs"]);
        let found = dangling_path_findings("x.rs", "fn a() {}\n// the helper in gone_helper.rs does it\n", &exists, &[]);
        assert_eq!((found.len(), found[0].line), (1, 2));
        assert!(found[0].what.contains("gone_helper.rs"), "{}", found[0].what);
        assert_eq!(dangling_path_findings("x.rs", "/// see `real.rs`\n", &exists, &[]).len(), 0, "a file that exists");
        assert_eq!(dangling_path_findings("x.rs", "let p = \"gone_helper.rs\";\n", &exists, &[]).len(), 0, "a string is no comment");
        assert_eq!(dangling_path_findings("a.md", "see gone_helper.rs\n", &exists, &[]).len(), 0, "prose in a document may name any file");
        let allowed = [("x.rs", "gone_helper.rs")];
        assert_eq!(dangling_path_findings("dir/x.rs", "// gone_helper.rs\n", &exists, &allowed).len(), 0);
    }

    #[test]
    fn a_stale_architecture_map_is_found() {
        let missing_file = "## Shared helpers\n\n- `core/src/nowhere.rs`: `anything` - x\n";
        assert_eq!(architecture_findings(missing_file, &workspace()).len(), 1);
        let missing_name = "## Shared helpers\n\n- `core/src/sidecar.rs`: `beside`, `renamed_away` - x\n";
        let found = architecture_findings(missing_name, &workspace());
        assert_eq!(found.len(), 1);
        assert!(found[0].what.contains("renamed_away"));
        let fine = "## Shared helpers\n\n- `core/src/sidecar.rs`: `beside`, `named_after` - x\n\n## Other\n\n- `core/src/nowhere.rs`: `x` - y\n";
        assert_eq!(architecture_findings(fine, &workspace()).len(), 0);
    }

    #[test]
    fn the_comment_reader_steps_over_strings_and_finds_every_comment() {
        let source = "let a = \"// not\";\nlet b = r##\"// not \"# either\"##;\nlet c = '/'; // yes\n/* // block */\nlet d = '\\''; // also\n";
        let found = line_comments(source);
        assert_eq!(found.iter().map(|(l, t)| (*l, t.as_str())).collect::<Vec<_>>(), vec![(3, "// yes"), (5, "// also")]);
    }
}
