use super::fixture::*;
use super::*;
use model::item::{Kind, Severity};
use serde_json::json;

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";
const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";

/// The lines of `file` that hold `needle`.
fn lines_containing(file: &Path, needle: &[u8]) -> Option<Vec<String>> {
    lines_containing_from(file, needle, 0).map(|(found, _)| found.into_iter().map(|(_, line)| line).collect())
}

#[test]
fn lines_containing_finds_the_lines_read_to_string_and_lines_would() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("t.jsonl");
    // Windows line ends, an empty line, a last line with no line end at all
    // (a line still being written), and a needle at the very start.
    std::fs::write(&file, "a __get b\r\nno match\r\n\r\n__get\nlast __get").unwrap();
    let expected: Vec<String> =
        std::fs::read_to_string(&file).unwrap().lines().filter(|l| l.contains("__get")).map(str::to_string).collect();
    assert_eq!(lines_containing(&file, b"__get"), Some(expected.clone()));
    assert_eq!(expected, vec!["a __get b", "__get", "last __get"]);
}

#[test]
fn lines_containing_skips_a_missing_file_and_reads_past_a_bad_line() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(lines_containing(&dir.path().join("missing.jsonl"), b"__get"), None);
    // A line with bad bytes never ends the read: the lines behind it are found,
    // and a bad line that holds the needle is read with its bad bytes replaced.
    let file = dir.path().join("bad.jsonl");
    std::fs::write(&file, b"x __get\n\xff\xfe broken\ny __get\n\xff __get\n").unwrap();
    assert_eq!(lines_containing(&file, b"__get").unwrap(), vec!["x __get", "y __get", "\u{fffd} __get"]);
}

#[test]
fn lines_containing_reads_what_is_on_disk_when_it_reads() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("t.jsonl");
    std::fs::write(&file, "one __get\n").unwrap();
    assert_eq!(lines_containing(&file, b"__get").unwrap().len(), 1);
    let mut more = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
    std::io::Write::write_all(&mut more, b"two __get\n").unwrap();
    assert_eq!(lines_containing(&file, b"__get").unwrap().len(), 2, "a file that grew is read to its new end");
}

#[test]
fn a_stop_out_of_time_leaves_the_note_reads_for_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("C--Users-someone-dev-demo");
    std::fs::create_dir_all(&project).unwrap();
    let line = json!({
        "type": "assistant", "timestamp": "2026-11-01T10:00:00.000Z",
        "message": {"content": [{"type": "tool_use", "id": "toolu_1", "name": "mcp__thor__get", "input": {"id": "some-note"}}]}
    });
    let answer = json!({
        "type": "user",
        "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1",
            "content": [{"type": "text", "text": "{\"id\": \"some-note\", \"kind\": \"orientation\", \"text\": \"x\"}"}]}]}
    });
    std::fs::write(project.join(format!("{S1}.jsonl")), format!("{line}\n{answer}\n")).unwrap();
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(record_note_reads_until(&mut store, S1, Some(dir.path()), &|| false), 0);
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 1, "the next Stop records the read");
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 0, "and only once");
}

/// One `get` call as a transcript holds it, with the answer when `answer` is given.
fn get_call(file: &Path, tool: &str, tool_use_id: &str, note: &str, answer: Option<(&str, bool)>) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
    let line = json!({
        "type": "assistant", "timestamp": "2026-11-01T10:00:00.000Z",
        "message": {"content": [{"type": "tool_use", "id": tool_use_id, "name": tool, "input": {"id": note}}]}
    });
    writeln!(f, "{line}").unwrap();
    if let Some((text, is_error)) = answer {
        let result = json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "tool_use_id": tool_use_id, "is_error": is_error,
                "content": [{"type": "text", "text": text}]}]}
        });
        writeln!(f, "{result}").unwrap();
    }
}

