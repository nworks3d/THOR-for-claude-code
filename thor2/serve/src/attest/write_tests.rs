//! The second half: a write's session identity, in flight and at the Stop.

use super::fixture::*;
use super::*;
use model::item::{Kind, TargetKind};
use serde_json::json;

const S: &str = SESSION;
const TOOL: &str = "mcp__thor__remember";

fn args() -> Value {
    json!({
        "id": "fx-rule",
        "kind": "rule",
        "text": "Run git status before a commit to see what is staged.",
        "targets": [{"kind": "command", "value": "git status"}],
        "falsifier": "A commit made without git status never staged the wrong file."
    })
}

fn item() -> Item {
    Item {
        id: "fx-rule".to_string(),
        kind: Kind::Rule,
        text: "Run git status before a commit to see what is staged.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git status".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("A commit made without git status never staged the wrong file.".to_string()),
        check: None,
    }
}

/// The write as the tool server makes it: stamped, under the session hint.
fn write(store: &mut EventStore, session: &str, att: &Att) -> Event {
    model::store::declare_in_scoped(store, session, "mcp", "mcp", &item(), None, None, None, Some(att)).unwrap()
}

fn result_text(seq: i64) -> String {
    format!("stored 'fx-rule' (Rule, event seq {seq})")
}

/// Claude Code's own order: the tool_use line,
/// the call (the writer sees the line), then the hook's attachments and
/// the result.
fn real_call(store: &mut EventStore, root: &Path, transcript: &mut Transcript, id: &str) -> Event {
    transcript.call(id, TOOL, &args()).write();
    let att = att_for_call(&meta(id), Some(S), &args(), "remember", Some(root));
    assert_eq!(att.inflight.as_deref(), Some(model::store::INFLIGHT_SEEN), "{att:?}");
    let event = write(store, S, &att);
    let marker = write_marker(TOOL, Some(id), Some(&args())).unwrap();
    transcript
        .hook_context(id, TOOL, &format!("Background facts about the owner's setup.\n{marker}"))
        .result(id, &result_text(event.seq))
        .write();
    event
}

fn attested(v: Option<WriteAttestation>) -> (String, Option<String>, PathBuf) {
    match v {
        Some(WriteAttestation::Attested { session, agent_id, file }) => (session, agent_id, file),
        other => panic!("expected attested, got {other:?}"),
    }
}

fn unattested(v: Option<WriteAttestation>) -> String {
    match v {
        Some(WriteAttestation::Unattested(why)) => why,
        other => panic!("expected unattested, got {other:?}"),
    }
}

fn write_verdicts(store: &EventStore) -> HashMap<i64, model::store::WriteVerdict> {
    model::store::recorded_write_verdicts(&store.get_events_by_entity("fx-rule").unwrap())
}

/// G12.1: the tool_use, THOR's marker in a PreToolUse attachment, and a
/// result naming the write's own seq attest it - and each of the three
/// is needed (the red halves below and in the next tests).
#[test]
fn verify_accepts_tool_use_marker_and_result() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let event = real_call(&mut store, root.path(), &mut main_transcript(root.path(), S), "toolu_G1");
    let att = model::store::att_of(&event.body).expect("the body carries att");
    assert_eq!(att.tool_use_id.as_deref(), Some("toolu_G1"));
    assert_eq!(att.session_hint.as_deref(), Some(S));
    assert_eq!(event.session_id, S, "the session column is the hint");
    let (session, agent, file) = attested(verify_write(&event, Some(root.path())));
    assert_eq!((session.as_str(), agent), (S, None));
    assert!(file.ends_with(format!("{S}.jsonl")), "{}", file.display());

    // Red: a write stamped with no tool call id is never attested.
    let bare = Att { tool_use_id: None, ..att };
    let mut other = item();
    other.id = "fx-other".to_string();
    other.text = "Run git diff before a push to see what leaves.".to_string();
    let e = model::store::declare_in_scoped(&mut store, S, "mcp", "mcp", &other, None, None, None, Some(&bare)).unwrap();
    assert_eq!(unattested(verify_write(&e, Some(root.path()))), "no toolUseId in the call's _meta");
}

