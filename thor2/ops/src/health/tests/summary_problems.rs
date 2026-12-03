//! What the short summary says PROBLEM about (a memory that cannot be
//! written, a state file set aside, a hook that could not start), how it reads a memory file
//! that is held for a moment or that sits on a place that does not answer, and the one line
//! about search by meaning.
use super::*;
use serve::hook_faults::Scanned;
use std::cell::Cell;

fn store(dir: &Path) -> PathBuf {
    let db = dir.join("thor.db");
    crate::install::ensure_store(&db).unwrap();
    db
}

fn problems(lines: &[String]) -> Vec<&String> {
    lines.iter().filter(|l| l.starts_with("  PROBLEM")).collect()
}

// ---------------------------------------------------------- cannot be written

#[test]
fn a_memory_that_cannot_be_written_is_a_problem_with_one_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let quiet = plain_summary(&db, dir.path(), None, None);
    assert!(quiet.iter().all(|l| !l.contains("cannot write to your memory")), "{quiet:?}");

    let original = std::fs::metadata(&db).unwrap().permissions();
    let mut read_only = original.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&db, read_only).unwrap();
    let lines = plain_summary(&db, dir.path(), None, None);
    std::fs::set_permissions(&db, original).unwrap();

    let line = lines.iter().find(|l| l.contains("cannot write to your memory")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(line.starts_with("  PROBLEM: ") && line.contains("Next step:"), "{line}");
    assert!(line.contains("nothing new can be remembered"), "{line}");
}

// ----------------------------------------------------------------- set aside

fn write_aside(dir: &Path, name: &str, age_days: u64) {
    let path = dir.join(name);
    std::fs::write(&path, "[\"half").unwrap();
    let at = std::time::SystemTime::now() - Duration::from_secs(age_days * 86_400);
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(at).unwrap();
}

#[test]
fn a_state_file_set_aside_in_the_last_week_is_a_problem_that_names_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    assert!(problems(&plain_summary(&db, dir.path(), None, None)).iter().all(|l| !l.contains(".corrupt")));

    write_aside(dir.path(), "eval-debt-state.json.corrupt", 1);
    let lines = plain_summary(&db, dir.path(), None, None);
    let line = lines.iter().find(|l| l.contains("eval-debt-state.json.corrupt")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(line.starts_with("  PROBLEM: ") && line.contains("Next step:") && line.contains("set aside"), "{line}");
    assert!(line.contains("1 file(s)"), "{line}");

    // Several are named up to three, then counted.
    for name in ["a.json.corrupt", "b.json.corrupt", "c.json.corrupt"] {
        write_aside(dir.path(), name, 2);
    }
    let many = plain_summary(&db, dir.path(), None, None).join("\n");
    assert!(many.contains("4 file(s)") && many.contains("and 1 more"), "{many}");
}

#[test]
fn a_state_file_set_aside_long_ago_or_a_file_that_only_looks_like_one_is_no_problem() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    write_aside(dir.path(), "old.json.corrupt", 10);
    write_aside(dir.path(), "notes.corrupt.txt", 0);
    let lines = plain_summary(&db, dir.path(), None, None);
    assert!(lines.iter().all(|l| !l.contains("set aside")), "{lines:?}");
}

// ------------------------------------------------------------ hook did not start

fn fault(at: &str, host_wide: bool) -> Scanned {
    Scanned {
        session: "3f2ac470-767e-4df0-9ef3-2b89ed671524".to_string(),
        fault: model::store::HookFault {
            tool_use_id: format!("toolu-{at}"),
            hook_event: "SessionStart".to_string(),
            exit_code: 126,
            at: at.to_string(),
            host_wide,
            quick_silent: false,
        },
        cause: "the program was blocked",
    }
}

#[test]
fn a_hook_that_could_not_start_is_a_problem_in_the_short_summary_with_one_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let with = |hook_failures: HookFailures| plain_summary_with(&db, dir.path(), None, None, &SummaryInputs { hook_failures, model_dir: None });

    assert!(problems(&with(HookFailures::default())).iter().all(|l| !l.contains("could not start")));

    let failed = HookFailures { faults: vec![fault("2026-10-05T08:00:00.000Z", false), fault("2026-10-06T22:29:00.231Z", false)], blocks: vec![], ..Default::default() };
    let lines = with(failed);
    let line = lines.iter().find(|l| l.contains("could not start")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(line.starts_with("  PROBLEM: Claude Code could not start the part of THOR that speaks up by itself 2 time(s)"), "{line}");
    assert!(line.contains("2026-10-06T22:29:00.231Z") && line.contains("Next step:") && line.contains("the memory stayed silent"), "{line}");

    // A program Windows blocked is a problem too; a failure the machine caused is not.
    let blocked = HookFailures { faults: vec![], blocks: vec![1_791_000_000, 1_791_100_000], ..Default::default() };
    assert!(with(blocked).iter().any(|l| l.starts_with("  PROBLEM: Windows blocked a THOR program 2 time(s)") && l.contains("Next step:")));
    let asleep = HookFailures { faults: vec![fault("2026-10-06T04:18:12.100Z", true)], blocks: vec![], ..Default::default() };
    assert!(problems(&with(asleep)).iter().all(|l| !l.contains("could not start")), "the machine was going to sleep: nothing to do");
}