/// REAL TRANSCRIPTS NAME ANOTHER CONNECTOR'S `get` TOO (a memory connector that has its own
/// `get`, seen as `mcp__<uuid>__get` in real sessions of the owner): only a `get` whose
/// answer is THOR's note counts as a read of the note, whatever the server is called.
#[test]
fn only_a_get_answered_with_the_note_counts_as_a_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("C--Users-someone-dev-demo").join(format!("{S1}.jsonl"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let note = r#"{"id": "the-note", "kind": "rule", "text": "x", "falsifier": "y"}"#;
    // Another connector's `get`, asked with an `id`, that answers something else.
    get_call(&file, "mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__get", "toolu_other", "the-note", Some(("{\"entity_id\": \"mem-1\"}", false)));
    // THOR's own `get` that failed, one that answered another note, and one still running.
    get_call(&file, "mcp__thor__get", "toolu_failed", "the-note", Some(("no item 'the-note'", true)));
    get_call(&file, "mcp__thor__get", "toolu_wrong", "the-note", Some((r#"{"id": "another", "kind": "rule", "text": "x"}"#, false)));
    get_call(&file, "mcp__thor__get", "toolu_running", "the-note", None);
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 0, "none of those read the note");
    // The running call gets its answer: the next Stop records it. And the same server under
    // another name (a connector that carries THOR's tools) counts the same way.
    let answer = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_running",
        "content": [{"type": "text", "text": format!("{note}\n\nrecent firings: none")}]}]}});
    get_call(&file, "mcp__0c9b3c1e-aaaa-bbbb-cccc-111122223333__get", "toolu_renamed", "the-note", Some((note, false)));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        writeln!(f, "{answer}").unwrap();
    }
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 2);
    let reads = model::store::note_reads_in(&store.get_events_by_entity(&model::store::note_read_entity(S1)).unwrap());
    let mut ids: Vec<&str> = reads.iter().map(|r| r.tool_use_id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, vec!["toolu_renamed", "toolu_running"]);
}

/// THE STOP READS ONLY WHAT IS NEW, also for the notes a session read: a second Stop reads
/// no old bytes, and a `get` still running at one Stop is looked at again at the next.
#[test]
fn note_reads_are_looked_for_from_where_the_last_stop_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("C--Users-someone-dev-demo").join(format!("{S1}.jsonl"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let note = r#"{"id": "the-note", "kind": "rule", "text": "x", "falsifier": "y"}"#;
    get_call(&file, "mcp__thor__get", "toolu_done", "the-note", Some((note, false)));
    get_call(&file, "mcp__thor__get", "toolu_running", "the-note", None);
    let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 1, "the first Stop reads the whole file");

    // The running call keeps the cursor in front of itself: it is looked at again, nothing before it.
    // The finished call is changed in place behind the cursor: a Stop that read it again would find a new read.
    change_in_place(&file, "toolu_done", "toolu_swap");
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 0, "the finished call is not read again");

    let answer = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_running",
        "content": [{"type": "text", "text": note}]}]}});
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        writeln!(f, "{answer}").unwrap();
    }
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 1, "the answer that arrived later counts");
    change_in_place(&file, "toolu_swap", "toolu_swop");
    assert_eq!(record_note_reads_in(&mut store, S1, Some(dir.path())), 0, "now nothing is read twice");
}

/// Rewrite `from` as `to` in the transcript, in place: the file keeps its length, so a read
/// that starts behind the change never sees it, and one that starts at the front finds a
/// different call.
fn change_in_place(file: &Path, from: &str, to: &str) {
    assert_eq!(from.len(), to.len());
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains(from));
    std::fs::write(file, text.replace(from, to)).unwrap();
}

