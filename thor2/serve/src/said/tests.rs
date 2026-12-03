use super::*;

fn user(at: &str, text: &str, extra: &str) -> String {
    format!(
        r#"{{"type":"user","timestamp":"{at}","cwd":"CWD","message":{{"role":"user","content":{}}}{extra}}}"#,
        serde_json::to_string(text).unwrap()
    )
}

/// A transcripts folder holding one main session of `cwd` with `lines`.
fn session(root: &Path, folder: &str, id: &str, cwd: &Path, lines: &[String]) {
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let body = lines.iter().map(|l| l.replace("CWD", &cwd.to_string_lossy().replace('\\', "\\\\"))).collect::<Vec<_>>().join("\n");
    std::fs::write(dir.join(format!("{id}.jsonl")), body).unwrap();
}

fn project_folder(base: &Path, name: &str) -> PathBuf {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(crate::project::MARKER_FILE_NAME), format!("{name}\n")).unwrap();
    dir
}

const T0: i64 = 1_790_000_000_000;

fn at(offset_s: i64) -> String {
    crate::time::iso8601_from_unix(T0 / 1000 + offset_s)
}

#[test]
fn the_list_holds_only_owner_typed_prompts_of_the_right_project_and_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let other = project_folder(dir.path(), "elsewhere");
    let sub = mine.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    session(
        &root,
        "a",
        "s1",
        &mine,
        &[
            user(&at(10), "please always answer me in short sentences", ""),
            // Not typed by the owner: a tool result, a helper, a meta line, text from another origin, a reminder.
            r#"{"type":"user","timestamp":"2026-03-02T10:00:00Z","cwd":"CWD","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"a result that is long enough to count"}]}}"#.to_string(),
            user(&at(11), "a helper typed this long enough line", r#","isSidechain":true"#),
            user(&at(12), "a meta line that is long enough to count", r#","isMeta":true"#),
            user(&at(13), "a task notification that is long enough", r#","origin":{"kind":"task-notification"}"#),
            user(&at(14), "<system-reminder>a reminder that is long enough</system-reminder>", ""),
            user(&at(15), "This session is being continued from a previous conversation that ran out", ""),
            // Outside the window: before it and after it.
            user(&at(-5000), "an old message that is long enough to count", ""),
            user(&at(5000), "a later message that is long enough to count", ""),
        ],
    );
    // A session typed in a subfolder of the project counts too.
    session(&root, "b", "s2", &sub, &[user(&at(20), "keep every commit message plain and short", "")]);
    // Another project does not.
    session(&root, "c", "s3", &other, &[user(&at(30), "this belongs to some other project entirely", "")]);
    // A helper's file below the main session does not.
    let helper = root.join("a").join("s1");
    std::fs::create_dir_all(&helper).unwrap();
    std::fs::write(helper.join("agent-1.jsonl"), user(&at(40), "a helper file that is long enough to count", "").replace("CWD", &mine.to_string_lossy().replace('\\', "\\\\"))).unwrap();

    let got = collect_in(&root, "demo", T0, T0 + 1_000_000);
    let texts: Vec<&str> = got.list.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["please always answer me in short sentences", "keep every commit message plain and short"]);
    assert_eq!(got.unreadable, 0);
}

#[test]
fn a_conversation_moved_into_the_project_later_is_on_its_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let scratch = dir.path().join("scratch-workspace");
    std::fs::create_dir_all(&scratch).unwrap();
    let mine_json = mine.to_string_lossy().replace('\\', "\\\\");
    // Begun in a folder of no project, then moved: the project's folder is
    // named only after the first 200 lines.
    let mut lines: Vec<String> = (1..=250).map(|i| user(&at(i), &format!("an early message in the scratch folder {i}"), "")).collect();
    lines.push(user(&at(300), "the arms are printed in PPS from now on", "").replace("CWD", &mine_json));
    session(&root, "a", "s1", &scratch, &lines);

    let full = collect_in_full(&root, "demo", T0, T0 + 1_000_000);
    assert_eq!(full.list.len(), 251, "every message of the session is the owner's, the moved one included");
    assert!(full.list.iter().any(|s| s.text == "the arms are printed in PPS from now on"));
    assert_eq!(collect_in(&root, "demo", T0, T0 + 1_000_000), full, "the fast reader gives the same list");
    assert!(collect_in(&root, "elsewhere", T0, T0 + 1_000_000).list.is_empty(), "a project the session never worked in gets none of it");
}