/// A hand-fed hook run prints the marker into a Bash tool_result, never
/// into a hook attachment: the write is not attested.
#[test]
fn marker_in_a_bash_tool_result_does_not_attest() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut t = main_transcript(root.path(), S);
    t.call("toolu_M", TOOL, &args()).write();
    let att = att_for_call(&meta("toolu_M"), Some(S), &args(), "remember", Some(root.path()));
    let event = write(&mut store, S, &att);
    let marker = write_marker(TOOL, Some("toolu_M"), Some(&args())).unwrap();
    let hook_output = json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": marker}}).to_string();
    t.let_through("toolu_BASH", "Bash", &json!({"command": "serve hook < payload.json"}), "ctx", &hook_output)
        .result("toolu_M", &result_text(event.seq))
        .write();
    let why = unattested(verify_write(&event, Some(root.path())));
    assert!(why.contains("no THOR hook marker for toolu_M"), "{why}");
}

/// R12.3: a genuine tool call id replayed with one argument changed.
#[test]
fn digest_mismatch_does_not_attest() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut t = main_transcript(root.path(), S);
    let genuine = real_call(&mut store, root.path(), &mut t, "toolu_D");
    assert!(matches!(verify_write(&genuine, Some(root.path())), Some(WriteAttestation::Attested { .. })));
    let mut changed = args();
    changed["text"] = json!("Run git status before a commit to see what is staged, always.");
    let in_flight = check_call_in_flight(&meta("toolu_D"), Some(S), &changed, "remember", Some(root.path()));
    assert_eq!(in_flight, InFlight::SideDoor("the arguments differ from the ones Claude Code sent for toolu_D".to_string()));
    let att = att_for_call(&meta("toolu_D"), Some(S), &changed, "remember", Some(root.path()));
    let mut replay = item();
    replay.id = "fx-rule-replayed".to_string();
    replay.text = "Run git diff before a push to see what leaves the machine.".to_string();
    let e = model::store::declare_in_scoped(&mut store, S, "mcp", "mcp", &replay, None, None, None, Some(&att)).unwrap();
    t.result("toolu_D", &format!("stored 'fx-rule-replayed' (Rule, event seq {})", e.seq)).write();
    assert_eq!(unattested(verify_write(&e, Some(root.path()))), "the arguments differ from the ones Claude Code sent");

    // The Stop's recorder reads the transcripts once for both writes and
    // judges each against the one call they both name.
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 2);
    let genuine_verdict = write_verdicts(&store).remove(&genuine.seq).expect("recorded");
    assert!(genuine_verdict.attested, "{genuine_verdict:?}");
    let replayed = model::store::recorded_write_verdicts(&store.get_events_by_entity("fx-rule-replayed").unwrap());
    let replay_verdict = replayed.get(&e.seq).expect("recorded");
    assert!(!replay_verdict.attested, "{replay_verdict:?}");
    assert_eq!(replay_verdict.why, "the arguments differ from the ones Claude Code sent");
}

/// A mark whose transcript holds the call with `"noise": "true"` (Claude
/// Code's api-request copy) while the tool server received `noise: true`
/// is the same call: attested. A different id or verdict is still not.
#[test]
fn mark_with_noise_text_in_the_transcript_attests() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let tool = "mcp__thor__mark";
    let sent = json!({"id": "b-1", "noise": true});
    let mut t = main_transcript(root.path(), S);
    t.call("toolu_N", tool, &json!({"id": "b-1", "noise": "true"})).write();
    let att = att_for_call(&meta("toolu_N"), Some(S), &sent, "mark", Some(root.path()));
    assert_eq!(att.inflight.as_deref(), Some(model::store::INFLIGHT_SEEN), "{att:?}");
    let event = crate::mark::record_noise(&mut store, S, "mcp", "mcp", "2026-09-28T00:00:02Z", "b-1", Some(&att)).unwrap();
    let marker = write_marker(tool, Some("toolu_N"), Some(&sent)).unwrap();
    t.hook_context("toolu_N", tool, &marker).result("toolu_N", &format!("marked: b-1 (event seq {})", event.seq)).write();
    assert!(matches!(verify_write(&event, Some(root.path())), Some(WriteAttestation::Attested { .. })));

    // Red: a different verdict or a different id is still a side door.
    let useful = json!({"id": "b-1"});
    let why = check_call_in_flight(&meta("toolu_N"), Some(S), &useful, "mark", Some(root.path()));
    assert!(matches!(why, InFlight::SideDoor(_)), "{why:?}");
    let other = json!({"id": "b-2", "noise": true});
    let why = check_call_in_flight(&meta("toolu_N"), Some(S), &other, "mark", Some(root.path()));
    assert!(matches!(why, InFlight::SideDoor(_)), "{why:?}");
    let flipped = json!({"id": "b-1", "noise": false});
    let why = check_call_in_flight(&meta("toolu_N"), Some(S), &flipped, "mark", Some(root.path()));
    assert!(matches!(why, InFlight::SideDoor(_)), "{why:?}");
}

