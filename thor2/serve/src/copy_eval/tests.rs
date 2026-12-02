use super::*;
use crate::attest::fixture;

const SESSION: &str = "11111111-2222-4333-8444-555555555555";

fn filing_input(text: &str) -> Value {
    json!({"id": "eval-demo-2026-10-26", "kind": "report", "project": "demo", "tags": ["evaluation-report"], "text": text})
}

fn write_filing(root: &Path, text: &str, capture: &str) -> Value {
    let input = filing_input(text);
    fixture::main_transcript(root, SESSION)
        .at("2026-10-26T10:00:00.000Z")
        .let_through(
            "toolu_mark",
            "mcp__thor__mark",
            &json!({"id": "some-note"}),
            "x",
            &format!("queued for the main machine (mark, capture {capture}-m). This connector is a replica"),
        )
        .let_through(
            "toolu_file",
            "mcp__thor__remember",
            &input,
            "x",
            &format!("queued for the main machine (remember, capture {capture}). This connector is a replica"),
        )
        .write();
    input
}

#[test]
fn the_filing_is_read_from_the_transcript_into_a_sealed_attestation() {
    let dir = tempfile::tempdir().unwrap();
    write_filing(dir.path(), "Judged two notes.", "cap-1");
    let files = attest::session_transcripts(dir.path(), SESSION);
    let Filing::Found(att) = find_filing(&files, SESSION, Some("demo")) else { panic!("filing not found") };
    assert_eq!(att.report, "eval-demo-2026-10-26");
    assert_eq!(att.tool_use_id, "toolu_file");
    assert_eq!(att.capture_id, "cap-1");
    assert_eq!(att.text_sha256, text_digest("Judged two notes."));
    assert_eq!(att.attested_at, "2026-10-26T10:00:00.000Z");
    assert_eq!(att.covered, vec![Covered { tool: "mark".into(), id: "some-note".into(), capture_id: "cap-1-m".into() }]);
    assert_eq!(att.seal, att.seal_of());
    assert_eq!(find_filing(&files, SESSION, Some("other")), Filing::None, "another project is not this filing");
}

#[test]
fn a_call_without_a_result_is_pending_and_an_error_result_is_no_filing() {
    let dir = tempfile::tempdir().unwrap();
    fixture::main_transcript(dir.path(), SESSION).call("toolu_file", "mcp__thor__remember", &filing_input("x")).write();
    let files = attest::session_transcripts(dir.path(), SESSION);
    assert_eq!(find_filing(&files, SESSION, None), Filing::Pending);
    let dir = tempfile::tempdir().unwrap();
    fixture::main_transcript(dir.path(), SESSION)
        .let_through("toolu_file", "mcp__thor__remember", &filing_input("x"), "x", "REFUSED: nope")
        .write();
    let files = attest::session_transcripts(dir.path(), SESSION);
    assert_eq!(find_filing(&files, SESSION, None), Filing::None);
}

fn op_for(att: &CopyAttestation, text: &str) -> InboxOp {
    let mut op = InboxOp::new("remember", filing_input(text));
    op.capture_id = att.capture_id.clone();
    op
}

fn good_attestation(text: &str) -> CopyAttestation {
    CopyAttestation {
        v: ATTESTATION_VERSION,
        session: SESSION.into(),
        project: "demo".into(),
        report: "eval-demo-2026-10-26".into(),
        tool_use_id: "toolu_file".into(),
        capture_id: "cap-1".into(),
        text_sha256: text_digest(text),
        attested_at: "2026-10-26T10:00:00.000Z".into(),
        covered: vec![],
        seal: String::new(),
    }
    .sealed()
}

#[test]
fn a_matching_attestation_verifies_and_each_forgery_says_why() {
    let att = good_attestation("Judged two notes.");
    let op = op_for(&att, "Judged two notes.");
    assert_eq!(verify(&att, &op), Ok(()));

    let edited_text = op_for(&att, "Judged ten notes.");
    assert!(verify(&att, &edited_text).unwrap_err().contains("sha256 of the text differs"));

    let mut moved = att.clone();
    moved.tool_use_id = "toolu_other".into();
    assert!(verify(&moved, &op).unwrap_err().contains("own seal"), "a changed field breaks the seal");

    let mut other_session = att.clone();
    other_session.session = "not-a-session".into();
    let other_session = other_session.sealed();
    assert!(verify(&other_session, &op).unwrap_err().contains("not a Claude Code session id"));

    let mut other_capture = att.clone();
    other_capture.capture_id = "cap-2".into();
    let other_capture = other_capture.sealed();
    assert!(verify(&other_capture, &op).unwrap_err().contains("capture cap-2"));
}

