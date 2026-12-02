use super::*;

const S: &str = "5e1f0c3a-0000-4000-8000-00000000c10c";

/// This session's own minutes in `project` since `since_unix`, from its transcript tail.
fn session_minutes_from_transcript(root: &Path, session: &str, project: &str, since_unix: Option<i64>) -> i64 {
    minutes_in(&session_timeline(root, session), project, since_unix)
}

fn project_dir(home: &Path, name: &str) -> PathBuf {
    let dir = home.join("checkouts").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".thor-project"), format!("{name}\n")).unwrap();
    dir
}

/// The session's own minutes per project, from its transcript: each
/// line is attributed to the project its `cwd` resolves to, a folder of
/// no project keeps the project before it, and only the work since the
/// given instant counts.
#[test]
fn the_transcript_gives_the_sessions_own_minutes_in_each_project() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let beta = project_dir(home.path(), "beta");
    let scratch = home.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let t0 = 1_790_000_000;
    fixture::work_in(&root, S, &alpha, t0, 25);
    fixture::work_in(&root, S, &scratch, t0 + 26 * 60, 5);
    fixture::work_in(&root, S, &beta, t0 + 40 * 60, 12);
    let timeline = session_timeline(&root, S);
    assert_eq!(minutes_in(&timeline, "alpha", None), 25 + 1 + 5, "the scratch folder keeps alpha (D4)");
    assert_eq!(minutes_in(&timeline, "beta", None), 12);
    assert_eq!(minutes_in(&timeline, "alpha", Some(t0 + 20 * 60)), 4 + 1 + 5, "only gaps between lines after the evaluation");
    assert_eq!(session_minutes_from_transcript(&root, S, "beta", None), 12);
    assert_eq!(projects_in(&timeline), vec!["alpha".to_string(), "beta".to_string()]);
    assert_eq!(session_minutes_from_transcript(&root, "not-a-session", "alpha", None), 0);
}

/// A helper's file last written long before the evaluation the work is counted from is not
/// opened; the main file and a helper still writing are, and the minutes after that evaluation
/// are the same as with every file read.
#[test]
fn a_helper_file_older_than_the_evaluation_is_not_read() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let t0 = 1_790_000_000;
    fixture::work_in(&root, S, &alpha, t0, 12);
    let main = session_transcripts(&root, S).into_iter().next().unwrap();
    let helpers = main.parent().unwrap().join(S).join("subagents");
    std::fs::create_dir_all(&helpers).unwrap();
    let line = |unix: i64| {
        serde_json::json!({"type": "assistant", "timestamp": crate::time::iso8601_from_unix(unix), "cwd": alpha.to_string_lossy(), "isSidechain": true})
            .to_string()
    };
    let write = |name: &str, lines: Vec<String>, modified: i64| {
        let path = helpers.join(name);
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified as u64);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
    };
    let evaluation = t0 + 100 * 60;
    // Finished a day before the evaluation: nothing in it counts after the evaluation.
    write("agent-old.jsonl", vec![line(t0 - 86_400), line(t0 - 86_400 + 60)], t0 - 86_400 + 60);
    // Still writing after the evaluation.
    write("agent-new.jsonl", vec![line(evaluation + 60), line(evaluation + 120), line(evaluation + 180)], evaluation + 180);
    let all = session_timeline(&root, S);
    let recent = session_timeline_since(&root, S, Some(evaluation));
    assert_eq!(all.len() - recent.len(), 2, "only the old helper's two lines are left out");
    assert_eq!(minutes_in(&recent, "alpha", Some(evaluation)), minutes_in(&all, "alpha", Some(evaluation)));
    assert_eq!(minutes_in(&recent, "alpha", Some(evaluation)), 2);
    assert_eq!(session_timeline_since(&root, S, None).len(), all.len());
}

/// Q10's cross-check: a turn that began in the project before the
/// newest one ended with a Stop there.
#[test]
fn an_earlier_turn_is_read_from_the_typed_prompts() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let beta = project_dir(home.path(), "beta");
    let t0 = 1_790_000_000;
    fixture::work_in(&root, S, &alpha, t0, 3);
    let one = session_timeline(&root, S);
    assert!(!earlier_turn_in(&one, "alpha"), "one turn: this Stop is the first");
    fixture::main_transcript(&root, S).stop_block("[THOR] a block is feedback, never a typed prompt").write();
    assert!(!earlier_turn_in(&session_timeline(&root, S), "alpha"));
    fixture::work_in(&root, S, &beta, t0 + 600, 3);
    let two = session_timeline(&root, S);
    assert!(earlier_turn_in(&two, "alpha"), "the first turn began in alpha");
    assert!(!earlier_turn_in(&two, "beta"), "beta's only turn is the newest");
}

