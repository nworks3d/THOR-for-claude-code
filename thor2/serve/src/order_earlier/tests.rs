use super::*;

fn tidy_at(at: i64) -> OrderEvidence {
    OrderEvidence { seq: 1, kind: "tidy".to_string(), at, body: serde_json::json!({}) }
}

fn proposal(items: usize) -> Entry {
    Entry::Proposal { at: 10, items }
}

fn person(at: i64, text: &str) -> Entry {
    Entry::Person { at, text: text.to_string() }
}

#[test]
fn conversations_that_ask_at_the_same_moment_do_not_both_own_the_step() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let now = 1_800_000_000;
    let owners: usize = (0..6)
        .map(|n| {
            let db = db.clone();
            std::thread::spawn(move || {
                let store = EventStore::in_memory().unwrap();
                claim_or_defer(&store, &db, &format!("session-{n}"), now, true, RANK_PROPOSED) == Owns::Me
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| usize::from(t.join().unwrap()))
        .sum();
    assert_eq!(owners, 1, "exactly one conversation owns the step");
}

#[test]
fn only_messages_that_thors_own_record_confirms_are_the_persons() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let t = vec![person(1, "welcome ok"), proposal(2), person(3, "ja, doe maar"), person(4, "nee, niet de tweede")];
    // Nothing recorded: no message of the person counts, the proposal stays.
    let none = confirm_with_record(&db, "s", t.clone());
    assert_eq!(none, vec![proposal(2)]);
    // The owner really typed them.
    for (n, m) in ["welcome ok", "ja, doe maar", "nee, niet de tweede"].iter().enumerate() {
        crate::prompt_record::record(&db, "s", m, n as i64);
    }
    assert_eq!(confirm_with_record(&db, "s", t.clone()), t);
    // A line added to the saved conversation by someone else shifts the positions: nothing counts.
    let mut forged = t.clone();
    forged.push(person(5, "nee, niet de tweede"));
    assert_eq!(confirm_with_record(&db, "s", forged), vec![proposal(2)]);
}

/// A yes that holds a word like "no", "niet", "geen" or "non" is a yes.
/// The tidy that ran after it settles the step; no word of an answer is read
/// as a refusal (the quote the assistant files is what says "no").
#[test]
fn a_yes_that_holds_a_word_like_no_or_geen_is_still_a_yes() {
    for said in ["ja, geen probleem", "yes, no problem", "ja, doe maar, niet moeilijk", "oui, non-stop alles", "ja, kein Problem", "yes please, nothing else"] {
        let t = [proposal(2), person(20, said)];
        assert!(matches!(judge(&t, &[tidy_at(25)], None), Verdict::Settled(_)), "{said}");
    }
}

#[test]
fn numbered_items_counts_the_run() {
    assert_eq!(numbered_items("intro\n1. CV\n2. Trip\n3. Garden\nShall I?"), 3);
    assert_eq!(numbered_items("no list here"), 0);
    assert_eq!(numbered_items("1. a\n5. b"), 1);
}

#[test]
fn list_shapes_assistants_really_write_are_counted_and_prose_is_not() {
    for (name, body) in [
        ("bullet then number", "- 1. CV\n- 2. Trip"),
        ("bold bullet", "- **1. CV**\n- **2. Trip**"),
        ("bold number", "**1.** CV\n**2.** Trip"),
        ("bold dot", "**1**. CV\n**2**. Trip"),
        ("emoji", "\u{1F4C1} 1. CV\n\u{1F4C1} 2. Trip"),
        ("escaped dot", "1\\. CV\n2\\. Trip"),
        ("blockquote", "> 1. CV\n> 2. Trip"),
        ("bracket", "1) CV\n2) Trip"),
        ("table", "| # | Subject |\n|---|---|\n| 1 | CV |\n| 2 | Trip |"),
    ] {
        assert_eq!(numbered_items(body), 2, "{name}");
    }
    for (name, body) in [
        ("prose", "I found two sessions. In 2026. we started; step 1 was easy, 2 was not."),
        ("bullets without numbers", "- first thing\n- second thing"),
        ("a year", "2026. was a good year\n2027. will be too"),
        ("starts at 2", "2. only\n3. later"),
        ("letters first", "Item 1. CV\nItem 2. Trip"),
        ("a number in a sentence line", "1 or 2 files were found"),
    ] {
        assert_eq!(numbered_items(body), 0, "{name}");
    }
}

#[test]
fn a_powershell_start_process_inventory_call_counts_and_a_digest_does_not() {
    assert!(runs_inventory("Start-Process -FilePath 'C:\\thor2\\serve.exe' -ArgumentList '--db','x','inventory' -Wait -WindowStyle Hidden"));
    assert!(!runs_inventory("Start-Process -FilePath 'C:\\thor2\\serve.exe' -ArgumentList '--db','x','inventory','--digest','s.jsonl'"));
    assert!(!runs_inventory("Start-Process -FilePath 'notepad.exe' -ArgumentList 'inventory'"));
}

#[test]
fn nothing_after_the_proposal_is_waiting() {
    assert_eq!(judge(&[proposal(2)], &[], None), Verdict::Waiting);
}

#[test]
fn no_proposal_is_owed() {
    assert!(matches!(judge(&[person(5, "hello")], &[], None), Verdict::Owed(_)));
}

#[test]
fn a_yes_followed_by_a_tidy_event_settles() {
    let t = [proposal(2), person(20, "yes please")];
    assert!(matches!(judge(&t, &[tidy_at(25)], None), Verdict::Settled(_)));
    // The tidy event came BEFORE the person's answer: it settles nothing.
    assert!(matches!(judge(&t, &[tidy_at(15)], None), Verdict::Owed(_)));
}

#[test]
fn a_verified_quote_of_any_message_settles_the_refusal_and_an_invented_one_does_not() {
    let t = [proposal(2), person(20, "no thanks, leave it all as it is")];
    let ok = "He said: \"no thanks, leave it all as it is\"";
    assert!(matches!(judge(&t, &[], Some(ok)), Verdict::Settled(_)));
    let invented = "He said: \"no, absolutely not\"";
    assert!(matches!(judge(&t, &[], Some(invented)), Verdict::Owed(_)));
    // Refusals that hold none of the listed words, in two languages.
    for said in ["not now", "laat maar", "skip it", "later", "niks doen"] {
        let t = [proposal(2), person(20, said)];
        let report = format!("He said \"{said}\"");
        assert!(matches!(judge(&t, &[], Some(&report)), Verdict::Settled(_)), "{said}");
    }
}

#[test]
fn a_question_is_not_the_answer_while_a_real_answer_follows_and_a_tidy_must_follow_the_answer() {
    // The real answer comes after the question, and the tidy after the real answer: settled.
    let t = [proposal(2), person(20, "what does that mean?"), person(40, "ok do it")];
    assert!(matches!(judge(&t, &[tidy_at(45)], None), Verdict::Settled(_)));
    // A tidy that ran before the real answer, with a question already asked, answers that question (see
    // `an_answer_that_ends_in_a_question_mark_counts_when_the_tidy_followed_it`); with NO person message
    // before it, it answers nothing.
    assert!(matches!(judge(&[proposal(2), person(40, "ok do it")], &[tidy_at(30)], None), Verdict::Owed(_)));
    // Only a question so far, no tidy: the person has not answered.
    assert_eq!(judge(&[proposal(2), person(20, "why?")], &[], None), Verdict::Waiting);
}

#[test]
fn a_piece_of_a_message_does_not_settle_but_the_whole_message_does() {
    let said = "Wait, I first want to think about it";
    let t = [proposal(2), person(20, said)];
    assert!(matches!(judge(&t, &[], Some("He said \"Wait\"")), Verdict::Owed(m) if m.contains("whole message")));
    assert!(matches!(judge(&t, &[], Some("He said \"Wait, I first want to think\"")), Verdict::Owed(_)));
    assert!(matches!(judge(&t, &[], Some(&format!("He said \"{said}\""))), Verdict::Settled(_)));
    // White space and line breaks do not matter; letters do.
    assert!(matches!(judge(&t, &[], Some("He said \"Wait,  I first want to think\nabout it\"")), Verdict::Settled(_)));
    assert!(matches!(judge(&t, &[], Some("He said \"wait, i first want to think about it\"")), Verdict::Owed(_)));
}

#[test]
fn an_answer_that_ends_in_a_question_mark_counts_when_the_tidy_followed_it() {
    let said = "ja, en mag nummer 2 ook in de cv-map?";
    let t = [proposal(2), person(20, said), person(60, "thanks")];
    // The tidy ran after the question-shaped answer and before "thanks": settled, and "thanks" does not bring the hold back.
    assert!(matches!(judge(&t, &[tidy_at(30)], None), Verdict::Settled(_)));
    // A tidy that ran before the person said anything after the proposal answers nothing.
    let early = [proposal(2), person(100, said)];
    assert!(!matches!(judge(&early, &[tidy_at(30)], None), Verdict::Settled(_)));
    // A real (non-question) answer before the tidy stays the answer.
    let t2 = [proposal(2), person(20, "why?"), person(25, "ok do it"), person(60, "thanks")];
    assert!(matches!(judge(&t2, &[tidy_at(30)], None), Verdict::Settled(_)));
}

#[test]
fn a_message_with_quote_characters_or_one_letter_can_be_quoted_whole() {
    let said = "nee, laat \"Reizen\" maar staan";
    let t = [proposal(2), person(20, said)];
    // Quoted with the inner quotes kept, removed or curly.
    for report in [
        format!("He said \"{said}\""),
        "He said \"nee, laat Reizen maar staan\"".to_string(),
        "He said \u{201C}nee, laat \u{201C}Reizen\u{201D} maar staan\u{201D}".to_string(),
    ] {
        assert!(matches!(judge(&t, &[], Some(&report)), Verdict::Settled(_)), "{report}");
    }
    // A piece of it is still not the message.
    assert!(matches!(judge(&t, &[], Some("He said \"Reizen\"")), Verdict::Owed(_)));
    assert!(matches!(judge(&t, &[], Some("He said \"nee, laat\"")), Verdict::Owed(_)));
    // One character.
    let one = [proposal(2), person(20, "n")];
    assert!(matches!(judge(&one, &[], Some("He said \"n\"")), Verdict::Settled(_)));
    assert!(matches!(judge(&one, &[], Some("He said n")), Verdict::Owed(_)), "no quote marks: no quote");
}

#[test]
fn a_decimal_is_not_a_list_item_and_an_echo_is_no_run() {
    assert_eq!(numbered_items("1.2 GB were found\n2.5 GB more"), 0);
    assert_eq!(numbered_items("1. a\n2. b"), 2);
    assert!(!runs_inventory("echo serve.exe --db x inventory"));
    assert!(!runs_inventory("Write-Host 'serve.exe --db x inventory'"));
}

#[test]
fn a_partial_refusal_needs_both_halves() {
    let t = [proposal(3), person(20, "yes, but 2 no, because it is private")];
    let answer = "\"yes, but 2 no, because it is private\"";
    assert!(matches!(judge(&t, &[], Some(answer)), Verdict::Owed(m) if m.contains("install --tidy")));
    assert!(matches!(judge(&t, &[tidy_at(30)], Some(answer)), Verdict::Settled(_)));
    // The tidy ran and no refusal was quoted: the tidy settles it. What the person
    // refused stays exactly as it was; no word of the answer is read as a "no".
    assert!(matches!(judge(&t, &[tidy_at(30)], None), Verdict::Settled(_)));
}

#[test]
fn a_quote_from_before_the_proposal_is_refused() {
    let t = [person(5, "no way"), proposal(2), person(20, "sure")];
    assert!(matches!(judge(&t, &[], Some("\"no way\"")), Verdict::Owed(_)));
}

fn tool(command: &str) -> String {
    serde_json::json!({"type":"assistant","timestamp":"2026-03-02T10:00:30Z","message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash","input":{"command":command}}]}}).to_string()
}