#[test]
fn a_message_typed_while_a_turn_runs_is_on_the_list_of_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let queued = format!(
        r#"{{"isSidechain":false,"attachment":{{"type":"queued_command","prompt":"will the users notice this at all?","commandMode":"prompt","origin":{{"kind":"human"}},"humanTurn":true}},"type":"attachment","timestamp":"{}","cwd":"CWD"}}"#,
        at(20)
    );
    session(&root, "a", "s1", &mine, &[user(&at(10), "please look at the reports of today", ""), queued]);

    let full = collect_in_full(&root, "demo", T0, T0 + 1_000_000);
    let texts: Vec<&str> = full.list.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["please look at the reports of today", "will the users notice this at all?"]);
    assert_eq!(collect_in(&root, "demo", T0, T0 + 1_000_000), full, "the fast reader no longer skips it");
}

#[test]
fn short_and_repeated_messages_are_left_out_and_a_secret_is_blanked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let token = format!("{}{}", "ghp_", "a".repeat(30));
    session(
        &root,
        "a",
        "s1",
        &mine,
        &[
            user(&at(1), "yes", ""),
            user(&at(2), "go ahead and do it", ""),
            user(&at(3), "never push to the main branch without asking", ""),
            user(&at(4), "never   push to the main\nbranch without asking", ""),
            user(&at(5), &format!("my token is {token} so use it for the api"), ""),
        ],
    );
    let got = collect_in(&root, "demo", T0, T0 + 1_000_000);
    let texts: Vec<&str> = got.list.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert_eq!(texts[0], "never push to the main branch without asking");
    assert!(texts[1].contains("[secret removed]") && !texts[1].contains(&token), "{texts:?}");
    assert_eq!(got.list[0].at_ms, T0 + 3000, "the repeat keeps the oldest");
}

#[test]
fn the_print_is_capped_and_says_how_many_wait() {
    let list: Vec<Said> = (0..40).map(|n| Said { at_ms: T0 + n * 1000, text: format!("{n:02} {}", "word ".repeat(150)) }).collect();
    let (shown, through) = plan(&list);
    assert!(shown > 0 && shown < list.len(), "{shown}");
    assert_eq!(through, list[shown - 1].at_ms, "the cursor goes to the last message shown");
    let printed = render("demo", &list);
    assert!(printed.chars().count() <= PRINT_CAP_CHARS, "{}", printed.chars().count());
    assert!(printed.contains("00 word"), "the oldest part is printed");
    assert!(!printed.contains(&format!("\n{:02} word", 39)), "the newest part is not");
    assert!(printed.trim_end().ends_with(&format!("{} newer message(s) wait for the next evaluation.", list.len() - shown)), "{printed}");
    // A short list prints whole, with no waiting line.
    let few = &list[..3];
    assert_eq!(plan(few).0, 3);
    assert!(!render("demo", few).contains("wait for the next"));
    // One message alone is always shown.
    assert_eq!(plan(&list[..1]).0, 1);
}

#[test]
fn the_cursor_moves_forward_only_and_per_project() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert_eq!(cursor_of(&db, "Demo App"), None);
    advance_cursor(&db, "Demo App", 5_000).unwrap();
    advance_cursor(&db, "Demo App", 3_000).unwrap();
    assert_eq!(cursor_of(&db, "demo-app"), Some(5_000), "spelling does not make a second project");
    assert_eq!(cursor_of(&db, "other"), None);
    advance_cursor(&db, "Demo App", 0).unwrap();
    assert_eq!(cursor_of(&db, "Demo App"), Some(5_000));
}