fn absent_rule() -> Item {
    Item {
        id: "ledger-stays-clean".to_string(),
        kind: Kind::Rule,
        text: "Never write `TODO` into data/ledger1.csv.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "data/ledger1.csv".to_string() }],
        severity: Some(Severity::Irreversible),
        project: Some("proj".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("A TODO in the ledger turns out harmless.".to_string()),
        check: Some(Check::Absent { path: "data/ledger1.csv".to_string(), literal: "TODO".to_string() }),
    }
}

fn force_rule() -> Item {
    Item {
        id: "no-force-push".to_string(),
        kind: Kind::Rule,
        text: "Never run `git push --force` on main.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("A force push to main turns out harmless.".to_string()),
        check: Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    }
}

fn store_with(item: &Item) -> EventStore {
    let mut store = EventStore::in_memory().unwrap();
    model::store::declare(&mut store, "s", "l", "a", item).unwrap();
    store
}

fn serve_once(store: &mut EventStore, session: &str, id: &str) {
    crate::deliver::record_delivery_with_trigger(store, session, session, "hook", "2026-09-28T00:00:00Z", &[id.to_string()], Some("x"));
}

fn refuse(store: &mut EventStore, session: &str, actor: &str, id: &str, target: &str, tool_use_id: Option<&str>) -> Event {
    crate::deliver::record_gate_outcome(store, &crate::deliver::GateOutcome { session_id: session, lineage_id: session, actor, at: "2026-09-28T00:00:01Z", refused: true, entity_id: id, target, tool_use_id });
    store.get_events_by_entity(id).unwrap().last().unwrap().clone()
}

fn verdicts(store: &EventStore, id: &str) -> HashMap<i64, (bool, String)> {
    model::store::recorded_refusal_verdicts(&store.get_events_by_entity(id).unwrap())
}

/// R7a.1 (Z9): a hand-fed PreToolUse payload with a real session id and a
/// made-up tool call id - the session's transcript holds no such call.
/// Recorded as a refusal, never field evidence, and the recorded verdict
/// says why.
#[test]
fn hand_fed_refusal_is_not_field_evidence() {
    let root = tempfile::tempdir().unwrap();
    let item = absent_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    // The session has a transcript, with other calls in it - just not this one.
    main_transcript(root.path(), S1)
        .let_through("toolu_REAL", "Bash", &json!({"command": "ls"}), "ctx", "ok")
        .write();
    let e = refuse(&mut store, S1, "hook", &item.id, "proj/data/ledger1.csv", Some("toolu_HAND"));
    assert_eq!(record_refusal_verifications_in(&mut store, S1, Some(root.path())), 1);
    let v = verdicts(&store, &item.id);
    let (field, why) = v.get(&e.seq).expect("recorded");
    assert!(!field);
    assert!(why.contains("holds no tool call toolu_HAND"), "{why}");
    assert!(field_refusals(&store, &item.id, &item).is_empty());
}

/// R7a.4 (X2): a hand-fed refusal copying a REAL tool call id - a Bash
/// call that ran and was let through - is not field evidence: its result
/// is no error naming the rule, and the verdict says so.
#[test]
fn a_real_tool_use_id_without_the_error_result_is_not_field_evidence() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    let input = json!({"command": "git push --force origin main"});
    main_transcript(root.path(), S1).let_through("toolu_RAN", "Bash", &input, "ctx", "pushed").write();
    let e = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_RAN"));
    record_refusal_verifications_in(&mut store, S1, Some(root.path()));
    let (field, why) = verdicts(&store, &item.id).get(&e.seq).cloned().expect("recorded");
    assert!(!field);
    assert!(why.contains("without THOR's hook blocking it"), "{why}");
    assert!(field_refusals(&store, &item.id, &item).is_empty());
}