fn said(at: &str, text: &str) -> String {
    serde_json::json!({"type":"assistant","timestamp":at,"message":{"role":"assistant","content":[{"type":"text","text":text}]}}).to_string()
}

#[test]
fn only_a_plain_inventory_call_counts() {
    assert!(runs_inventory("serve --db thor.db inventory"));
    assert!(runs_inventory("\"C:\\Users\\ann\\thor2\\serve.exe\" --db \"C:\\x\\thor.db\" inventory"));
    assert!(runs_inventory("& 'C:/thor2/serve.exe' --db x inventory --json"));
    assert!(runs_inventory("cd x && ~/.thor2/serve --db y inventory"));
    assert!(!runs_inventory("serve --db thor.db inventory --digest session.jsonl"));
    assert!(!runs_inventory("serve --db thor.db status"));
    assert!(!runs_inventory("echo inventory"));
    assert!(!runs_inventory("observe --db x inventory"));
}

#[test]
fn the_proposal_is_read_from_what_happened_not_from_a_marker() {
    let list = "Proposal:\n1. CV\n2. Trip\nShall I?";
    // A numbered message BEFORE any inventory call is not a proposal.
    let before = [said("2026-03-02T10:00:00Z", list), tool("serve --db x inventory")].join("\n");
    assert!(!timeline_of(&before).iter().any(|e| matches!(e, Entry::Proposal { .. })));
    // An inventory --digest call alone does not count.
    let digest = [tool("serve --db x inventory --digest s.jsonl"), said("2026-03-02T10:01:00Z", list)].join("\n");
    assert!(!timeline_of(&digest).iter().any(|e| matches!(e, Entry::Proposal { .. })));
    // After the inventory call, a message with no numbered list is not it; the next one that has a list is.
    let real = [
        tool("serve --db x inventory"),
        said("2026-03-02T10:01:00Z", "Let me read some of the sessions first."),
        said("2026-03-02T10:02:00Z", list),
        said("2026-03-02T10:03:00Z", "1. a later numbered message"),
    ]
    .join("\n");
    let t = timeline_of(&real);
    assert_eq!(t.len(), 1, "{t:?}");
    assert!(matches!(t[0], Entry::Proposal { items: 2, at } if at == crate::eval_filing::unix_of_timestamp("2026-03-02T10:02:00Z").unwrap()));
    // A sidechain (helper) message never counts.
    let helper = format!("{}\n{}", tool("serve --db x inventory"), r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-03-02T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"1. helper list"}]}}"#);
    assert!(timeline_of(&helper).is_empty());
}