#[test]
fn only_the_print_command_of_the_right_project_counts() {
    assert!(runs_said("serve --db x said --project demo", "demo"));
    assert!(runs_said("\"C:/thor2/serve.exe\" --db \"C:/x y/thor.db\" said --project 'Demo'", "demo"));
    assert!(runs_said("cd x && ~/.thor2/serve --db y said --project=demo | head", "demo"));
    assert!(!runs_said("serve --db x said --project other", "demo"));
    assert!(!runs_said("serve --db x said", "demo"));
    assert!(!runs_said("serve --db x status --project demo", "demo"));
    assert!(!runs_said("echo said --project demo", "demo"));
}

#[test]
fn a_project_name_with_a_space_passes_in_every_quoting_form() {
    for command in [
        "serve --db x said --project 'Trade bot'",
        "serve --db x said --project \"Trade bot\"",
        "serve --db x said --project=\"Trade bot\"",
        "serve --db x said --project='Trade bot'",
        "serve --db x said --project Trade\\ bot",
        "& \"C:\\thor2\\serve.exe\" --db \"C:\\my store\\thor.db\" said --project 'Trade bot'",
        "cd x && serve --db x said --project 'Trade bot' | head",
        "serve --db x said --project trade-bot",
    ] {
        assert!(runs_said(command, "Trade bot"), "{command}");
    }
    assert!(!runs_said("serve --db x said --project 'Trade'", "Trade bot"));
    assert!(!runs_said("serve --db x said --project Trade bot", "Trade bot"), "an unquoted space ends the name");
    assert!(!runs_said("serve --db x said --project 'Other bot'", "Trade bot"));
    assert!(runs_said("serve --db x said --project \"Trade bot", "Trade bot"), "an unterminated quote runs to the end of the command");
    assert!(!runs_said("serve --db x said --project \"Trade bot", "Trade bot x"));
}

#[test]
fn a_backslash_before_a_quote_is_literal_in_powershell_and_an_escape_in_bash() {
    let ps = "Set-Location \"C:\\x\\\"; & C:/Users/a/thor2/serve.exe --db y said --project 'Trade bot'";
    assert!(runs_said_in(ps, "Trade bot", true), "PowerShell closes the word at the quote");
    assert!(!runs_said_in(ps, "Trade bot", false), "Bash reads the backslash as an escape");
    assert!(runs_said_in("serve --db \"a \\\"b\\\" c\" said --project demo", "demo", false));
    // Through the transcript reader: the tool name decides.
    let dir = tempfile::tempdir().unwrap();
    let line = |tool: &str| {
        serde_json::json!({ "type": "assistant", "timestamp": "2026-11-20T10:00:00Z",
            "message": { "content": [{ "type": "tool_use", "name": tool, "input": { "command": ps } }] } })
        .to_string()
    };
    std::fs::write(dir.path().join("p.jsonl"), line("PowerShell")).unwrap();
    std::fs::write(dir.path().join("b.jsonl"), line("Bash")).unwrap();
    assert!(printed_in_transcript(&dir.path().join("p.jsonl"), 0, "Trade bot"));
    assert!(!printed_in_transcript(&dir.path().join("b.jsonl"), 0, "Trade bot"));
}

#[test]
fn the_start_notes_own_printed_command_passes_for_a_spaced_name() {
    let db = std::path::Path::new("C:/my store/thor.db");
    for program in [std::path::Path::new("C:/thor2/serve.exe"), std::path::Path::new("serve"), std::path::Path::new("C:/Program Files/thor/serve.exe")] {
        let printed = model::store::said_command_with(program, Some(db), "Trade bot");
        assert!(runs_said(&printed, "Trade bot"), "{printed}");
        // PowerShell form of the same command: call operator in front.
        assert!(runs_said(&format!("& {printed}"), "Trade bot"), "& {printed}");
        assert!(!runs_said(&printed, "Other bot"), "{printed}");
    }
}