/// The real shape of a noise mark with a place: Claude Code keeps the call
/// once as typed and once as an api-request copy with the scalars as text.
/// Both are one call, so the mark is attested, and the retry of the same
/// mark (a new tool call) is attested too - never a side door.
#[test]
fn a_noise_mark_with_a_place_and_its_api_request_copy_attests_and_so_does_the_retry() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let tool = "mcp__thor__mark";
    let sent = json!({"id": "b-1", "noise": true, "place": "command: git push"});
    let copy = json!({"id": "b-1", "noise": "true", "place": "command: git push"});
    let mut t = main_transcript(root.path(), S);
    for tool_use in ["toolu_N1", "toolu_N2"] {
        t.call(tool_use, tool, &sent).call(tool_use, tool, &copy);
    }
    t.write();
    for tool_use in ["toolu_N1", "toolu_N2"] {
        let att = att_for_call(&meta(tool_use), Some(S), &sent, "mark", Some(root.path()));
        assert_eq!(att.inflight.as_deref(), Some(model::store::INFLIGHT_SEEN), "{tool_use}: {att:?}");
        let event = crate::mark::record_noise(&mut store, S, "mcp", "mcp", "2026-09-28T00:00:02Z", "b-1", Some(&att)).unwrap();
        let marker = write_marker(tool, Some(tool_use), Some(&sent)).unwrap();
        t.hook_context(tool_use, tool, &marker).result(tool_use, &format!("marked: b-1 (event seq {})", event.seq)).write();
        assert!(matches!(verify_write(&event, Some(root.path())), Some(WriteAttestation::Attested { .. })), "{tool_use}");
    }
}

/// A line that is not valid text never hides the calls after it.
#[test]
fn a_line_that_is_not_valid_text_does_not_end_the_file() {
    let bytes: Vec<u8> = [b"first\r\n".as_slice(), &[0xff, 0xfe, b'x', b'\n'], b"third\n", b"last without an end"].concat();
    let read: Vec<(String, u64)> = text_lines_with_len(std::io::Cursor::new(bytes.clone())).collect();
    assert_eq!(read.len(), 4, "{read:?}");
    assert_eq!((read[0].0.as_str(), read[2].0.as_str(), read[3].0.as_str()), ("first", "third", "last without an end"));
    assert!(read[1].0.ends_with('x'), "the bad bytes are replaced, the rest of the line is kept: {:?}", read[1]);
    assert_eq!(read.iter().map(|(_, len)| len).sum::<u64>(), bytes.len() as u64 + 1, "the lengths add up to the file (the last line has no end)");
}

/// The owner stops a remember while it runs. The write was made, Claude Code saved its own
/// rejection text as the result and no hook line. That call is the session's own and
/// counts; an error result with any other text is judged normally.
#[test]
fn a_write_the_owner_cut_off_counts_and_another_error_does_not() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut t = main_transcript(root.path(), S);
    t.call("toolu_C", TOOL, &args()).write();
    let att = att_for_call(&meta("toolu_C"), Some(S), &args(), "remember", Some(root.path()));
    let event = write(&mut store, S, &att);
    assert!(verify_write(&event, Some(root.path())).is_none(), "no result yet: still running");
    t.error_result("toolu_C", "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file).").write();
    assert!(matches!(verify_write(&event, Some(root.path())), Some(WriteAttestation::Attested { .. })), "the call the owner cut off is the session's own");

    let other_root = tempfile::tempdir().unwrap();
    let mut other_store = EventStore::in_memory().unwrap();
    let mut o = main_transcript(other_root.path(), S);
    o.call("toolu_D", TOOL, &args()).write();
    let att = att_for_call(&meta("toolu_D"), Some(S), &args(), "remember", Some(other_root.path()));
    let event = write(&mut other_store, S, &att);
    o.error_result("toolu_D", "MCP error -32000: connection closed").write();
    let why = unattested(verify_write(&event, Some(other_root.path())));
    assert!(why.contains("no THOR hook marker"), "{why}");
}

/// The result must name THIS write's seq, exactly: a replayed real id
/// names another one, and a longer number is not this one.
#[test]
fn result_naming_another_seq_does_not_attest() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut t = main_transcript(root.path(), S);
    t.call("toolu_R", TOOL, &args()).write();
    let att = att_for_call(&meta("toolu_R"), Some(S), &args(), "remember", Some(root.path()));
    let event = write(&mut store, S, &att);
    let marker = write_marker(TOOL, Some("toolu_R"), Some(&args())).unwrap();
    t.hook_context("toolu_R", TOOL, &marker).result("toolu_R", &format!("stored 'fx-rule' (Rule, event seq {}0)", event.seq)).write();
    let why = unattested(verify_write(&event, Some(root.path())));
    assert!(why.contains(&format!("names no 'event seq {}'", event.seq)), "{why}");
    assert!(names_seq("x (event seq 12)", 12) && !names_seq("x (event seq 123)", 12));
}

