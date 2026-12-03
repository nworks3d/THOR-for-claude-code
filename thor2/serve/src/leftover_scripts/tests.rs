use super::*;
use serde_json::json;

const NOW: i64 = 1_792_454_400;

struct Fx {
    dir: tempfile::TempDir,
    db: PathBuf,
    tools: PathBuf,
    temp: PathBuf,
    scratch: PathBuf,
}

fn fixture() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("store")).unwrap();
    let db = dir.path().join("store").join("thor.db");
    std::fs::write(&db, b"").unwrap();
    let tools = dir.path().join("tools");
    let temp = dir.path().join("temp-until-live");
    let scratch = dir.path().join("scratch");
    for folder in [&tools, &temp, &scratch] {
        std::fs::create_dir_all(folder).unwrap();
    }
    work_folders::set_tools_folder(&db, Some(&tools.display().to_string())).unwrap();
    work_folders::set_temp_folder(&db, Some(&temp.display().to_string())).unwrap();
    Fx { dir, db, tools, temp, scratch }
}

fn outside_git(_: &Path) -> Option<bool> {
    Some(false)
}

fn write(fx: &Fx, session: &str, tool: &str, file: &Path) {
    let input = json!({ "file_path": file.display().to_string() });
    record_write_with(&fx.db, session, None, tool, Some(&input), None, NOW, &outside_git);
}

fn noted(fx: &Fx, session: &str) -> Vec<String> {
    read_book(&fx.db).get(session).map(|r| r.files.clone()).unwrap_or_default()
}

/// A real script file, changed just now. A test moves the clock it passes in
/// (`mtime(file) + minutes`) instead of the file's time.
fn make_script(folder: &Path, name: &str) -> PathBuf {
    let file = folder.join(name);
    std::fs::write(&file, "print('hi')\n").unwrap();
    file
}