fn typed(text: &str) -> String {
    serde_json::json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
}

fn call(tool: &str) -> String {
    serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [
        {"type": "text", "text": "looking"},
        {"type": "tool_use", "id": "toolu_1", "name": tool, "input": {"file_path": "C:/x/routine.md"}}
    ]}})
    .to_string()
}

fn result() -> String {
    serde_json::json!({"type": "user", "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "toolu_1", "content": "text of the file"}
    ]}})
    .to_string()
}

/// THE FIRST TURN THAT ONLY READS: one
/// typed prompt and nothing but reads since is "still reading"; any other
/// tool, a second prompt, a turn with no tool call, a compaction or a
/// helper's own lines change the answer toward asking.
#[test]
fn a_first_turn_that_only_read_files_is_told_from_the_others() {
    let reading = [typed("run the routine in routine.md"), call("Read"), result(), call("Grep"), result(), call("Glob"), result()];
    assert!(first_turn_only_read_in(&reading));
    let stop_feedback = [reading.to_vec(), vec![typed("Stop hook feedback:\n[THOR] shorten it"), call("Read"), result()]].concat();
    assert!(first_turn_only_read_in(&stop_feedback), "a hold's feedback is no second prompt");

    let ran_a_command = [typed("go"), call("Read"), result(), call("Bash"), result()];
    assert!(!first_turn_only_read_in(&ran_a_command), "a command is work");
    let edited = [typed("go"), call("Read"), result(), call("Edit"), result()];
    assert!(!first_turn_only_read_in(&edited));
    let launched = [typed("go"), call("Agent"), result()];
    assert!(!first_turn_only_read_in(&launched), "launching a helper is not reading");
    let second_prompt = [typed("go"), call("Read"), result(), typed("and now?"), call("Read"), result()];
    assert!(!first_turn_only_read_in(&second_prompt), "only the first turn is protected");
    let no_calls = [typed("what is 2+2")];
    assert!(!first_turn_only_read_in(&no_calls), "no reads, nothing to protect");
    assert!(!first_turn_only_read_in(Vec::<&str>::new()));
    let compacted = [
        serde_json::json!({"type": "user", "isCompactSummary": true, "message": {"role": "user", "content": "summary"}}).to_string(),
        typed("go"),
        call("Read"),
        result(),
    ];
    assert!(!first_turn_only_read_in(&compacted), "a compacted session is not at its start");
    let helper_ran_a_command = [
        typed("go"),
        call("Read"),
        serde_json::json!({"type": "assistant", "isSidechain": true, "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": "ls"}}]}})
        .to_string(),
    ];
    assert!(first_turn_only_read_in(&helper_ran_a_command), "a helper's own lines are not this session's turn");
    assert!(!first_turn_only_read_in(["not json".to_string(), typed("go")]), "no calls, no claim");
}

#[test]
fn the_read_only_first_turn_is_read_from_the_main_transcript_file_only() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    assert!(!first_turn_only_read(&root, S), "no transcript");
    let mut transcript = fixture::main_transcript(&root, S);
    let stamped = |line: String| {
        let mut v: Value = serde_json::from_str(&line).unwrap();
        v["cwd"] = serde_json::json!(alpha.to_string_lossy());
        v["timestamp"] = serde_json::json!("2026-10-19T10:00:00.000Z");
        v.to_string()
    };
    for line in [typed("run the routine"), call("Read"), result()] {
        transcript.raw(&stamped(line));
    }
    transcript.write();
    assert!(first_turn_only_read(&root, S));
    assert!(!first_turn_only_read(&root, "not-a-session"));
    let mut more = fixture::main_transcript(&root, S);
    more.raw(&stamped(call("Bash"))).write();
    assert!(!first_turn_only_read(&root, S), "a command since");
}

