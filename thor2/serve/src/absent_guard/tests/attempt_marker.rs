use super::*;

/// The block marker is not keyed on the file alone: if it were, the first
/// refusal in a session would disarm this guard for that file, and every later
/// write to it, including one carrying a different and forbidden change, would
/// pass unexamined. A different write to the same file is judged again.
#[test]
fn a_different_attempt_on_the_same_file_is_judged_again() {
    let first = attempt_key("src/config.rs", Some("a harmless line"));
    let second = attempt_key("src/config.rs", Some("a line carrying the forbidden literal"));
    assert_ne!(first, second, "a different write to the same file must get its own verdict");
    let marked = mark_blocked_text(None, "s1", &first).unwrap();
    let markers = read_blocked(&marked);
    assert!(already_blocked(&markers, "s1", &first));
    assert!(!already_blocked(&markers, "s1", &second), "the different write has not been blocked yet");
}

/// The other half, and the reason the marker exists at all: an agent that
/// retries the IDENTICAL write must not be blocked forever. A gate that
/// cannot be satisfied is a gate people learn to route around.
#[test]
fn the_same_attempt_twice_still_passes_the_second_time() {
    let once = attempt_key("src/config.rs", Some("exactly the same text"));
    let twice = attempt_key("src/config.rs", Some("exactly the same text"));
    assert_eq!(once, twice, "an unchanged retry must keep its loop protection");
    // The first refusal is recorded under the key; the identical retry finds it there and is let through.
    let markers = read_blocked(&mark_blocked_text(None, "s1", &once).unwrap());
    assert!(already_blocked(&markers, "s1", &twice), "the identical retry is recognised as already blocked once");
}

/// An unknown tool shape carries no readable text. Inventing a key from
/// nothing would re-arm the guard on every single call and turn the loop
/// protection off by accident, so it falls back to the old behaviour.
#[test]
fn an_unreadable_payload_falls_back_to_the_bare_target() {
    assert_eq!(attempt_key("src/config.rs", None), "src/config.rs");
}

// ------------------------------------------------------------- marker

/// The fingerprint is not taken over `new_string` alone: replacing "alpha" with "x"
/// and replacing "beta" with "x" are two different attempts, not a repeat.
#[test]
fn two_edits_with_the_same_replacement_but_different_targets_are_two_attempts() {
    let one = serde_json::json!({"old_string": "alpha", "new_string": "x"});
    let two = serde_json::json!({"old_string": "beta", "new_string": "x"});
    let key_one = attempt_key("f.rs", attempt_text("Edit", Some(&one)).as_deref());
    let key_two = attempt_key("f.rs", attempt_text("Edit", Some(&two)).as_deref());
    assert_ne!(key_one, key_two, "two different edits must not share one attempt key");

    // And the same edit twice still is one attempt, which is the whole
    // point of having a key at all.
    let again = serde_json::json!({"old_string": "alpha", "new_string": "x"});
    assert_eq!(key_one, attempt_key("f.rs", attempt_text("Edit", Some(&again)).as_deref()));

    // The separator is load-bearing: without it ("ab","c") and ("a","bc")
    // would concatenate to the same string.
    let split_one = serde_json::json!({"old_string": "ab", "new_string": "c"});
    let split_two = serde_json::json!({"old_string": "a", "new_string": "bc"});
    assert_ne!(
        attempt_key("f.rs", attempt_text("Edit", Some(&split_one)).as_deref()),
        attempt_key("f.rs", attempt_text("Edit", Some(&split_two)).as_deref())
    );
}

#[test]
fn every_refusal_message_names_a_readable_rule_id() {
    // The gate's telemetry reads the id back out of the wording, so the
    // wording is load-bearing. All four builders, plus an escalated
    // repeat, which must still parse.
    let content = block_message("a-1", "no dashes", "a - b", "-");
    let location = location_block_message("a-2", "keep out", "secrets/", "secrets/key.txt");
    let missing = format!(
        "[THOR] rule {} requires this to stay in {} (\"{}\"); it is missing from what is about to be written: \"{}\"",
        "a-3", "NOTES.md", "keep the header", "header"
    );
    for (message, expected) in [(&content, "a-1"), (&location, "a-2"), (&missing, "a-3")] {
        assert_eq!(rule_id_of(message), Some(expected), "{message}");
        assert_eq!(rule_id_of(&escalated(message)), Some(expected), "escalated: {message}");
    }
    assert_eq!(rule_id_of("something else entirely"), None);
}

#[test]
fn an_escalated_repeat_keeps_the_original_reason_and_says_it_is_a_repeat() {
    // The point of the escalation is that a repeat is still REFUSED. It
    // must therefore still carry why, or the caller loses the one thing
    // it needs to fix the write.
    let first = block_message("a-1", "no dashes", "a - b", "-");
    let again = escalated(&first);
    assert!(again.starts_with(&first), "the original reason must survive verbatim: {again}");
    assert!(again.contains("ALREADY been refused"), "{again}");
    assert_ne!(again, first, "a repeat that reads identically teaches the caller nothing new");
}

#[test]
fn a_session_that_already_blocked_a_file_is_not_blocked_again_for_that_file() {
    let text = mark_blocked_text(None, "s1", "NOTES.md").unwrap();
    let markers = read_blocked(&text);
    assert!(already_blocked(&markers, "s1", "NOTES.md"));
    assert!(!already_blocked(&markers, "s1", "OTHER.md"), "a different file in the same session must not be suppressed");
    assert!(!already_blocked(&markers, "s2", "NOTES.md"), "a different session must not be suppressed");
}

/// Fail-open: a marker file that is missing or malformed reads back as
/// nobody-blocked-yet, never an error.
#[test]
fn a_missing_or_malformed_marker_file_reads_as_empty() {
    assert!(read_blocked("").is_empty());
    assert!(read_blocked("{ not json").is_empty());
    assert!(!already_blocked(&read_blocked(""), "s1", "NOTES.md"));
}