#[test]
fn the_long_line_about_hooks_names_the_failure_and_the_next_step() {
    let failed = HookFailures { faults: vec![fault("2026-10-06T22:29:00.231Z", false)], blocks: vec![], ..Default::default() };
    assert_eq!(
        failed.line().as_deref(),
        Some(
            "hook launch failures: 1 in the last 7 days, the last at 2026-10-06T22:29:00.231Z (SessionStart, exit 126: the program was blocked) - the output of that hook never reached the session, so THOR was silent for it. THOR cannot change Windows security settings itself. The assistant takes the person through the few clicks in Windows Security (or the antivirus) that allow the program; after that the person needs to restart Claude Code once."
        )
    );
    assert_eq!(HookFailures::default().line(), None);
    assert_eq!(HookFailures::default().problem_words(), None);
}

// -------------------------------------------------------- search by meaning

#[test]
fn the_short_summary_says_whether_search_by_meaning_is_on_and_why_not() {
    use serve::semantic_paths::SearchMode;
    let dir = Path::new("/somewhere/thor/model");
    let off = meaning_search_words(SearchMode::CompiledOut, None, false);
    assert!(off.starts_with("  NOTE: search by meaning is off") && off.contains("made without it") && off.contains("works fully without it"), "{off}");
    let no_model = meaning_search_words(SearchMode::ModelMissing, Some(dir), false);
    assert!(no_model.starts_with("  NOTE: search by meaning is off") && no_model.contains("model file it needs is not on this computer"), "{no_model}");
    assert!(no_model.contains("THOR looked in") && no_model.contains("works fully without it"), "{no_model}");
    assert!(meaning_search_words(SearchMode::ModelMissing, None, false).contains("no folder it could look in"));
    let no_vectors = meaning_search_words(SearchMode::ModelPresent, Some(dir), false);
    assert!(no_vectors.starts_with("  NOTE: search by meaning is not on yet") && no_vectors.contains("no notes have been prepared"), "{no_vectors}");
    assert!(no_vectors.contains("works fully without it"), "{no_vectors}");
    // It must not promise what only a computer with the hourly copy job gets: the other kind
    // is told the one command that prepares the notes now.
    assert!(no_vectors.contains("only on a computer that sends its memory to another one"), "{no_vectors}");
    assert!(no_vectors.contains("run THOR's vectors-refresh"), "{no_vectors}");
    let on = meaning_search_words(SearchMode::ModelPresent, Some(dir), true);
    assert!(on.starts_with("  OK: search by meaning is on"), "{on}");
    for line in [&off, &no_model, &no_vectors, &on] {
        assert!(!line.contains('\n') && !line.contains("PROBLEM"), "one plain line, never a problem: {line}");
    }
}

#[test]
fn the_short_summary_of_a_real_memory_has_exactly_one_line_about_search_by_meaning() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let lines = plain_summary(&db, dir.path(), None, None);
    let meaning: Vec<&String> = lines.iter().filter(|l| l.contains("search by meaning")).collect();
    assert_eq!(meaning.len(), 1, "{lines:?}");
    // The vector file beside the memory is what tells "on" from "not on yet".
    std::fs::write(serve::semantic_paths::default_vectors_path(&db), b"vectors").unwrap();
    let again = plain_summary(&db, dir.path(), None, None);
    assert_eq!(again.iter().filter(|l| l.contains("search by meaning")).count(), 1, "{again:?}");
}

// ---------------------------------------------------- held, or on a place that is off