fn mtime(file: &Path) -> i64 {
    std::fs::metadata(file).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

// --------------------------------------------------------- the paths

#[test]
fn paths_are_compared_the_same_whatever_their_spelling() {
    assert_eq!(normalize(r"C:\Work\Tools\"), if cfg!(windows) { "c:/work/tools" } else { "C:/Work/Tools" });
    assert_eq!(normalize(r"\\?\C:\x"), normalize("C:/x"));
    assert_eq!(normalize(r"\\?\UNC\server\share\x"), normalize(r"\\server\share\x"));
    assert_eq!(normalize(r"\\server\share\x"), "//server/share/x");
    assert_eq!(normalize("/"), "/");
}

#[test]
fn inside_means_below_and_not_merely_sharing_a_prefix() {
    assert!(is_inside(r"\\server\share\tools\pdf\run.py", r"\\server\share\tools"));
    assert!(is_inside("C:/work/tools/a.py", r"C:\work\tools\"));
    assert!(is_inside("/srv/tools/a/b.py", "/srv/tools"));
    assert!(!is_inside("/srv/tools2/a.py", "/srv/tools"), "a sibling with the same start");
    assert!(!is_inside("/srv/tools", "/srv/tools"), "the folder is not below itself");
    assert!(!is_inside("/srv/other/a.py", "/srv/tools"));
    assert!(is_inside("/srv/a.py", "/"));
    if cfg!(windows) {
        assert!(is_inside(r"C:\Work\TOOLS\a.py", r"c:\work\tools"), "Windows paths ignore letter case");
    } else {
        assert!(!is_inside("/srv/TOOLS/a.py", "/srv/tools"));
    }
}

// --------------------------------------------------------- recording

#[test]
fn a_script_outside_git_and_the_two_folders_is_noted() {
    let fx = fixture();
    let file = fx.scratch.join("fix.py");
    write(&fx, "s1", "Write", &file);
    assert_eq!(noted(&fx, "s1"), vec![file.display().to_string()]);
    for tool in ["Edit", "MultiEdit"] {
        write(&fx, "s2", tool, &fx.scratch.join(format!("{tool}.ps1")));
    }
    assert_eq!(noted(&fx, "s2").len(), 2);
    let notebook = json!({ "notebook_path": fx.scratch.join("n.sh").display().to_string() });
    record_write_with(&fx.db, "s3", None, "NotebookEdit", Some(&notebook), None, NOW, &outside_git);
    assert_eq!(noted(&fx, "s3").len(), 1, "a notebook call names its file by notebook_path");
}

#[test]
fn every_script_extension_counts_and_other_files_do_not() {
    let fx = fixture();
    for ext in work_folders::SCRIPT_EXTENSIONS {
        write(&fx, "ext", "Write", &fx.scratch.join(format!("a.{ext}")));
    }
    assert_eq!(noted(&fx, "ext").len(), work_folders::SCRIPT_EXTENSIONS.len());
    for name in ["notes.md", "data.json", "a.pyc", "Makefile", "n.ipynb"] {
        write(&fx, "other", "Write", &fx.scratch.join(name));
    }
    assert!(noted(&fx, "other").is_empty());
}

#[test]
fn only_the_tools_that_write_a_file_are_watched() {
    let fx = fixture();
    let file = fx.scratch.join("fix.py");
    for tool in ["Bash", "Read", "Grep", "Agent", "PowerShell", ""] {
        write(&fx, "s1", tool, &file);
    }
    record_write_with(&fx.db, "s1", None, "Write", None, None, NOW, &outside_git);
    record_write_with(&fx.db, "s1", None, "Write", Some(&json!({ "content": "x" })), None, NOW, &outside_git);
    assert!(noted(&fx, "s1").is_empty());
    assert!(!book_path(&fx.db).exists(), "nothing noted, nothing written");
}

#[test]
fn the_tools_folder_and_the_temp_folder_are_exempt() {
    let fx = fixture();
    write(&fx, "s1", "Write", &fx.tools.join("pdf-merge").join("merge.py"));
    write(&fx, "s1", "Write", &fx.tools.join("loose.py"));
    write(&fx, "s1", "Write", &fx.temp.join("2026-10-01_shop_banner").join("build.mjs"));
    assert!(noted(&fx, "s1").is_empty(), "{:?}", noted(&fx, "s1"));
    // A folder that only starts with the same letters is not exempt.
    let near = fx.dir.path().join("tools-old");
    std::fs::create_dir_all(&near).unwrap();
    write(&fx, "s1", "Write", &near.join("old.py"));
    assert_eq!(noted(&fx, "s1").len(), 1);
}

#[test]
fn a_script_in_thors_own_store_folder_is_not_noted_or_held() {
    let fx = fixture();
    // The store folder is the fixture's temp dir: a script beside the store.
    let own = make_script(fx.db.parent().unwrap(), "ship-naar-nas.ps1");
    write(&fx, "s1", "Write", &own);
    write(&fx, "s1", "Write", &fx.db.parent().unwrap().join("sub").join("x.py"));
    assert!(noted(&fx, "s1").is_empty(), "{:?}", noted(&fx, "s1"));
    // A note made by an older build is not held either.
    let mut book = Book::new();
    book.insert("s2".into(), SessionRecord { at: NOW, files: vec![own.display().to_string()], ..Default::default() });
    std::fs::write(book_path(&fx.db), serde_json::to_string(&book).unwrap()).unwrap();
    assert_eq!(hold_reason(&fx.db, "s2", mtime(&own) + 2 * MIN_AGE_SECS), None);
}

#[test]
fn a_script_inside_a_git_work_tree_is_not_noted() {
    let fx = fixture();
    let repo = fx.dir.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("scripts").join("deep")).unwrap();
    // The real lookup, not a stand-in.
    for file in [repo.join("build.py"), repo.join("scripts").join("deep").join("run.sh")] {
        let input = json!({ "file_path": file.display().to_string() });
        record_write(&fx.db, "s1", None, "Write", Some(&input), None, NOW);
    }
    assert!(noted(&fx, "s1").is_empty());
    // A worktree has a `.git` FILE.
    let worktree = fx.dir.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(worktree.join(".git"), "gitdir: /elsewhere/.git/worktrees/wt\n").unwrap();
    let input = json!({ "file_path": worktree.join("x.py").display().to_string() });
    record_write(&fx.db, "s1", None, "Write", Some(&input), None, NOW);
    assert!(noted(&fx, "s1").is_empty());
    // And a lookup that is not sure notes nothing.
    let input = json!({ "file_path": fx.scratch.join("x.py").display().to_string() });
    record_write_with(&fx.db, "s1", None, "Write", Some(&input), None, NOW, &|_| None);
    record_write_with(&fx.db, "s1", None, "Write", Some(&input), None, NOW, &|_| Some(true));
    assert!(noted(&fx, "s1").is_empty());
}

#[test]
fn without_a_tools_folder_nothing_is_noted_and_nothing_is_written() {
    let fx = fixture();
    work_folders::set_tools_folder(&fx.db, None).unwrap();
    write(&fx, "s1", "Write", &fx.scratch.join("fix.py"));
    assert!(!book_path(&fx.db).exists());
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let input = json!({ "file_path": dir.path().join("fix.py").display().to_string() });
    record_write_with(&db, "s1", None, "Write", Some(&input), None, NOW, &outside_git);
    assert!(!book_path(&db).exists(), "no settings file at all");
}

#[test]
fn a_relative_path_is_read_against_the_working_folder() {
    let fx = fixture();
    let input = json!({ "file_path": "helper.py" });
    record_write_with(&fx.db, "s1", None, "Write", Some(&input), Some(&fx.scratch), NOW, &outside_git);
    assert_eq!(noted(&fx, "s1"), vec![fx.scratch.join("helper.py").display().to_string()]);
    record_write_with(&fx.db, "s2", None, "Write", Some(&input), None, NOW, &outside_git);
    assert!(noted(&fx, "s2").is_empty(), "no folder to read it against");
}

#[test]
fn the_same_file_is_noted_once_and_sessions_stay_apart() {
    let fx = fixture();
    let file = fx.scratch.join("fix.py");
    write(&fx, "s1", "Write", &file);
    write(&fx, "s1", "Edit", &file);
    write(&fx, "s2", "Write", &fx.scratch.join("other.py"));
    assert_eq!(noted(&fx, "s1").len(), 1);
    assert_eq!(noted(&fx, "s2").len(), 1);
}

#[test]
fn old_sessions_are_forgotten() {
    let fx = fixture();
    write(&fx, "old", "Write", &fx.scratch.join("a.py"));
    let input = json!({ "file_path": fx.scratch.join("b.py").display().to_string() });
    record_write_with(&fx.db, "new", None, "Write", Some(&input), None, NOW + KEEP_SECS + 1, &outside_git);
    let book = read_book(&fx.db);
    assert!(book.contains_key("new") && !book.contains_key("old"), "{:?}", book.keys().collect::<Vec<_>>());
}

/// The note file's writers and agents are cut: a session that writes many files by
/// subagents keeps a bounded number of them, and a subagent never heard of again is forgotten.
#[test]
fn writers_are_capped_and_old_agents_are_forgotten() {
    let fx = fixture();
    let by = |agent: &str, name: &str, at: i64| {
        let input = json!({ "file_path": fx.scratch.join(name).display().to_string() });
        record_write_with(&fx.db, "s1", Some(agent), "Write", Some(&input), None, at, &outside_git);
    };
    for n in 0..MAX_FILES_PER_SESSION + 20 {
        by("busy", &format!("f{n}.py"), NOW);
    }
    let record = read_book(&fx.db).remove("s1").unwrap();
    assert_eq!(record.files.len(), MAX_FILES_PER_SESSION);
    assert_eq!(record.writers.len(), MAX_FILES_PER_SESSION, "a writer is kept only for a noted file");

    by("old-agent", "o.py", NOW);
    by("other", "p.py", NOW + KEEP_SECS - 1);
    let agents = |at_least: &str| read_book(&fx.db).remove("s1").unwrap().agents.contains_key(at_least);
    assert!(agents("old-agent"), "not old yet");
    by("other", "q.py", NOW + KEEP_SECS + 1);
    assert!(!agents("old-agent") && !agents("busy"), "agents older than the notes are kept are dropped");
    assert!(agents("other"));
}

#[test]
fn a_broken_note_file_starts_over() {
    let fx = fixture();
    std::fs::write(book_path(&fx.db), "{ not json").unwrap();
    write(&fx, "s1", "Write", &fx.scratch.join("a.py"));
    assert_eq!(noted(&fx, "s1").len(), 1);
}

// ------------------------------------------------------------ the hold

#[test]
fn a_file_left_over_for_half_an_hour_is_asked_about_once() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "fix.py");
    write(&fx, "s1", "Write", &file);
    let changed = mtime(&file);

    assert_eq!(hold_reason(&fx.db, "s1", changed + 10 * 60), None, "ten minutes is too soon");
    assert_eq!(hold_reason(&fx.db, "s1", changed + MIN_AGE_SECS), None, "exactly the minimum age is not more");
    let reason = hold_reason(&fx.db, "s1", changed + MIN_AGE_SECS + 60).expect("the minimum age and a minute");
    assert!(reason.starts_with(&format!("[THOR] {HOLD_MARKER}")), "{reason}");
    assert!(reason.contains(&file.display().to_string()), "{reason}");
    assert!(reason.contains(&fx.tools.display().to_string()), "{reason}");
    assert!(reason.contains("README.txt") && reason.contains("first line says in one sentence what the tool does"), "{reason}");
    assert!(reason.contains("stays where it is"), "{reason}");
    assert!(reason.contains("will not ask again"), "{reason}");

    assert_eq!(hold_reason(&fx.db, "s1", changed + 2 * MIN_AGE_SECS), None, "never twice for the same file in one session");
    assert_eq!(hold_reason(&fx.db, "s1", changed + 86_400), None);
}

/// Junk goes, a new tool replaces the old one, and anything usable or in doubt is
/// deleted only after the owner's own yes. The hold still has its one way out
/// (end the turn).
#[test]
fn the_hold_lets_throwaway_scripts_go_and_keeps_usable_or_doubtful_ones_behind_the_owners_yes() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "fix.py");
    write(&fx, "s1", "Write", &file);
    let reason = hold_reason(&fx.db, "s1", mtime(&file) + MIN_AGE_SECS + 60).expect("a file left over");
    let lower = reason.to_lowercase();
    assert!(lower.contains("throwaway script") && lower.contains("may be deleted"), "{reason}");
    assert!(lower.contains("replaces the old one"), "{reason}");
    assert!(lower.contains("anything usable") && lower.contains("in doubt") && lower.contains("owner's own yes"), "{reason}");
    for sentence in lower.split(". ").filter(|s| s.contains("anything usable")) {
        assert!(sentence.contains("delete it only after the owner's own yes"), "unguarded delete: {sentence}");
    }
    assert!(reason.contains("Then end the turn") && reason.contains("will not ask again"), "one honest way out: {reason}");
}