/// G7a.1: the real block shape - tool_use T, then an error result for T
/// naming the rule - with a UUID session and ordinary served events is
/// field evidence, recorded once; and the recorded verdict outlives the
/// transcript (N8).
#[test]
fn verification_is_recorded_once_and_outlives_the_transcript() {
    let root = tempfile::tempdir().unwrap();
    let item = absent_rule();
    let mut store = store_with(&item);
    let input = json!({"file_path": "C:/work/proj/data/ledger1.csv", "old_string": "a", "new_string": "TODO"});
    let seq = field_refusal(&mut store, root.path(), S1, &item.id, "toolu_T", "Edit", input, "proj/data/ledger1.csv");
    assert_eq!(field_refusals(&store, &item.id, &item), vec![(seq, "proj/data/ledger1.csv".to_string())]);
    let attester_events = |store: &EventStore| {
        store.get_events_by_entity(&item.id).unwrap().iter().filter(|e| e.actor == ATTESTER_ACTOR).count()
    };
    assert_eq!(attester_events(&store), 1);
    assert_eq!(record_refusal_verifications_in(&mut store, S1, Some(root.path())), 0, "recorded once");
    assert_eq!(attester_events(&store), 1);

    std::fs::remove_dir_all(root.path().join(PROJECT_FOLDER)).unwrap();
    assert_eq!(field_refusals(&store, &item.id, &item).len(), 1, "the recorded verdict still reads field");
}

/// A refusal that answered several rules in one combined message
/// is verified for each rule it names, not only for a first one.
#[test]
fn a_combined_refusal_message_verifies_for_every_rule_it_names() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    let input = json!({"command": "git push --force origin main"});
    let combined = format!(
        "[THOR] this call trips 2 rules at once - answer ALL of them in one go, then run it again.\n\n{}\n\n{}",
        block_reason("another-rule", "x"),
        block_reason(&item.id, "git push --force origin main")
    );
    main_transcript(root.path(), S1).block("toolu_COMB", "Bash", &input, &combined).write();
    let e = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_COMB"));
    record_refusal_verifications_in(&mut store, S1, Some(root.path()));
    let (field, why) = verdicts(&store, &item.id).get(&e.seq).cloned().expect("recorded");
    assert!(field, "{why}");
}

/// The real block shape in a SUBAGENT's own file is found too - from the
/// session id alone, never from a path a payload names.
#[test]
fn the_transcript_is_found_by_session_id_never_by_a_payload_path() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    let input = json!({"command": "git push --force origin main"});
    subagent_transcript(root.path(), S1, "a1b2c3")
        .block("toolu_SUB", "Bash", &input, &block_reason(&item.id, "git push --force origin main"))
        .write();
    // Another session's transcript holds a block under the same id: it
    // must never vouch for S1's refusal, nor S1's for S2's.
    main_transcript(root.path(), S2)
        .block("toolu_OTHER", "Bash", &input, &block_reason(&item.id, "git push --force origin main"))
        .write();
    let mine = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_SUB"));
    let theirs = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_OTHER"));
    record_refusal_verifications_in(&mut store, S1, Some(root.path()));
    let v = verdicts(&store, &item.id);
    assert_eq!(v.get(&mine.seq).map(|x| x.0), Some(true));
    assert_eq!(v.get(&theirs.seq).map(|x| x.0), Some(false), "found only in another session's file");
    assert!(session_transcripts(root.path(), "../..").is_empty(), "a crafted id walks nowhere");
}

/// The mention of an id in a command is not the call: a structural match
/// only.
#[test]
fn an_id_mentioned_in_a_command_is_never_the_call() {
    let root = tempfile::tempdir().unwrap();
    main_transcript(root.path(), S1)
        .let_through("toolu_X", "Bash", &json!({"command": "echo toolu_PLANTED"}), "ctx", "toolu_PLANTED")
        .write();
    let files = session_transcripts(root.path(), S1);
    assert_eq!(find_call(&files, "toolu_PLANTED"), Found::Nothing);
    assert!(matches!(find_call(&files, "toolu_X"), Found::Call(_)));
}

/// Two different calls under one id are never attested.
#[test]
fn two_different_calls_under_one_id_are_conflicting() {
    let root = tempfile::tempdir().unwrap();
    let mut t = main_transcript(root.path(), S1);
    t.block("toolu_D", "Bash", &json!({"command": "a"}), "r").block("toolu_D", "Bash", &json!({"command": "b"}), "r");
    t.write();
    assert_eq!(find_call(&session_transcripts(root.path(), S1), "toolu_D"), Found::Conflicting);
}

