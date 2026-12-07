//! A note bound to `SendMessage to=<helper>` is shown only when the call goes to a
//! helper agent this session started.

use super::*;
use serde_json::json;
use std::io::Write;

const HELPER: &str = "a527cf075bca57a99";

fn conditional_note() -> LiveItem {
    let mut c = base("helper-note", Kind::Orientation);
    c.item.text = "A message to a running helper does not redirect it.".to_string();
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "SendMessage to=<helper>".to_string() }];
    c
}

fn plain_note() -> LiveItem {
    let mut c = base("plain-note", Kind::Orientation);
    c.item.text = "Every message wakes somebody.".to_string();
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "SendMessage".to_string() }];
    c
}

fn transcript_with_helper() -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, r#"{{"type":"user","message":"hi"}}"#).unwrap();
    writeln!(file, r#"{{"toolUseResult":{{"status":"async_launched","agentId":"{HELPER}"}}}}"#).unwrap();
    file
}

/// The input the hook builds for a SendMessage call to `to`.
fn send_message(to: &str, transcript: Option<&std::path::Path>) -> ServeInput {
    let mut input = ServeInput::default();
    input.add_tool_name("SendMessage");
    input.add_call_input(&json!({ "to": to, "message": "go on" }));
    input.add_transcript(transcript.map(std::path::Path::to_path_buf));
    input
}

#[test]
fn a_helper_in_the_transcript_shows_the_note() {
    let transcript = transcript_with_helper();
    let items = [conditional_note(), plain_note()];
    let shown = ids(select(&items, &send_message(HELPER, Some(transcript.path()))));
    assert_eq!(shown, vec!["helper-note".to_string(), "plain-note".to_string()]);
}

#[test]
fn a_session_name_does_not() {
    let transcript = transcript_with_helper();
    let items = [conditional_note(), plain_note()];
    for to in ["Trade bot", "local_074e09ec-1234"] {
        let shown = ids(select(&items, &send_message(to, Some(transcript.path()))));
        assert_eq!(shown, vec!["plain-note".to_string()], "to={to}");
    }
}

#[test]
fn without_a_readable_transcript_the_note_stays_silent() {
    let items = [conditional_note(), plain_note()];
    for transcript in [None, Some(std::path::Path::new("Z:/no/such/transcript.jsonl"))] {
        let shown = ids(select(&items, &send_message(HELPER, transcript)));
        assert_eq!(shown, vec!["plain-note".to_string()], "{transcript:?}");
    }
}

#[test]
fn another_tool_is_never_reached() {
    let transcript = transcript_with_helper();
    let mut input = ServeInput::default();
    input.add_tool_name("Agent");
    input.add_call_input(&json!({ "to": HELPER }));
    input.add_transcript(Some(transcript.path().to_path_buf()));
    assert!(select(&[conditional_note(), plain_note()], &input).is_empty());
}