#[test]
fn a_new_file_is_asked_about_but_the_old_one_is_not_asked_again() {
    let fx = fixture();
    let first = make_script(&fx.scratch, "first.py");
    write(&fx, "s1", "Write", &first);
    let later = mtime(&first) + 40 * 60;
    assert!(hold_reason(&fx.db, "s1", later).is_some());

    let second = make_script(&fx.scratch, "second.sh");
    write(&fx, "s1", "Write", &second);
    let reason = hold_reason(&fx.db, "s1", later + 2 * MIN_AGE_SECS).expect("a file not asked about yet");
    assert!(reason.contains("second.sh") && !reason.contains("first.py"), "{reason}");
}

#[test]
fn a_file_that_is_gone_or_still_fresh_is_not_listed() {
    let fx = fixture();
    let gone = make_script(&fx.scratch, "gone.py");
    let fresh = make_script(&fx.scratch, "fresh.py");
    write(&fx, "s1", "Write", &gone);
    write(&fx, "s1", "Write", &fresh);
    std::fs::remove_file(&gone).unwrap();
    let reason = hold_reason(&fx.db, "s1", mtime(&fresh) + 5 * 60);
    assert_eq!(reason, None, "the other file is only five minutes old and this one is deleted");
    let reason = hold_reason(&fx.db, "s1", mtime(&fresh) + 45 * 60).unwrap();
    assert!(reason.contains("fresh.py") && !reason.contains("gone.py"), "{reason}");
    // A file moved into the tools folder leaves nothing behind.
    let moved = make_script(&fx.scratch, "moved.py");
    write(&fx, "s2", "Write", &moved);
    std::fs::rename(&moved, fx.tools.join("moved.py")).unwrap();
    assert_eq!(hold_reason(&fx.db, "s2", NOW * 2), None);
}