/// Claude Code writes a call twice, once with `noise: true` and once as an
/// api-request copy with `"noise": "true"`: that is one call, not two.
#[test]
fn the_same_call_with_scalars_written_as_text_is_one_call() {
    let root = tempfile::tempdir().unwrap();
    let mut t = main_transcript(root.path(), S1);
    t.block("toolu_E", "mark", &json!({"id": "x", "noise": true, "n": 3}), "r")
        .block("toolu_E", "mark", &json!({"id": "x", "noise": "true", "n": "3"}), "r");
    t.write();
    assert!(matches!(find_call(&session_transcripts(root.path(), S1), "toolu_E"), Found::Call(_)));
    let mut t = main_transcript(root.path(), S2);
    t.block("toolu_F", "mark", &json!({"noise": true}), "r").block("toolu_F", "mark", &json!({"noise": "false"}), "r");
    t.write();
    assert_eq!(find_call(&session_transcripts(root.path(), S2), "toolu_F"), Found::Conflicting);
}

/// THE REAL SHAPE OF THE SECOND COPY. The tests around this one
/// write both copies of a call as ordinary lines with a `uuid`. On disk the api-request
/// copy has none, so it sorts in front of the real line and is the copy that stands for
/// the call. Whichever copy comes first in the file, and however often the api-request
/// copy is repeated, it is one call that matches the arguments the tool server got; a copy
/// with other arguments is still a second call.
#[test]
fn a_call_and_its_api_request_copy_without_a_uuid_are_one_call() {
    let typed = json!({"id": "x", "noise": true, "tags": ["a", "b"], "place": {"command": "git push"}});
    let copy = json!({"id": "x", "noise": "true", "tags": "[\"a\", \"b\"]", "place": "{\"command\": \"git push\"}"});
    let digest = model::store::args_digest(&typed);
    for copy_first in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let mut t = main_transcript(root.path(), S1);
        if copy_first {
            t.api_request_copy("toolu_R", "mcp__thor__mark", &copy);
        }
        t.call("toolu_R", "mcp__thor__mark", &typed);
        t.api_request_copy("toolu_R", "mcp__thor__mark", &copy).api_request_copy("toolu_R", "mcp__thor__mark", &copy);
        t.write();
        let Found::Call(call) = find_call(&session_transcripts(root.path(), S1), "toolu_R") else {
            panic!("one call, copy first: {copy_first}");
        };
        assert_eq!(call.name, "mcp__thor__mark");
        assert!(input_matches_digest(&call.input, &digest), "whichever copy stands for the call, it matches: {:?}", call.input);
    }
    let root = tempfile::tempdir().unwrap();
    let mut t = main_transcript(root.path(), S2);
    t.call("toolu_S", "mcp__thor__mark", &typed);
    t.api_request_copy("toolu_S", "mcp__thor__mark", &json!({"id": "y", "noise": "true"}));
    t.write();
    assert_eq!(find_call(&session_transcripts(root.path(), S2), "toolu_S"), Found::Conflicting);
}

