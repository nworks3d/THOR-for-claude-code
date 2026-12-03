//! Proven against the REAL compiled `serve` binary: the `status` command
//! reports kind counts and the never-fired count, plus the code index's own
//! commit/drift when one is named; `search-code` answers a
//! code query with provenance on every hit, and reports a real error - never
//! a panic - when the index or repository cannot be reached. These are
//! human-facing lookups/diagnostics, not injection surfaces, so a real error
//! is allowed to be loud (unlike `hook`).

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
#[path = "common/git.rs"]
mod git;
use git::git;

use serve_bin::serve_command;

use model::item::{Binding, Item, Kind};
use model::store;
use thor_core::event_store::EventStore;

/// A standing rule with a text of its own, so two of them never collide with
/// `model::store`'s near-duplicate refusal.
fn rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("do the {id} thing"),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this synthetic fixture item turns out to be wrong".to_string()),
        check: None,
    }
}

/// A committed checkout holding `files`, and a freshly built code index of it.
fn indexed_checkout(root: &std::path::Path, files: &[(&str, &str)]) -> (std::path::PathBuf, std::path::PathBuf) {
    let (first_name, first_content) = files[0];
    let repo = git::committed_checkout(root, "repo", first_name, first_content, "initial");
    for (name, content) in &files[1..] {
        std::fs::write(repo.join(name), content).unwrap();
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "all files"]);
    let index_db = root.join("index.db");
    let mut store = codeindex::Store::open(&index_db).unwrap();
    codeindex::build_full(&mut store, &repo).unwrap();
    (repo, index_db)
}

/// A store with no items, in its own folder.
fn empty_store(root: &std::path::Path) -> std::path::PathBuf {
    let db_path = root.join("store.db");
    EventStore::new(&db_path).unwrap();
    db_path
}

#[test]
fn status_cli_reports_kind_counts_and_never_fired_with_no_code_index_named() {
    let db_dir = tempfile::tempdir().unwrap();
    let db_path = db_dir.path().join("store.db");
    {
        let mut store = EventStore::new(&db_path).unwrap();
        // Neither rule is ever delivered here (no hook run, no record_delivery
        // call) - that absence is exactly what "declared, never fired: 2 of 2"
        // below asserts.
        store::declare(&mut store, "s", "l", "a", &rule("r1")).unwrap();
        store::declare(&mut store, "s", "l", "a", &rule("r2")).unwrap();
    }

    let out = serve_command().arg("--db").arg(&db_path).arg("status").output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Rule"), "expected a Rule row: {stdout}");
    assert!(stdout.contains("declared, never fired: 2 of 2"), "expected both undelivered rules counted: {stdout}");
    assert!(stdout.contains("not checked"), "no --index-db/--repo were given, so the code index must say so plainly: {stdout}");
}

#[test]
fn status_cli_reports_the_code_indexs_commit_when_configured() {
    let work = tempfile::tempdir().unwrap();
    let (repo, index_db) = indexed_checkout(work.path(), &[("a.txt", "hello from the status test fixture")]);
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    let db_path = empty_store(work.path());

    let out = serve_command()
        .arg("--db")
        .arg(&db_path)
        .arg("status")
        .arg("--index-db")
        .arg(&index_db)
        .arg("--repo")
        .arg(&repo)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains(&commit), "expected the real indexed commit in the status line: {stdout}");
    assert!(stdout.contains("0 file(s) differ"), "a freshly built index must report zero drift: {stdout}");
}

#[test]
fn search_code_cli_reports_a_hit_with_its_commit_and_provenance() {
    let work = tempfile::tempdir().unwrap();
    let (repo, index_db) = indexed_checkout(work.path(), &[("greeter.txt", "a very findable fixture sentence")]);
    let db_path = empty_store(work.path());

    let out = serve_command()
        .arg("--db")
        .arg(&db_path)
        .arg("search-code")
        .arg("--index-db")
        .arg(&index_db)
        .arg("--repo")
        .arg(&repo)
        .arg("--limit")
        .arg("5")
        .arg("findable fixture")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("greeter.txt"), "expected the matching file's path: {stdout}");
    assert!(stdout.contains("a very findable fixture sentence"), "expected the matching text verbatim: {stdout}");
    assert!(stdout.contains("code index at commit"), "expected the provenance line before the hits: {stdout}");
}

#[test]
fn search_code_cli_reports_a_named_error_not_a_panic_for_an_unbuilt_index() {
    let work = tempfile::tempdir().unwrap();
    let repo = git::committed_checkout(work.path(), "repo", "a.txt", "content", "initial");
    let index_db = work.path().join("never-built.db");
    let db_path = empty_store(work.path());

    let out = serve_command()
        .arg("--db")
        .arg(&db_path)
        .arg("search-code")
        .arg("--index-db")
        .arg(&index_db)
        .arg("--repo")
        .arg(&repo)
        .arg("anything")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "an unbuilt index is the program's own error exit, not a panic (101): {stderr}");
    assert!(!stderr.contains("panicked"), "no panic message: {stderr}");
    assert!(!stderr.trim().is_empty(), "the error must be reported plainly, never swallowed");
}

/// `--limit` caps the hits: two files match, one hit is printed.
#[test]
fn search_code_cli_limit_caps_the_number_of_hits() {
    let work = tempfile::tempdir().unwrap();
    let (repo, index_db) = indexed_checkout(
        work.path(),
        &[("first.txt", "a limitprobe sentence in the first file"), ("second.txt", "a limitprobe sentence in the second file")],
    );
    let db_path = empty_store(work.path());
    let search = |limit: &str| {
        let out = serve_command()
            .arg("--db")
            .arg(&db_path)
            .arg("search-code")
            .arg("--index-db")
            .arg(&index_db)
            .arg("--repo")
            .arg(&repo)
            .arg("--limit")
            .arg(limit)
            .arg("limitprobe")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let both = search("5");
    assert!(both.contains("first.txt") && both.contains("second.txt"), "fixture sanity: both files match: {both}");
    let one = search("1");
    assert_eq!(one.matches("(commit ").count(), 1, "one hit printed with a limit of 1: {one}");
}