#[test]
fn one_session_is_never_asked_about_another_sessions_files() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "mine.py");
    write(&fx, "s1", "Write", &file);
    let later = mtime(&file) + 2 * MIN_AGE_SECS;
    assert_eq!(hold_reason(&fx.db, "s2", later), None);
    assert_eq!(hold_reason(&fx.db, "unknown", later), None);
    assert!(hold_reason(&fx.db, "s1", later).is_some());
}

#[test]
fn the_hold_needs_a_tools_folder() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "fix.py");
    write(&fx, "s1", "Write", &file);
    work_folders::set_tools_folder(&fx.db, None).unwrap();
    assert_eq!(hold_reason(&fx.db, "s1", mtime(&file) + 2 * MIN_AGE_SECS), None);
    work_folders::set_tools_folder(&fx.db, Some(&fx.tools.display().to_string())).unwrap();
    assert!(hold_reason(&fx.db, "s1", mtime(&file) + 2 * MIN_AGE_SECS).is_some(), "nothing was lost while it was off");
}

#[test]
fn a_long_list_is_cut_and_says_how_many_more() {
    let fx = fixture();
    let mut files = Vec::new();
    for i in 0..13 {
        let file = make_script(&fx.scratch, &format!("s{i:02}.py"));
        write(&fx, "s1", "Write", &file);
        files.push(file);
    }
    let reason = hold_reason(&fx.db, "s1", mtime(&files[0]) + 2 * MIN_AGE_SECS).unwrap();
    assert_eq!(reason.matches("\n- ").count(), MAX_LISTED, "{reason}");
    assert!(reason.contains(&format!("...and {} more.", 13 - MAX_LISTED)), "{reason}");
}