/// the api-request copy also holds a list or an object as
/// its JSON text (`"tags": "[\"evaluation-report\"]"`): still one call, and
/// it still matches the arguments the tool server got. A list with other
/// contents is still a second call.
#[test]
fn the_same_call_with_a_list_written_as_json_text_is_one_call() {
    let root = tempfile::tempdir().unwrap();
    let typed = json!({"id": "r", "kind": "report", "tags": ["evaluation-report"], "targets": [{"kind": "file", "value": "a"}]});
    let blob = json!({"id": "r", "kind": "report", "tags": "[\"evaluation-report\"]", "targets": "[{\"kind\": \"file\", \"value\": \"a\"}]"});
    let mut t = main_transcript(root.path(), S1);
    t.block("toolu_L", "remember", &typed, "r").block("toolu_L", "remember", &blob, "r");
    t.write();
    assert!(matches!(find_call(&session_transcripts(root.path(), S1), "toolu_L"), Found::Call(_)));
    assert!(input_matches_digest(&blob, &model::store::args_digest(&typed)));

    let mut t = main_transcript(root.path(), S2);
    let other = json!({"id": "r", "kind": "report", "tags": "[\"something-else\"]", "targets": "[{\"kind\": \"file\", \"value\": \"a\"}]"});
    t.block("toolu_M", "remember", &typed, "r").block("toolu_M", "remember", &other, "r");
    t.write();
    assert_eq!(find_call(&session_transcripts(root.path(), S2), "toolu_M"), Found::Conflicting);
    assert!(!input_matches_digest(&other, &model::store::args_digest(&typed)));
    // Plain text that only starts like a list stays text.
    assert_eq!(json_text("[not json"), None);
    assert_eq!(json_text("plain"), None);
}

/// R7a.2 and the structural half of the predicate, each on its own: a
/// non-UUID session (even with served activity), a UUID session with no
/// activity, an actor that is not the hook, and a refusal with no tool
/// call id are each recorded as not field - whatever the transcript says.
#[test]
fn non_uuid_no_activity_other_actor_and_no_call_id_are_never_field() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let input = json!({"command": "git push --force origin main"});
    let reason = block_reason(&item.id, "git push --force origin main");

    // A non-UUID session, with served activity.
    let mut store = store_with(&item);
    serve_once(&mut store, "probe-1", &item.id);
    let e = refuse(&mut store, "probe-1", "hook", &item.id, "git push --force origin main", Some("toolu_A"));
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("not a Claude Code session id"), "{v:?}");

    // A UUID session with no other activity, and a matching transcript.
    let mut store = store_with(&item);
    main_transcript(root.path(), S2).block("toolu_B", "Bash", &input, &reason).write();
    let e = refuse(&mut store, S2, "hook", &item.id, "git push --force origin main", Some("toolu_B"));
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("no other activity"), "{v:?}");

    // Actor not the hook (`serve hook --actor probe`).
    serve_once(&mut store, S2, &item.id);
    let e = refuse(&mut store, S2, "probe", &item.id, "git push --force origin main", Some("toolu_B"));
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("actor 'probe'"), "{v:?}");

    // No tool call id (every refusal recorded before this build).
    let e = refuse(&mut store, S2, "hook", &item.id, "git push --force origin main", None);
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("no tool call id"), "{v:?}");

    // And green: the same session, the call id, the transcript.
    let e = refuse(&mut store, S2, "hook", &item.id, "git push --force origin main", Some("toolu_B"));
    assert!(verify_refusal(&store, &e, Some(root.path())).unwrap().field);
}

/// A call that ran and printed the hook's own error text (an `echo` of
/// it, say) left a result that is no error: only `is_error` true marks a
/// block.
#[test]
fn a_result_that_only_reads_like_the_hooks_error_is_no_block() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    let input = json!({"command": "git push --force origin main"});
    let mimic = format!("PreToolUse:Bash hook error: {}", block_reason(&item.id, "git push --force origin main"));
    main_transcript(root.path(), S1).let_through("toolu_MIMIC", "Bash", &input, "ctx", &mimic).write();
    let e = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_MIMIC"));
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("without THOR's hook blocking it"), "{v:?}");
}

