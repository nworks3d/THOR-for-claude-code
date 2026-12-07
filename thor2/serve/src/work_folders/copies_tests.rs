use super::*;

const NOW: i64 = 1_792_454_400;

/// A store, a tools folder with one tool whose README declares `structure-check.mjs` as a copy, a
/// repo folder, and the cache the session start would have written.
fn setup(dir: &Path, readme: &str) -> (PathBuf, PathBuf, PathBuf) {
    let db = dir.join("thor.db");
    std::fs::write(&db, b"").unwrap();
    let tools = dir.join("tools");
    let tool = tools.join("nieuw-project-structuur");
    std::fs::create_dir_all(&tool).unwrap();
    std::fs::write(tool.join("README.txt"), readme).unwrap();
    std::fs::write(tool.join("structure-check.mjs"), "console.log('v2');\n").unwrap();
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(path(&db), serde_json::json!({ "tools": tools.display().to_string() }).to_string()).unwrap();
    START_LINES(&db);
    (db, tools, repo)
}

const START_LINES: fn(&Path) = |db| {
    session_start_lines(db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
};

const README: &str = "Checks the folder structure of a new project.\n\nCopied into repos: structure-check.mjs\n";

#[test]
fn a_differing_copy_is_named_with_the_tool_and_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (db, tools, repo) = setup(dir.path(), README);
    std::fs::write(repo.join("structure-check.mjs"), "console.log('v1');\n").unwrap();
    let lines = outdated_copy_lines(&db, &repo, HOOK_READ_LIMIT, COMPARE);
    assert_eq!(
        lines,
        vec![format!(
            "[THOR] structure-check.mjs in this repo differs from the shared tool 'nieuw-project-structuur' ({}). Copy the tool's version over it, run it, and commit it with the repo's own flow.",
            tools.display()
        )]
    );
    assert_eq!(std::fs::read_to_string(repo.join("structure-check.mjs")).unwrap(), "console.log('v1');\n", "nothing is written");
}

#[test]
fn an_identical_copy_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _tools, repo) = setup(dir.path(), README);
    std::fs::write(repo.join("structure-check.mjs"), "console.log('v2');\n").unwrap();
    assert!(outdated_copy_lines(&db, &repo, HOOK_READ_LIMIT, COMPARE).is_empty());
}

#[test]
fn a_repo_without_the_file_and_a_tool_without_the_marker_are_silent() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _tools, repo) = setup(dir.path(), README);
    assert!(outdated_copy_lines(&db, &repo, HOOK_READ_LIMIT, COMPARE).is_empty(), "the repo holds no copy");

    let plain = tempfile::tempdir().unwrap();
    let (db, _tools, repo) = setup(plain.path(), "Checks the folder structure of a new project.\n");
    std::fs::write(repo.join("structure-check.mjs"), "different\n").unwrap();
    assert!(outdated_copy_lines(&db, &repo, HOOK_READ_LIMIT, COMPARE).is_empty(), "no marker, no opt-in");
}

#[test]
fn the_marker_names_several_files_and_only_plain_names() {
    assert_eq!(declared_files("x\ncopied INTO repos: a.mjs, b.js ,, ../c, d/e, ..\n"), ["a.mjs", "b.js"]);
    assert!(declared_files("no marker here\n").is_empty());
}

fn hangs(_: &Path, _: &[ToolCopies], _: &Path) -> Vec<(String, String)> {
    std::thread::sleep(Duration::from_secs(5));
    vec![("t".to_string(), "f".to_string())]
}

#[test]
fn a_share_that_does_not_answer_is_silent_and_fast() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _tools, repo) = setup(dir.path(), README);
    std::fs::write(repo.join("structure-check.mjs"), "different\n").unwrap();
    let started = Instant::now();
    assert!(outdated_copy_lines(&db, &repo, Duration::from_millis(200), hangs).is_empty());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(outdated_copy_lines(&db, &repo, Duration::ZERO, hangs).is_empty(), "no time left, no read");
}

#[test]
fn a_session_start_with_no_tools_folder_or_no_cache_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    std::fs::write(&db, b"").unwrap();
    assert!(outdated_copy_lines(&db, dir.path(), HOOK_READ_LIMIT, COMPARE).is_empty());
    std::fs::write(path(&db), serde_json::json!({ "tools": dir.path().display().to_string() }).to_string()).unwrap();
    assert!(outdated_copy_lines(&db, dir.path(), HOOK_READ_LIMIT, COMPARE).is_empty(), "no cache yet");
}