#[test]
fn a_copy_of_the_memory_takes_no_state_write_and_so_never_holds() {
    let fx = fixture();
    let _held = store_dir::hold(&fx.db);
    write(&fx, "s1", "Write", &fx.scratch.join("fix.py"));
    assert!(!book_path(&fx.db).exists(), "a held directory takes no write");
    assert_eq!(hold_reason(&fx.db, "s1", NOW * 2), None);
}

// ------------------------------------------------- a still-running subagent

fn write_by(fx: &Fx, session: &str, agent: &str, file: &Path, at: i64) {
    let input = json!({ "file_path": file.display().to_string() });
    record_write_with(&fx.db, session, Some(agent), "Write", Some(&input), None, at, &outside_git);
}

fn never_seen(_: &str) -> Option<i64> {
    None
}

#[test]
fn a_file_a_running_subagent_wrote_is_not_asked_about_until_it_has_been_quiet() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "helper.py");
    let changed = mtime(&file);
    write_by(&fx, "s1", "agent1", &file, changed);
    // The file itself is old enough, but the agent wrote it 31 minutes ago
    // and its transcript was touched 5 minutes ago: it is still running.
    let late = changed + MIN_AGE_SECS + 60;
    let busy = |_: &str| Some(late - 5 * 60);
    assert_eq!(hold_reason_with(&fx.db, "s1", late, &busy), None, "running agent: not asked");
    assert_eq!(hold_reason_with(&fx.db, "s1", late + 10 * 60, &busy), None, "still not asked, and not marked either");
    // Once the agent has been quiet for more than half an hour it is asked, once.
    let quiet = |_: &str| Some(late - MIN_AGE_SECS - 600);
    let reason = hold_reason_with(&fx.db, "s1", late, &quiet).expect("agent finished");
    assert!(reason.contains("helper.py"), "{reason}");
    assert_eq!(hold_reason_with(&fx.db, "s1", late + 60, &quiet), None, "once only");
}

#[test]
fn a_subagent_without_a_transcript_counts_as_running_by_its_last_noted_write() {
    let fx = fixture();
    let file = make_script(&fx.scratch, "helper.py");
    let changed = mtime(&file);
    write_by(&fx, "s1", "agent1", &file, changed + 20 * 60);
    // The agent wrote at +20 min: shortly after the file's own minimum age it is still quiet only briefly.
    let wrote_at = 20 * 60;
    assert_eq!(hold_reason_with(&fx.db, "s1", changed + MIN_AGE_SECS + 60, &never_seen), None);
    // Quiet for more than the minimum age after its last write, it is asked.
    assert!(hold_reason_with(&fx.db, "s1", changed + wrote_at + MIN_AGE_SECS + 60, &never_seen).is_some());
}

#[test]
fn only_the_files_of_the_running_agent_wait() {
    let fx = fixture();
    let theirs = make_script(&fx.scratch, "theirs.py");
    let mine = make_script(&fx.scratch, "mine.py");
    let changed = mtime(&theirs).max(mtime(&mine));
    write_by(&fx, "s1", "busy", &theirs, changed);
    write(&fx, "s1", "Write", &mine);
    let late = changed + 2 * MIN_AGE_SECS;
    let activity = |agent: &str| (agent == "busy").then_some(late - 60);
    let reason = hold_reason_with(&fx.db, "s1", late, &activity).expect("the main session's own file");
    assert!(reason.contains("mine.py") && !reason.contains("theirs.py"), "{reason}");
    // A later write by the main session takes the file over from the agent.
    write(&fx, "s1", "Write", &theirs);
    let reason = hold_reason_with(&fx.db, "s1", late + 60, &activity).expect("now the main session's file");
    assert!(reason.contains("theirs.py"), "{reason}");
}