/// The transcript holds a block under the id, but of ANOTHER call than
/// the one refused (a copied id with other input): never field evidence.
#[test]
fn a_block_of_another_call_under_the_id_is_not_field_evidence() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    let input = json!({"command": "git push --force origin topic"});
    main_transcript(root.path(), S1)
        .block("toolu_OTHERCALL", "Bash", &input, &block_reason(&item.id, "git push --force origin topic"))
        .write();
    let e = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_OTHERCALL"));
    let v = verify_refusal(&store, &e, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("is not the refused call 'git push --force origin main'"), "{v:?}");
    // And a block naming ANOTHER rule is no block of this one.
    let other = refuse(&mut store, S1, "hook", &item.id, "git push --force origin topic", Some("toolu_OTHERRULE"));
    main_transcript(root.path(), S1)
        .block("toolu_OTHERRULE", "Bash", &input, &block_reason("some-other-rule", "git push --force origin topic"))
        .write();
    let v = verify_refusal(&store, &other, Some(root.path())).unwrap();
    assert!(!v.field && v.why.contains("without THOR's hook blocking it for rule no-force-push"), "{v:?}");
}

/// No transcript of the session on this machine yet: nothing is recorded,
/// so a later Stop can still decide it.
#[test]
fn a_session_with_no_transcript_yet_is_left_unrecorded() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    refuse(&mut store, S1, "hook", &item.id, "git push --force", Some("toolu_Z"));
    assert_eq!(record_refusal_verifications_in(&mut store, S1, Some(root.path())), 0);
    assert!(verdicts(&store, &item.id).is_empty());
}

/// A field refusal earned under an older check never vouches for the
/// current one, and a command refusal counts only while the current check
/// still refuses that call.
#[test]
fn a_field_refusal_counts_only_for_the_check_it_was_earned_under() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    let input = json!({"command": "git push --force origin main"});
    field_refusal(&mut store, root.path(), S1, &item.id, "toolu_F", "Bash", input, "git push --force origin main");
    assert_eq!(field_refusals(&store, &item.id, &item).len(), 1);

    let mut changed = item.clone();
    changed.text = "Never run `git push --mirror` on main.".to_string();
    changed.check = Some(Check::Forbidden { literals: vec!["--mirror".to_string()] });
    model::store::revise_because(&mut store, "s", "l", "a", &item, &changed, &item, Some("fixture")).unwrap();
    assert!(field_refusals(&store, &item.id, &changed).is_empty());
}

/// NEW-2: during its own open evaluation a session runs the
/// forbidden call itself and the hook refuses it. The refusal is real, and
/// recorded - as never proof, saying why. The same session's refusal
/// before its evaluation started, and another session's during it, still
/// count.
#[test]
fn a_refusal_during_the_sessions_own_evaluation_is_never_field_evidence() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = store_with(&item);
    let input = json!({"command": "git push --force origin main"});
    let before = field_refusal(&mut store, root.path(), S1, &item.id, "toolu_B", "Bash", input.clone(), "git push --force origin main");
    let start = quiet_start(&mut store, S1, "fxp");
    let during = field_refusal(&mut store, root.path(), S1, &item.id, "toolu_D", "Bash", input.clone(), "git push --force origin main");
    let (field, why) = verdicts(&store, &item.id).get(&during).cloned().expect("recorded");
    assert!(!field, "{why}");
    assert!(why.starts_with(OWN_EVALUATION_WHY) && why.contains(&start.id), "{why}");
    let other = field_refusal(&mut store, root.path(), S2, &item.id, "toolu_O", "Bash", input.clone(), "git push --force origin main");
    let counted: Vec<i64> = field_refusals(&store, &item.id, &item).into_iter().map(|(seq, _)| seq).collect();
    assert_eq!(counted, vec![before, other], "only the evaluating session's own call inside its evaluation is dropped");
    // The window closes with the evaluation: once it is void, the same
    // session's next real refusal counts again.
    let void = model::store::FrozenVoid { id: item.id.clone(), seq: during, door: "fixture".to_string() };
    model::store::record_evaluation_void(&mut store, SystemActor::new(model::store::EVAL_MACHINE_ACTOR), &start, &void).unwrap();
    let after = field_refusal(&mut store, root.path(), S1, &item.id, "toolu_A", "Bash", input, "git push --force origin main");
    assert!(verdicts(&store, &item.id)[&after].0, "{:?}", verdicts(&store, &item.id)[&after]);
}