// ------------------------------------------------ the fast reader

/// Reads under an expired deadline round after round (each round moves on by
/// at least one line, like a Stop whose time box ran out), through the JSON
/// of the sidecar, and returns the list once it is whole.
fn boxed_rounds(root: &Path, project: &str, since: i64, until: i64, between: &mut dyn FnMut(usize)) -> (Collected, usize) {
    let mut progress = Progress::default();
    let mut rounds = 0;
    loop {
        between(rounds);
        rounds += 1;
        if let Some(done) = collect_resumable(root, project, since, until, Some(Instant::now()), &mut progress) {
            return (done, rounds);
        }
        progress = serde_json::from_str(&serde_json::to_string(&progress).unwrap()).unwrap();
        assert!(rounds < 10_000, "no progress");
    }
}

fn texts(c: &Collected) -> Vec<String> {
    c.list.iter().map(|s| format!("{} {}", s.at_ms, s.text)).collect()
}

fn many(n: i64) -> Vec<String> {
    (0..n).map(|i| user(&at(i), &format!("message number {i} that is long enough to count"), "")).collect()
}

#[test]
fn the_fast_reader_and_the_continued_reader_give_the_list_of_the_full_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let mut lines = many(30);
    // Lines the byte test and the parser must treat as the full read does.
    lines.push(r#"{"type":"assistant","timestamp":"2026-03-02T10:00:00Z","cwd":"CWD","message":{"content":"the word \"user\" in a reply that is long"}}"#.to_string());
    lines.push(r#"{"type": "user", "timestamp": "2026-03-02T10:00:01Z", "cwd": "CWD", "message": {"role": "user", "content": "spaces after the colons in this long line"}}"#.to_string());
    lines.push("not json at all but it says \"user\" and is long enough".to_string());
    lines.push(String::new());
    lines.push(user(&at(40), "last line with a crlf ending that is long enough", "") + "\r");
    session(&root, "a", "s1", &mine, &lines);
    session(&root, "b", "s2", &mine, &many(12));
    let (since, until) = (T0 + 3_500, T0 + 100_000);
    let full = collect_in_full(&root, "demo", since, until);
    assert!(full.list.len() > 20, "{}", full.list.len());
    assert_eq!(collect_in(&root, "demo", since, until), full);
    let (boxed, rounds) = boxed_rounds(&root, "demo", since, until, &mut |_| {});
    assert!(rounds > 5, "the deadline was expired every time: {rounds}");
    assert_eq!(boxed, full);
    assert_eq!(render("demo", &boxed.list), render("demo", &full.list));
}

#[test]
fn a_file_that_grows_between_two_reads_gives_the_full_read_of_the_final_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &many(10));
    let file = root.join("a").join("s1.jsonl");
    let cwd = mine.to_string_lossy().replace('\\', "\\\\");
    let mut grown = false;
    let (got, _) = boxed_rounds(&root, "demo", T0 - 1, T0 + 1_000_000, &mut |round| {
        if round == 4 && !grown {
            grown = true;
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
            // A line cut in the middle first (the writer is not done), then its rest.
            let more = user(&at(50), "appended while the first read was going", "").replace("CWD", &cwd);
            let (a, b) = more.split_at(more.len() / 2);
            write!(f, "\n{a}").unwrap();
            f.flush().unwrap();
            write!(f, "{b}\n{}", user(&at(51), "and a second appended line that is long", "").replace("CWD", &cwd)).unwrap();
        }
    });
    assert!(grown);
    assert_eq!(got, collect_in_full(&root, "demo", T0 - 1, T0 + 1_000_000));
    assert!(got.list.iter().any(|s| s.text.contains("appended while")) && got.list.iter().any(|s| s.text.contains("second appended")));
}