/// G12.2: a subagent's lines live in its own file under the session's
/// folder; found from the session id alone, attested with its agent id.
#[test]
fn subagent_call_under_the_session_folder_attests_with_its_agent_id() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut sub = subagent_transcript(root.path(), S, "a1");
    let event = real_call(&mut store, root.path(), &mut sub, "toolu_SUB1");
    let (session, agent, file) = attested(verify_write(&event, Some(root.path())));
    assert_eq!((session.as_str(), agent.as_deref()), (S, Some("a1")));
    assert!(file.ends_with("agent-a1.jsonl"), "{}", file.display());
}

/// K21: the writer refuses nothing on a line merely not on disk; only
/// positive evidence makes a side door.
#[test]
fn in_flight_refuses_only_on_positive_evidence() {
    let root = tempfile::tempdir().unwrap();
    let empty = serde_json::Map::new();
    let check = |meta: &serde_json::Map<String, Value>, env: Option<&str>, a: &Value, tool: &str| {
        check_call_in_flight(meta, env, a, tool, Some(root.path()))
    };
    assert_eq!(check(&empty, Some(S), &args(), "remember"), InFlight::SideDoor("no toolUseId in the call's _meta".to_string()));
    assert_eq!(
        check(&meta("toolu_E"), None, &args(), "remember"),
        InFlight::SideDoor("no CLAUDE_CODE_SESSION_ID in the server's environment".to_string())
    );
    assert_eq!(check(&meta("toolu_E"), Some(S), &args(), "remember"), InFlight::Unseen, "no transcript yet");
    main_transcript(root.path(), S).let_through("toolu_OTHER", "Bash", &json!({"command": "ls"}), "ctx", "ok").write();
    assert_eq!(check(&meta("toolu_E"), Some(S), &args(), "remember"), InFlight::Unseen, "not on disk yet");
    main_transcript(root.path(), S).call("toolu_E", TOOL, &args()).write();
    assert_eq!(check(&meta("toolu_E"), Some(S), &args(), "remember"), InFlight::Seen);
    assert!(matches!(check(&meta("toolu_E"), Some(S), &json!({"id": "x"}), "remember"), InFlight::SideDoor(_)));
    assert!(matches!(check(&meta("toolu_E"), Some(S), &args(), "revise"), InFlight::SideDoor(_)));
}

/// G12.3: a call whose tool_use line is not on disk while it runs is
/// stored (inflight "unseen", nothing refused); a Stop before its lines
/// exist records nothing, and the Stop after they do attests it.
#[test]
fn an_unseen_call_is_stored_and_verified_at_stop() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let att = att_for_call(&meta("toolu_U"), Some(S), &args(), "remember", Some(root.path()));
    assert_eq!(att.inflight.as_deref(), Some(model::store::INFLIGHT_UNSEEN));
    let event = write(&mut store, S, &att);
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 0, "no transcript yet: undecided");
    let mut t = main_transcript(root.path(), S);
    t.call("toolu_U", TOOL, &args()).write();
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 0, "still running: undecided");
    let marker = write_marker(TOOL, Some("toolu_U"), Some(&args())).unwrap();
    t.hook_context("toolu_U", TOOL, &marker).result("toolu_U", &result_text(event.seq)).write();
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 1);
    assert!(write_verdicts(&store).get(&event.seq).is_some_and(|v| v.attested && v.session == S), "{:?}", write_verdicts(&store));
}

/// R12.4: a side door whose `_meta` carries the id of a REAL Bash call
/// already in the transcript - recorded as a side door in flight, stored
/// (nothing refuses it here), and recorded unattested at the Stop.
#[test]
fn a_bash_tool_use_id_in_meta_is_a_side_door() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    main_transcript(root.path(), S).let_through("toolu_B", "Bash", &json!({"command": "ls"}), "ctx", "ok").write();
    let att = att_for_call(&meta("toolu_B"), Some(S), &args(), "remember", Some(root.path()));
    assert_eq!(att.inflight.as_deref(), Some(model::store::INFLIGHT_SIDE_DOOR));
    assert_eq!(att.side_door.as_deref(), Some("toolu_B is a Bash call, not mcp__thor__remember"));
    let event = write(&mut store, S, &att);
    assert_eq!(model::store::att_of(&event.body).unwrap().side_door.as_deref(), att.side_door.as_deref());
    record_write_verifications_in(&mut store, S, Some(root.path()));
    let verdict = write_verdicts(&store).remove(&event.seq).expect("recorded");
    assert!(!verdict.attested && verdict.why == "toolu_B is a Bash call, not mcp__thor__remember", "{verdict:?}");
}