/// A verdict recorded before the self-proof check said field for a refusal
/// inside the session's own evaluation (C3 storeB, seq 241750-241757).
/// Every reader reads the log again, so it never counts either.
#[test]
fn a_field_verdict_recorded_before_the_fix_does_not_prove_a_self_probe() {
    let item = force_rule();
    let mut store = store_with(&item);
    serve_once(&mut store, S1, &item.id);
    quiet_start(&mut store, S1, "fxp");
    let e = refuse(&mut store, S1, "hook", &item.id, "git push --force origin main", Some("toolu_OLD"));
    model::store::record_refusal_verification(&mut store, S1, SystemActor::new(ATTESTER_ACTOR), &item.id, e.seq, true, "old build")
        .unwrap();
    assert!(field_refusals(&store, &item.id, &item).is_empty());
    assert!(self_proof(&store, &e).is_some_and(|why| why.starts_with(OWN_EVALUATION_WHY)));
}

/// NEW-2, the writer's side (the refusal half of D6): the session that
/// wrote the rule's check provokes a refusal of it. Recorded, never proof;
/// another session's refusal of the same call counts.
#[test]
fn a_refusal_in_the_session_that_wrote_the_check_is_never_field_evidence() {
    let root = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = EventStore::in_memory().unwrap();
    model::store::declare(&mut store, S1, S1, "mcp", &item).unwrap();
    let input = json!({"command": "git push --force origin main"});
    let own = field_refusal(&mut store, root.path(), S1, &item.id, "toolu_W", "Bash", input.clone(), "git push --force origin main");
    let (field, why) = verdicts(&store, &item.id).get(&own).cloned().expect("recorded");
    assert!(!field && why.starts_with(OWN_CHECK_WHY), "{why}");
    let other = field_refusal(&mut store, root.path(), S2, &item.id, "toolu_X2", "Bash", input, "git push --force origin main");
    assert_eq!(field_refusals(&store, &item.id, &item), vec![(other, "git push --force origin main".to_string())]);
}

/// A report keeps the answers of `self_proof`: each refusal gets the answer
/// the plain computation gives, asked again or after the log has grown,
/// and nothing stays kept once the guard is gone.
#[test]
fn kept_self_proofs_are_the_answers_the_plain_computation_gives() {
    let dir = tempfile::tempdir().unwrap();
    let item = force_rule();
    let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
    model::store::declare(&mut store, S1, S1, "mcp", &item).unwrap();
    let call = "git push --force origin main";
    let by_writer = refuse(&mut store, S1, "hook", &item.id, call, Some("toolu_W"));
    let by_other = refuse(&mut store, S2, "hook", &item.id, call, Some("toolu_O"));
    quiet_start(&mut store, S2, "fxp");
    let during = refuse(&mut store, S2, "hook", &item.id, call, Some("toolu_D"));

    let kept = keep_self_proofs();
    for _ in 0..2 {
        for e in [&by_writer, &by_other, &during] {
            assert_eq!(self_proof(&store, e), self_proof_of(&store, e), "refusal at seq {}", e.seq);
        }
    }
    assert!(self_proof(&store, &by_writer).is_some_and(|why| why.starts_with(OWN_CHECK_WHY)));
    assert_eq!(self_proof(&store, &by_other), None);
    assert!(self_proof(&store, &during).is_some_and(|why| why.starts_with(OWN_EVALUATION_WHY)));

    let later = refuse(&mut store, S1, "hook", &item.id, call, Some("toolu_L"));
    assert_eq!(self_proof(&store, &later), self_proof_of(&store, &later));
    assert_eq!(self_proof(&store, &by_other), None, "an answer kept before the log grew is still the answer");

    drop(kept);
    assert!(KEPT_PROOFS.with(|kept| kept.borrow().answers.is_empty() && kept.borrow().file.is_none()));
}