#[test]
fn the_subagents_transcript_file_is_how_its_activity_is_read() {
    let root = tempfile::tempdir().unwrap();
    let session = "0a8aa202-cf49-4bf1-a39d-c7177a6a81af";
    let folder = root.path().join("C--proj").join(session).join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("agent-abc123.jsonl"), "{}\n").unwrap();
    std::fs::write(folder.join("agent-other.jsonl"), "{}\n").unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let listing = crate::attest::session_transcripts(root.path(), session);
    let seen = agent_transcript_activity(&listing, "abc123").expect("its transcript exists");
    assert!((now - seen).abs() < 60, "{now} {seen}");
    assert_eq!(agent_transcript_activity(&listing, "abc"), None, "a prefix is not the agent");
    let other = crate::attest::session_transcripts(root.path(), "not-a-session");
    assert_eq!(agent_transcript_activity(&other, "abc123"), None);
    assert_eq!(agent_transcript_activity(&[], "abc123"), None);
}

/// THE LISTING IS MADE ONCE. A session with many subagents listed its transcripts folder
/// once per subagent at every turn end.
#[test]
fn many_subagents_cost_one_listing_of_the_transcripts() {
    let fx = fixture();
    for n in 0..5 {
        let file = make_script(&fx.scratch, &format!("helper{n}.py"));
        write_by(&fx, "s1", &format!("agent{n}"), &file, mtime(&file));
    }
    let listings = std::cell::Cell::new(0);
    let list = || {
        listings.set(listings.get() + 1);
        Vec::new()
    };
    let late = NOW * 2;
    assert!(hold_reason_listing(&fx.db, "s1", late, &list).is_some());
    assert_eq!(listings.get(), 1, "five subagents, one listing");
}

/// A running agent writes scratch scripts all the time while the turn end marks
/// files as asked about. The note file is changed under a lock, so neither change
/// overwrites the other and no file is asked about twice.
#[test]
fn writes_by_an_agent_and_the_turn_end_never_lose_each_others_changes() {
    let fx = fixture();
    let first = make_script(&fx.scratch, "first.py");
    write(&fx, "s1", "Write", &first);
    let late = mtime(&first) + 2 * MIN_AGE_SECS;
    let db = fx.db.clone();
    let scratch = fx.scratch.clone();
    let writer = std::thread::spawn(move || {
        for i in 0..40 {
            let input = json!({ "file_path": scratch.join(format!("agent{i}.py")).display().to_string() });
            record_write_with(&db, "s1", Some("a1"), "Write", Some(&input), None, NOW, &outside_git);
        }
    });
    let mut asked = 0;
    for _ in 0..40 {
        if hold_reason_with(&fx.db, "s1", late, &never_seen).is_some_and(|r| r.contains("first.py")) {
            asked += 1;
        }
    }
    writer.join().unwrap();
    const { assert!(MAX_FILES_PER_SESSION > 41, "the fixture stays under the cap") };
    assert_eq!(asked, 1, "first.py is asked about exactly once");
    let record = read_book(&fx.db).remove("s1").unwrap();
    assert_eq!(record.files.len(), 1 + 40, "no noted file is lost (the cap is not reached)");
    assert!(!store_dir::lock_path_of(&book_path(&fx.db)).exists(), "the lock is released");
}

#[test]
fn a_lock_left_by_a_dead_hook_does_not_stop_the_note() {
    let fx = fixture();
    let lock = store_dir::lock_path_of(&book_path(&fx.db));
    // A lock a hook that died left long ago (a foreign process id, a modified time an hour ago):
    // its age says the holder is gone, so the note takes it over and is written.
    std::fs::write(&lock, (std::process::id() + 1).to_string()).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::OpenOptions::new().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    let started = std::time::Instant::now();
    write(&fx, "s1", "Write", &fx.scratch.join("fix.py"));
    assert_eq!(noted(&fx, "s1").len(), 1);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert!(!lock.exists(), "the lock this call took over is released again");
}