/// One bounded read: only the last `TRANSCRIPT_TAIL_BYTES` of a file are
/// read, so a line before them - however it is timed - is not.
#[test]
fn only_the_tail_of_a_long_transcript_is_read() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let t0 = 1_790_000_000;
    let file = fixture::work_in(&root, S, &alpha, t0, 20);
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        let pad = format!("{{\"type\":\"progress\",\"pad\":\"{}\"}}\n", "x".repeat(1000));
        for _ in 0..(TRANSCRIPT_TAIL_BYTES / 1000 + 10) {
            f.write_all(pad.as_bytes()).unwrap();
        }
    }
    fixture::work_in(&root, S, &alpha, t0 + 21 * 60, 4);
    assert_eq!(session_minutes_from_transcript(&root, S, "alpha", None), 4, "the first 20 minutes sit before the tail");
}

/// A read that starts midway in a file sees first lines with no working folder; they belong to
/// the project of the last line before the start that has one, as in a read from byte 0.
#[test]
fn lines_without_a_folder_after_since_keep_the_project_of_the_line_before_the_start() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let _beta = project_dir(home.path(), "beta");
    let t0 = 1_790_000_000;
    let file = fixture::work_in(&root, S, &alpha, t0, 5);
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        // 400 lines of about a kilobyte, one a second, none of which names a folder.
        for second in 0..400 {
            let line = serde_json::json!({
                "type": "assistant", "timestamp": crate::time::iso8601_from_unix(t0 + 10 * 60 + second), "pad": "x".repeat(1000),
            });
            writeln!(f, "{line}").unwrap();
        }
    }
    assert!(std::fs::metadata(&file).unwrap().len() > 4 * SEARCH_SPAN_BYTES, "the search must start midway");
    let since = t0 + 10 * 60 + 100;
    let from_zero = session_timeline(&root, S);
    let after = session_timeline_after(&root, S, since);
    for project in ["alpha", "beta"] {
        assert_eq!(
            minutes_in(&after, project, Some(since)),
            minutes_in(&from_zero, project, Some(since)),
            "{project}: the same as a read from byte 0"
        );
    }
    assert_eq!(minutes_in(&after, "alpha", Some(since)), 4);
    assert_eq!(minutes_in(&after, "beta", Some(since)), 0, "the lines are alpha's, not every project's");
}

/// THE CROSS-CHECK READS EVERY LINE AFTER THE EVALUATION. A long session's file is far bigger
/// than the tail the Stop reads, so a count from the tail was too low and doctor warned that
/// the sidecar was wrong when it was right. Read from the first line after `since`, the early
/// lines count; the Stop's tail read is unchanged.
#[test]
fn a_file_longer_than_the_tail_is_counted_from_the_first_line_after_since() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("projects");
    let alpha = project_dir(home.path(), "alpha");
    let t0 = 1_790_000_000;
    let file = fixture::work_in(&root, S, &alpha, t0, 30);
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        let pad = format!(
            "{{\"type\":\"progress\",\"timestamp\":\"{}\",\"pad\":\"{}\"}}\n",
            crate::time::iso8601_from_unix(t0 + 30 * 60),
            "x".repeat(1000)
        );
        for _ in 0..(TRANSCRIPT_TAIL_BYTES / 1000 + 10) {
            f.write_all(pad.as_bytes()).unwrap();
        }
    }
    fixture::work_in(&root, S, &alpha, t0 + 31 * 60, 4);
    assert!(std::fs::metadata(&file).unwrap().len() > TRANSCRIPT_TAIL_BYTES);
    let since = t0 + 5 * 60;
    let whole = session_timeline_after(&root, S, since);
    // The 24 minutes from the line after `since` to the pad, the minute to the next prompt, and its 4.
    assert_eq!(minutes_in(&whole, "alpha", Some(since)), 24 + 1 + 4);
    let tail = session_timeline_since(&root, S, Some(since));
    assert_eq!(minutes_in(&tail, "alpha", Some(since)), 1 + 4, "the Stop's quick tail read misses the early lines");
    // Nothing before `since` is handed back that the search could have skipped: the whole
    // file is not read when the evaluation is recent.
    let late = session_timeline_after(&root, S, t0 + 31 * 60);
    assert!(late.len() < whole.len() / 2, "{} against {}", late.len(), whole.len());
    assert_eq!(minutes_in(&late, "alpha", Some(t0 + 31 * 60)), 3, "the prompt line itself is not after since");
}
