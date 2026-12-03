use super::*;

/// The transcript a Stop looks at is read from disk once, however many of the
/// Stop's steps ask for it: the prompt and commands of the turn and the
/// no-project check share one read.
#[test]
fn a_stop_reads_its_transcript_once_for_every_step_that_looks_at_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello there\"}}\n").unwrap();
    let payload = serde_json::json!({ "transcript_path": path.to_str().unwrap() });
    let transcript = StopTranscript::of(&payload);

    let (prompt, _commands) = transcript.turn_view();
    let _again = transcript.turn_view();
    assert!(transcript.text().is_some_and(|t| t.contains("hello there")));
    assert_eq!(prompt, "hello there");
    assert_eq!(transcript.reads(), 1, "the file must be read once for the whole Stop");
}

/// A payload with no transcript, or one that is gone, gives an empty view and
/// is never retried.
#[test]
fn a_missing_transcript_gives_an_empty_view() {
    let none = StopTranscript::of(&serde_json::json!({}));
    assert_eq!(none.turn_view(), (String::new(), Vec::new()));
    assert_eq!(none.reads(), 0);

    let gone = StopTranscript::of(&serde_json::json!({ "transcript_path": "Z:/no/such/transcript.jsonl" }));
    assert!(gone.text().is_none() && gone.text().is_none());
    assert_eq!(gone.reads(), 1, "a failed read is remembered, not repeated");
}