/// Reads under an expired deadline until the list is whole; a reader that
/// never finishes fails the test instead of hanging it.
fn finish(root: &Path, progress: &mut Progress) -> Collected {
    for _ in 0..1_000 {
        if let Some(done) = collect_resumable(root, "demo", T0 - 1, T0 + 1_000_000, Some(Instant::now()), progress) {
            return done;
        }
    }
    panic!("the read never finished");
}

#[test]
fn a_file_replaced_by_a_shorter_or_other_one_is_read_again_from_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &many(40));
    let mut progress = Progress::default();
    for _ in 0..10 {
        assert!(collect_resumable(&root, "demo", T0 - 1, T0 + 1_000_000, Some(Instant::now()), &mut progress).is_none());
    }
    let key = root.join("a").join("s1.jsonl").to_string_lossy().to_string();
    assert!(progress.files[&key].offset > 0 && !progress.files[&key].items.is_empty());
    // Shorter.
    let lines: Vec<String> = (0..5).map(|i| user(&at(i), &format!("a different short file, message {i} long enough"), "")).collect();
    session(&root, "a", "s1", &mine, &lines);
    let got = finish(&root, &mut progress);
    assert_eq!(got, collect_in_full(&root, "demo", T0 - 1, T0 + 1_000_000));
    assert_eq!(got.list.len(), 5);
    // The same length with other bytes at the start: the guard sees it.
    let mut progress = Progress::default();
    for _ in 0..3 {
        let _ = collect_resumable(&root, "demo", T0 - 1, T0 + 1_000_000, Some(Instant::now()), &mut progress);
    }
    let lines: Vec<String> = (0..5).map(|i| user(&at(i), &format!("another short file, same bytes: {i} long enough"), "")).collect();
    let before = std::fs::metadata(&key).unwrap().len();
    session(&root, "a", "s1", &mine, &lines);
    assert_eq!(std::fs::metadata(&key).unwrap().len(), before, "fixture: the rewrite has the same size");
    let got = finish(&root, &mut progress);
    assert_eq!(got, collect_in_full(&root, "demo", T0 - 1, T0 + 1_000_000));
    assert!(got.list.iter().all(|s| s.text.starts_with("another short file")), "{:?}", texts(&got));
}

#[test]
fn a_file_last_modified_before_the_window_is_not_read_and_the_list_is_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &many(5));
    session(&root, "b", "s2", &mine, &[user(&at(60), "a newer session that is long enough to count", "")]);
    let old = std::fs::File::options().write(true).open(root.join("a").join("s1.jsonl")).unwrap();
    old.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(T0 as u64 - 1_000_000)).unwrap();
    drop(old);
    // The window opens after the old file's last change and before its message times:
    // the file is skipped by both readers, and nothing newer is lost.
    let since = T0 - 1;
    let (files, _) = files_of(&root, "demo", since);
    assert_eq!(files.len(), 1);
    let got = collect_in(&root, "demo", since, T0 + 1_000_000);
    assert_eq!(got, collect_in_full(&root, "demo", since, T0 + 1_000_000));
    assert_eq!(got.list.len(), 1);
}

#[test]
fn identical_messages_in_two_sessions_count_once_at_the_oldest_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &[user(&at(30), "keep every answer short and plain please", "")]);
    session(&root, "b", "s2", &mine, &[user(&at(10), "keep every answer short and plain please", ""), user(&at(20), "a second wish that is long enough here", "")]);
    let (got, _) = boxed_rounds(&root, "demo", T0, T0 + 1_000_000, &mut |_| {});
    assert_eq!(got.list.len(), 2);
    assert_eq!(got.list[0].at_ms, T0 + 10_000);
    assert_eq!(got, collect_in_full(&root, "demo", T0, T0 + 1_000_000));
    assert_eq!(collect_in(&root, "demo", T0, T0 + 1_000_000), got);
    // Identical text on both sides of the window's end: the older one that is inside stays.
    assert_eq!(collect_in(&root, "demo", T0, T0 + 15_000).list.len(), 1);
    assert_eq!(collect_in(&root, "demo", T0, T0 + 15_000), collect_in_full(&root, "demo", T0, T0 + 15_000));
}