#[test]
fn a_configured_connector_is_found_in_claude_json() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("claude.json");
    std::fs::write(&cfg, r#"{"mcpServers":{"thor":{"type":"http","url":"https://mcp.example.com/mcp"}}}"#).unwrap();
    assert!(connector_in(&cfg));
    std::fs::write(&cfg, r#"{"mcpServers":{"thor":{"type":"stdio","command":"mcp"}}}"#).unwrap();
    assert!(!connector_in(&cfg), "a local tool server is no connector");
}

#[test]
fn the_proof_text_is_the_exact_call_and_reads_back_into_the_same_attestation() {
    let att = good_attestation("Judged two notes.");
    let text = proof_text(&att);
    assert!(text.contains("mcp__thor__remember") && text.contains("id: \"eval-attest-cap-1\""), "{text}");
    assert!(text.contains("tags: [\"copy-attestation\"]") && text.contains("project: \"demo\""), "{text}");
    let line = text.lines().find_map(|l| l.strip_prefix("text: ")).expect("the text line");
    assert_eq!(CopyAttestation::from_text(line), Ok(att.clone()));
    assert_eq!(CopyAttestation::from_text(&format!("```json
{line}
```")), Ok(att.clone()), "a code fence around it is tolerated");
    assert_eq!(check_attestation_note("eval-attest-cap-1", Some("demo"), line), Ok(()));
}

#[test]
fn a_changed_attestation_note_is_refused_on_the_spot() {
    let att = good_attestation("Judged two notes.");
    let line = att.to_text();
    let edited = line.replace("toolu_file", "toolu_other");
    assert!(check_attestation_note("eval-attest-cap-1", Some("demo"), &edited).unwrap_err().contains("own seal"));
    assert!(check_attestation_note("eval-attest-cap-1", Some("demo"), "I sent the proof.").unwrap_err().contains("copied exactly"));
    let wrong_id = check_attestation_note("eval-attest-cap-9", Some("demo"), &line).unwrap_err();
    assert!(wrong_id.contains("eval-attest-cap-1") && wrong_id.contains("'demo'"), "{wrong_id}");
    assert!(check_attestation_note("eval-attest-cap-1", Some("other"), &line).is_err());
}

#[test]
fn a_queued_attestation_note_is_recognised_by_the_drain() {
    let att = good_attestation("Judged two notes.");
    let note = |tags: Value, kind: &str| InboxOp::new("remember", json!({"id": "eval-attest-cap-1", "kind": kind, "project": "demo", "tags": tags, "text": att.to_text()}));
    assert!(is_copy_attestation(&note(json!(["copy-attestation"]), "report")));
    assert!(!is_copy_attestation(&note(json!(["evaluation-report"]), "report")), "a report is not its proof");
    assert!(!is_copy_attestation(&note(json!(["copy-attestation"]), "rule")));
    assert!(is_copy_attestation(&InboxOp::new(LEGACY_ATTEST_TOOL, serde_json::to_value(&att).unwrap())));
    let mut pending = Pending::default();
    assert!(absorb(&mut pending, &note(json!(["copy-attestation"]), "report"), 100).unwrap().contains("received"));
    assert_eq!(pending.attests.len(), 1);
    let mangled = InboxOp::new("remember", json!({"id": "x", "kind": "report", "project": "demo", "tags": ["copy-attestation"], "text": "no proof here"}));
    assert!(absorb(&mut pending, &mangled, 100).unwrap_err().contains("does not parse"));
}

fn lines_to_transcript(root: &Path, lines: &[Value]) -> Vec<PathBuf> {
    let mut transcript = fixture::main_transcript(root, SESSION);
    for line in lines {
        transcript.raw(&line.to_string());
    }
    transcript.write();
    attest::session_transcripts(root, SESSION)
}

#[test]
fn a_session_shows_the_connector_by_its_calls_its_queued_replies_or_its_tool_list() {
    let dir = tempfile::tempdir().unwrap();
    let none = lines_to_transcript(dir.path(), &[json!({"type": "user", "message": {"role": "user", "content": "mcp__thor__remember is just a word here"}})]);
    assert!(!session_has_connector(&none), "a word in a prompt proves nothing");
    let other = tempfile::tempdir().unwrap();
    let tool_list = |names: Value| json!({"type": "attachment", "attachment": {"type": "deferred_tools_delta", "addedNames": names}});
    let files = lines_to_transcript(other.path(), &[tool_list(json!(["mcp__a1b2__remember", "mcp__docs__where_used"]))]);
    assert!(!session_has_connector(&files), "two servers: no one of them is THOR's");
    let again = tempfile::tempdir().unwrap();
    let files = lines_to_transcript(again.path(), &[tool_list(json!(["Bash", "mcp__a1b2__remember", "mcp__a1b2__where_used", "mcp__a1b2__lookup"]))]);
    assert!(session_has_connector(&files), "THOR's tool list");
    let called = tempfile::tempdir().unwrap();
    let files = lines_to_transcript(
        called.path(),
        &[json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "mcp__claude_ai_Thor__mark", "input": {"id": "x"}}]}})],
    );
    assert!(session_has_connector(&files), "a call of a THOR tool");
    let replied = tempfile::tempdir().unwrap();
    let files = lines_to_transcript(
        replied.path(),
        &[json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "queued for the main machine (revise, capture c9). This connector is a replica"}]}})],
    );
    assert!(session_has_connector(&files), "a replica's own reply");
}

/// Puts a line that is not valid UTF-8 in front of a transcript.
fn put_bad_line_first(file: &Path) {
    let mut bytes = b"{\"bad\": \"\xff\xfe\"}\n".to_vec();
    bytes.extend(std::fs::read(file).unwrap());
    std::fs::write(file, bytes).unwrap();
}

#[test]
fn a_line_that_is_not_utf8_does_not_hide_the_calls_behind_it() {
    let dir = tempfile::tempdir().unwrap();
    write_filing(dir.path(), "Judged two notes.", "cap-1");
    let files = attest::session_transcripts(dir.path(), SESSION);
    put_bad_line_first(&files[0]);
    let Filing::Found(att) = find_filing(&files, SESSION, Some("demo")) else { panic!("the filing behind a bad line is not found") };
    assert_eq!(att.capture_id, "cap-1");

    let other = tempfile::tempdir().unwrap();
    let called = json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "mcp__thor__mark", "input": {"id": "x"}}]}});
    let files = lines_to_transcript(other.path(), &[called]);
    put_bad_line_first(&files[0]);
    assert!(session_has_connector(&files), "a THOR call behind a bad line still shows the connector");
}