#[test]
fn a_file_held_for_a_moment_is_tried_again_and_only_a_file_still_held_is_a_problem() {
    let calls = Cell::new(0);
    let held = |why: &str| ReadFailure { why: why.to_string(), held: true };
    let eventually = retry_while_held(Duration::from_secs(2), Duration::from_millis(10), || {
        calls.set(calls.get() + 1);
        if calls.get() < 4 {
            Err(held("database is locked"))
        } else {
            Ok(7)
        }
    });
    assert_eq!(eventually, Ok(7));
    assert_eq!(calls.get(), 4, "tried again until it let go");

    let started = Instant::now();
    let still = retry_while_held::<()>(Duration::from_millis(300), Duration::from_millis(20), || Err(held("database is locked")));
    assert_eq!(still, Err(StoreTrouble::InUse("database is locked".to_string())));
    assert!(started.elapsed() >= Duration::from_millis(300) && started.elapsed() < Duration::from_secs(2), "gave up after its patience: {:?}", started.elapsed());

    calls.set(0);
    let damaged = retry_while_held::<()>(Duration::from_secs(2), Duration::from_millis(10), || {
        calls.set(calls.get() + 1);
        Err(ReadFailure { why: "file is not a database".to_string(), held: false })
    });
    assert_eq!(damaged, Err(StoreTrouble::Other("file is not a database".to_string())));
    assert_eq!(calls.get(), 1, "a damaged file is not tried again");
}

#[test]
fn what_looks_like_a_held_file_and_what_does_not() {
    for held in [
        "database is locked",
        "unable to open database file",
        "The process cannot access the file because it is being used by another process. (os error 32)",
        "the file is busy",
        "os error 33",
    ] {
        assert!(looks_like_a_held_file(held), "{held}");
    }
    for not_held in ["file is not a database", "database disk image is malformed", "no such table: event"] {
        assert!(!looks_like_a_held_file(not_held), "{not_held}");
    }
}

#[test]
fn a_missing_memory_is_not_found_and_is_not_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let gone = open_and_read(&dir.path().join("nowhere.db"));
    assert!(matches!(&gone, Err(StoreTrouble::Other(why)) if why.starts_with("not found at")), "{gone:?}");
    assert!(started.elapsed() < Duration::from_secs(1), "a missing file is no reason to wait");
}

#[test]
fn the_place_a_path_is_on_is_its_drive_or_share_and_a_plain_path_names_none() {
    assert_eq!(place_of(Path::new("relative/thor.db")), None);
    #[cfg(windows)]
    {
        assert_eq!(place_of(Path::new("Z:\\thor2\\thor.db")), Some(PathBuf::from("Z:\\")));
        assert_eq!(place_of(Path::new("\\\\nas\\share\\thor2\\thor.db")), Some(PathBuf::from("\\\\nas\\share\\")));
    }
}

/// A memory file that another program holds for a moment (here: opened without sharing for
/// 700 ms) is read once it lets go, and the check does not cry PROBLEM at that moment.
#[cfg(windows)]
#[test]
fn a_memory_file_another_program_holds_for_a_moment_is_read_once_it_lets_go() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let holder = std::fs::OpenOptions::new().read(true).share_mode(0).open(&db).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        drop(holder);
    });
    let started = Instant::now();
    let read = open_and_read_with(&db, Duration::from_secs(5), Duration::from_millis(50));
    release.join().unwrap();
    assert!(read.is_ok(), "a file held for 700 ms is still a memory: {read:?}");
    assert!(started.elapsed() >= Duration::from_millis(500), "it had to wait for the other program: {:?}", started.elapsed());
}

#[cfg(windows)]
#[test]
fn a_file_held_for_longer_than_the_patience_is_worded_as_in_use_and_not_as_damage() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let _holder = std::fs::OpenOptions::new().read(true).share_mode(0).open(&db).unwrap();
    let started = Instant::now();
    let lines = plain_summary(&db, dir.path(), None, None);
    let line = lines.iter().find(|l| l.contains("another program seems to be holding it")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(line.starts_with("  PROBLEM: ") && line.contains("Nothing is damaged") && line.contains("Next step:"), "{line}");
    assert!(!line.contains("run THOR's install again"), "no advice for a damaged file: {line}");
    assert!(started.elapsed() >= STORE_LOCK_PATIENCE, "it waited its patience first: {:?}", started.elapsed());
}

/// A memory on a drive that is not there (an unplugged drive, a share that is switched off)
/// is "could not be reached just now", never "not found" and never damage.
#[cfg(windows)]
#[test]
fn a_memory_on_a_drive_that_does_not_answer_is_not_damaged() {
    let missing_drive = ('D'..='Z').rev().find(|letter| !Path::new(&format!("{letter}:\\")).exists()).expect("some drive letter is free");
    let db = PathBuf::from(format!("{missing_drive}:\\thor2\\thor.db"));

    let line = store_line(&db);
    assert!(line.starts_with("memory store: could not be reached just now"), "{line}");
    assert!(!line.contains("not found") && !line.contains("damaged"), "{line}");

    let lines = plain_summary(&db, Path::new("."), None, None);
    let problem = lines.iter().find(|l| l.contains("could not be reached just now")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(problem.starts_with("  PROBLEM: ") && problem.contains("Nothing is damaged") && problem.contains("Next step:"), "{problem}");
    assert!(!problem.contains("install again"), "no advice for a damaged file: {problem}");
}