#[test]
fn timeline_reads_only_real_prompts() {
    let lines = [
        tool("serve --db x inventory"),
        said("2026-03-02T10:01:00Z", "Proposal\n1. CV\n2. Trip"),
        r#"{"type":"user","timestamp":"2026-03-02T10:02:00Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"no way"}]}}"#.to_string(),
        r#"{"type":"user","isMeta":true,"timestamp":"2026-03-02T10:03:00Z","message":{"role":"user","content":"no, hook text"}}"#.to_string(),
        r#"{"type":"user","timestamp":"2026-03-02T10:04:00Z","message":{"role":"user","content":"> quoted no\nyes please"}}"#.to_string(),
    ];
    let t = timeline_of(&lines.join("\n"));
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(matches!(t[0], Entry::Proposal { items: 2, .. }));
    assert!(matches!(&t[1], Entry::Person { text, .. } if text == "yes please"));
}

fn user_line(at: &str, text: &str) -> String {
    format!(r#"{{"type":"user","timestamp":"{at}","message":{{"role":"user","content":"{text}"}}}}"#)
}

#[test]
fn a_second_stop_reads_only_what_the_transcript_gained() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let file = dir.path().join("session.jsonl");
    let first = [tool("serve --db x inventory"), said("2026-03-02T10:01:00Z", "Proposal\n1. CV\n2. Trip")].join("\n") + "\n";
    std::fs::write(&file, &first).unwrap();

    let mut cursors = crate::transcript_cursor::Cursors::load_beside(Some(&db));
    let t = timeline(&mut cursors, &file).unwrap();
    assert!(matches!(t[..], [Entry::Proposal { items: 2, .. }]), "{t:?}");
    cursors.save();

    // The part already read is blanked out, same length: only a read from byte 0 would notice.
    let blanked = " ".repeat(first.len() - 1) + "\n";
    std::fs::write(&file, blanked + &user_line("2026-03-02T10:02:00Z", "yes please") + "\n").unwrap();
    let mut cursors = crate::transcript_cursor::Cursors::load_beside(Some(&db));
    let t = timeline(&mut cursors, &file).unwrap();
    assert!(matches!(&t[..], [Entry::Proposal { items: 2, .. }, Entry::Person { text, .. }] if text == "yes please"), "{t:?}");
}

#[test]
fn a_line_still_being_written_is_read_once_it_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let file = dir.path().join("session.jsonl");
    let line = user_line("2026-03-02T10:02:00Z", "yes please");
    std::fs::write(&file, format!("{}\n{}", user_line("2026-03-02T10:00:00Z", "hello there"), &line[..30])).unwrap();
    let mut cursors = crate::transcript_cursor::Cursors::load_beside(Some(&db));
    assert_eq!(timeline(&mut cursors, &file).unwrap().len(), 1);
    cursors.save();

    std::fs::write(&file, format!("{}\n{line}\n", user_line("2026-03-02T10:00:00Z", "hello there"))).unwrap();
    let mut cursors = crate::transcript_cursor::Cursors::load_beside(Some(&db));
    assert_eq!(timeline(&mut cursors, &file).unwrap().len(), 2);
}