#[test]
fn a_message_of_nineteen_characters_is_left_out_and_one_of_twenty_stays() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let mine = project_folder(dir.path(), "demo");
    let nineteen = "a".repeat(19);
    let twenty = "b".repeat(20);
    let spaced = format!("c d  e\n{}", "f".repeat(14));
    session(&root, "a", "s1", &mine, &[user(&at(1), &nineteen, ""), user(&at(2), &twenty, ""), user(&at(3), &spaced, "")]);
    let got = collect_in(&root, "demo", T0, T0 + 1_000_000);
    let t: Vec<&str> = got.list.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(t, vec![twenty.as_str(), "c d e ffffffffffffff"]);
    assert_eq!(got, collect_in_full(&root, "demo", T0, T0 + 1_000_000));
}

/// What is left of a start's hard limit is the box: none left reads nothing, plenty reads it all.
#[test]
fn what_is_left_of_the_start_limit_is_the_box() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let db = dir.path().join("store").join("thor.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &many(25));
    let now = T0 / 1000 + 10_000;
    assert!(freeze_within(&db, Some(&root), "demo", now, Duration::ZERO).is_err(), "no time left: pending, progress saved");
    let whole = freeze_within(&db, Some(&root), "demo", now, Duration::from_secs(600)).unwrap().expect("a list");
    assert_eq!(whole.total, 25);
    assert_eq!(freeze(&db, Some(&root), "demo", now).unwrap().expect("a list"), whole, "the same list as the plain call");
}

#[test]
fn a_time_box_that_runs_out_freezes_nothing_and_the_next_call_finishes_the_same_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let db = dir.path().join("store").join("thor.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let mine = project_folder(dir.path(), "demo");
    session(&root, "a", "s1", &mine, &many(25));
    session(&root, "b", "s2", &mine, &many(25).iter().map(|l| l.replace("number", "digit")).collect::<Vec<_>>());
    let now = T0 / 1000 + 10_000;
    let whole = freeze(&db, Some(&root), "demo", now).unwrap().expect("a list");
    assert!(!progress_path(&db, "demo").exists(), "a finished read leaves no progress behind");
    assert_eq!(whole.total, 50);
    let mut pending = 0;
    let got = loop {
        match freeze_within(&db, Some(&root), "demo", now, Duration::ZERO) {
            Err(Pending) => {
                pending += 1;
                assert!(progress_path(&db, "demo").is_file(), "the progress is saved");
                assert!(pending < 1000);
            }
            Ok(frozen) => break frozen.expect("a list"),
        }
    };
    assert!(pending > 1, "{pending}");
    assert_eq!(got, whole);
    assert!(!progress_path(&db, "demo").exists(), "progress is removed once the list is whole");
    // Progress that belongs to another window start is not used.
    let mut stale = Progress { since_ms: 1, files: BTreeMap::new() };
    stale.files.insert("nowhere".to_string(), FileProgress::default());
    std::fs::write(progress_path(&db, "demo"), serde_json::to_string(&stale).unwrap()).unwrap();
    assert_eq!(freeze(&db, Some(&root), "demo", now).unwrap().expect("a list"), whole);
    // A damaged progress file is ignored too.
    std::fs::write(progress_path(&db, "demo"), "{ not json").unwrap();
    assert_eq!(freeze(&db, Some(&root), "demo", now).unwrap().expect("a list"), whole);
}