/// Field test 5 (D5): at filing, a finished write is attested on the spot;
/// a verdict, and a call that does not check out, wait for the Stop (and
/// the second is never recorded as false early).
#[test]
fn finished_writes_are_attested_at_filing_and_the_rest_waits_for_the_stop() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let mut t = main_transcript(root.path(), S);
    let genuine = real_call(&mut store, root.path(), &mut t, "toolu_G");
    // A replay of the same call id with another text: it does not check out.
    let mut changed = args();
    changed["text"] = json!("Run git diff before a push to see what leaves the machine, always.");
    let att = att_for_call(&meta("toolu_G"), Some(S), &changed, "remember", Some(root.path()));
    let mut replay = item();
    replay.id = "fx-rule-replayed".to_string();
    replay.text = "Run git diff before a push to see what leaves the machine.".to_string();
    let replayed = model::store::declare_in_scoped(&mut store, S, "mcp", "mcp", &replay, None, None, None, Some(&att)).unwrap();
    t.result("toolu_G", &format!("stored 'fx-rule-replayed' (Rule, event seq {})", replayed.seq)).write();
    let mark = attested_mark_unverified(&mut store, root.path(), S, "fx-rule", false, "toolu_H");

    assert_eq!(attest_finished_writes_in(&mut store, S, Some(root.path())), 1, "only the genuine write");
    assert!(write_verdicts(&store).get(&genuine.seq).is_some_and(|v| v.attested), "{:?}", write_verdicts(&store));
    assert!(!write_verdicts(&store).contains_key(&mark), "a verdict is left to the Stop");
    let replay_records = model::store::recorded_write_verdicts(&store.get_events_by_entity("fx-rule-replayed").unwrap());
    assert!(replay_records.is_empty(), "a call that does not check out is not recorded false early");

    // The Stop then decides the other two, as before.
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 2);
    assert!(write_verdicts(&store).get(&mark).is_some_and(|v| v.attested));
    let replay_records = model::store::recorded_write_verdicts(&store.get_events_by_entity("fx-rule-replayed").unwrap());
    assert!(replay_records.get(&replayed.seq).is_some_and(|v| !v.attested));
}

/// Recorded once, by the attester, and read back from the record alone.
#[test]
fn verification_is_recorded_once() {
    let root = tempfile::tempdir().unwrap();
    let mut store = EventStore::in_memory().unwrap();
    let event = real_call(&mut store, root.path(), &mut main_transcript(root.path(), S), "toolu_O");
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 1);
    assert_eq!(record_write_verifications_in(&mut store, S, Some(root.path())), 0, "recorded once");
    let records = store.get_events_by_entity("fx-rule").unwrap();
    let by_attester = records.iter().filter(|e| e.actor == ATTESTER_ACTOR).count();
    assert_eq!(by_attester, 1);
    assert!(model::store::attested_write_seqs(&store).unwrap().contains(&event.seq));
    std::fs::remove_dir_all(root.path().join(PROJECT_FOLDER)).unwrap();
    assert!(model::store::attested_write_seqs(&store).unwrap().contains(&event.seq), "the record outlives the transcript");
    // Another session's Stop never verifies this session's writes.
    let other = "373e8610-8130-490d-ac29-56aa98709fd1";
    assert_eq!(record_write_verifications_in(&mut store, other, Some(root.path())), 0);
}

/// The marker is for THOR's write tools only, and names the digest of
/// the arguments the hook saw.
#[test]
fn the_marker_names_the_call_and_its_argument_digest() {
    let digest = model::store::args_digest(&args());
    assert_eq!(
        write_marker(TOOL, Some("toolu_X"), Some(&args())),
        Some(format!("[THOR] write attested: toolu_X {}", &digest[..16]))
    );
    for tool in ["mcp__thor__lookup", "mcp__thor__get", "Bash", "remember", "mcp__thor__shelve"] {
        assert_eq!(write_marker(tool, Some("toolu_X"), Some(&args())), None, "{tool}");
    }
    assert_eq!(write_marker(TOOL, None, Some(&args())), None);
}
