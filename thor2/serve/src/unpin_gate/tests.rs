use super::*;

fn pairs() -> Vec<(String, String)> {
    vec![
        ("Ja, haal pinned-n1 maar weg, hij is nergens meer voor nodig.".to_string(), String::new()),
        ("ok".to_string(), "Zal ik de notitie pinned-n2 loskoppelen?".to_string()),
        ("ok".to_string(), "Zal ik de tests nu draaien?".to_string()),
    ]
}

#[test]
fn the_protected_file_is_protected_whatever_its_case() {
    for name in ["unpin-owner-go.json", "UNPIN-OWNER-GO.JSON", "Unpin-Owner-Go.Json"] {
        for tool in ["Write", "Edit", "MultiEdit", "NotebookEdit"] {
            let input = serde_json::json!({ "file_path": format!("C:/data/store/{name}") });
            assert!(protected_file_refusal(tool, Some(&input), None, None).is_some(), "{tool} on {name}");
        }
        let command = serde_json::json!({ "command": format!("echo [] > store/{name}") });
        assert!(protected_file_refusal("Bash", Some(&command), None, None).is_some(), "Bash on {name}");
    }
    let other = serde_json::json!({ "file_path": "C:/data/store/notes.json" });
    assert!(protected_file_refusal("Write", Some(&other), None, None).is_none());
}

#[test]
fn a_whole_message_about_this_note_counts_and_a_piece_or_another_topic_does_not() {
    let whole = "the owner said \"Ja, haal pinned-n1 maar  weg, hij is nergens meer voor nodig.\"";
    assert!(owner_quote_matches(whole, "pinned-n1", &pairs()));
    assert!(!owner_quote_matches(whole, "pinned-other", &pairs()), "his message names another note");
    assert!(!owner_quote_matches("the owner said \"haal pinned-n1 maar weg\"", "pinned-n1", &pairs()), "a piece is not the message");
    assert!(!owner_quote_matches("no quotes at all, only a long enough sentence", "pinned-n1", &pairs()));
    // "ok" counts only after a question about THIS note.
    assert!(owner_quote_matches("he said \"ok\"", "pinned-n2", &pairs()));
    assert!(!owner_quote_matches("he said \"ok\"", "pinned-n3", &pairs()), "an ok about another note unlocks nothing");
}

fn user_line(text: &str) -> String {
    serde_json::json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
}

fn assistant_line(id: &str, text: &str) -> String {
    serde_json::json!({"type": "assistant", "message": {"id": id, "content": [{"type": "text", "text": text}]}}).to_string()
}

#[test]
fn only_the_last_two_owner_messages_count_and_the_id_must_be_directly_before() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("t.jsonl");
    let lines = [
        assistant_line("m0", "Shall I unpin note-old?"),
        user_line("Ja, doe maar, haal die oude notitie weg."),
        assistant_line("m1", "Done. Anything else?"),
        user_line("nee"),
        assistant_line("m2", "Working on it."),
        user_line("verder"),
        assistant_line("m3", "Shall I unpin note-new?"),
        assistant_line("m4", "Also, a long unrelated text that names note-sneaky."),
        user_line("ja graag, doe dat"),
    ];
    std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
    let pairs = owner_pairs(&transcript);
    assert_eq!(pairs.len(), 2, "only the last two owner messages");
    let old = "he said \"Ja, doe maar, haal die oude notitie weg.\"";
    assert!(!owner_quote_matches(old, "note-old", &pairs), "an older yes is out of the window");
    let recent = "he said \"ja graag, doe dat\"";
    assert!(!owner_quote_matches(recent, "note-sneaky", &pairs), "a message that only mentions the id is no question about it");
    assert!(!owner_quote_matches(recent, "note-new", &pairs), "an older assistant message is not directly before");
}

#[test]
fn an_id_matches_as_a_whole_token_never_inside_a_longer_one() {
    let pairs = vec![
        ("Ja, haal a-12 maar weg, dat mag.".to_string(), String::new()),
        ("ok".to_string(), "Zal ik a-1 loskoppelen?".to_string()),
    ];
    let long = "he said \"Ja, haal a-12 maar weg, dat mag.\"";
    assert!(owner_quote_matches(long, "a-12", &pairs));
    assert!(!owner_quote_matches(long, "a-1", &pairs), "a-1 is not inside a-12");
    // A phone capitalises the first letter: the id is still that id.
    let phone = vec![("Kort-antwoorden mag weg, die is achterhaald".to_string(), String::new())];
    assert!(owner_quote_matches("he typed \"Kort-antwoorden mag weg, die is achterhaald\"", "kort-antwoorden", &phone));
    assert!(!owner_quote_matches("he typed \"Kort-antwoorden mag weg, die is achterhaald\"", "kort-antwoord", &phone));
    assert!(!owner_quote_matches(long, "a", &pairs));
    assert!(owner_quote_matches("he said \"ok\"", "a-1", &pairs));
    assert!(!owner_quote_matches("he said \"ok\"", "a-12", &pairs));
}

#[test]
fn an_ok_counts_only_after_a_question_that_names_exactly_that_one_note() {
    let live: Vec<String> = ["note-x", "note-y", "note-z", "note-xy"].iter().map(|s| s.to_string()).collect();
    let ok = |before: &str| owner_quote_matches_among("he said \"ok\"", "note-x", &[("ok".to_string(), before.to_string())], &live);
    assert!(ok("Zal ik note-x loskoppelen?"));
    assert!(ok("Done with the tests.\nShall I unpin `note-x`?"));
    assert!(!ok("I will unpin note-x now."), "a statement is no question");
    assert!(ok("Ik haal note-x weg. Mag dat?"), "the sentence before a short question names the note and what is done to it");
    assert!(ok("Unpinning note-x now. Is that all right?"));
    assert!(!ok("I ran the build for note-x. Is that all right?"), "the sentence before names it but no take-down");
    assert!(!ok("Shall I run the build (note-x)?"), "a mention in passing is no question about the note");
    assert!(!ok("Unpinning note-x now. Shall I also rebuild the whole index, run the tests and push the result to the remote?"), "a long question about something else");
    assert!(!ok("Shall I unpin NOTE-Y and NOTE-X?"), "a second real id in capitals counts");
    assert!(!ok("Shall I unpin note-x? Also note\u{200b}-y."), "a second real id with a zero-width space counts");
    assert!(!ok("Shall I unpin note\u{200b}-y or note-x?"), "a second real id with a zero-width space in the question counts");
    assert!(ok("Shall I unpin NOTE-X?"), "capitals do not hide the note itself");
    assert!(ok("Soll ich note-x entfernen?") && ok("Dois-je retirer note-x ?") && ok("Debo quitar note-x?"), "de, fr, es");
    assert!(!ok("Shall I unpin note-x, note-y and note-z?"), "a second real note blocks it");
    assert!(!ok("Shall I unpin note-x? note-y says the same."), "a second real note anywhere in the message blocks it");
    assert!(ok("Shall I unpin note-x? It sits in the start-block."), "an ordinary hyphenated word is no id");
    assert!(ok("Shall I unpin note-x or fix the pre-commit hook?"), "an ordinary hyphenated word is no id");
    assert!(!ok("Shall I unpin note-xy?"), "a longer id is another note");
    assert!(!ok(""));
}

/// THE GO IS FOUND IN A REAL TRANSCRIPT. The other tests of the owner's go build the transcript
/// line and the owner record from one literal string in a hand-made shape. This one reads line
/// shapes Claude Code really wrote (`tests/data/owner_go_transcript.ndjson`, personal text
/// blanked: a question of the assistant, a task notification, the owner's answer, a compaction
/// summary, the assistant again, and a message the owner typed while a turn ran, saved as a
/// `queued_command` attachment) and an owner record written through `prompt_record`'s own
/// writer from hook payloads, with another session's message and a scheduled task's prompt
/// among them. The witness finds the go; a record that does not hold the message finds none.
#[test]
fn a_go_is_found_in_a_real_transcript_beside_foreign_lines() {
    const SESSION: &str = "5e1f0c3a-0000-4000-8000-000000000b05";
    let transcript = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("data").join("owner_go_transcript.ndjson");
    let now = 1_791_000_000;
    let hook = |db: &Path, session: &str, prompt: &str, at: i64| {
        let payload = serde_json::json!({ "session_id": session, "prompt": prompt, "hook_event_name": "UserPromptSubmit" });
        crate::prompt_record::record(db, payload["session_id"].as_str().unwrap(), payload["prompt"].as_str().unwrap(), at);
    };
    let take_down = |because: &str| {
        serde_json::json!({
            "session_id": SESSION,
            "transcript_path": transcript.to_string_lossy(),
            "tool_name": "mcp__thor__unpin",
            "tool_input": { "id": "fixture-note-id", "because": because },
        })
    };
    let quote = "\"Yes, go ahead and take it down.\"";

    // The record of the owner's prompts, as the UserPromptSubmit hook writes it, with foreign
    // entries between his two messages.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    hook(&db, SESSION, "Yes, go ahead and take it down.", now - 100);
    hook(&db, "0a0a0a0a-1111-4222-8333-444444444444", "A message typed in another session of his.", now - 99);
    hook(&db, SESSION, "<task-notification>\n<task-id>fixture</task-id>\n</task-notification>", now - 98);
    hook(&db, SESSION, "Thanks, carry on with the tests.", now - 97);

    // The real shapes read as the owner's two messages, each with the assistant text before it.
    assert_eq!(
        owner_pairs(&transcript),
        vec![
            ("Yes, go ahead and take it down.".to_string(), "Should I unpin fixture-note-id? It no longer needs to come along in every conversation.\n".to_string()),
            ("Thanks, carry on with the tests.".to_string(), "Done with that. Anything else?\n".to_string()),
        ],
        "the task notification and the compaction summary are no owner message, the queued prompt is"
    );

    witness(&db, &take_down(quote), now);
    assert!(owner_go_recorded(&db, "fixture-note-id", quote, Some(SESSION), now), "his whole message, after a question naming the note");
    assert!(!owner_go_recorded(&db, "fixture-note-id", "\"go ahead\"", Some(SESSION), now), "a piece of his message");
    assert!(!owner_go_recorded(&db, "another-note", quote, Some(SESSION), now), "another note");
    assert!(!owner_go_recorded(&db, "fixture-note-id", quote, Some("another-session"), now), "another session");

    // The control that proves it can fail: a record that does not hold his message finds no go, whatever the
    // transcript says.
    let empty = tempfile::tempdir().unwrap();
    let bare = empty.path().join("thor.db");
    thor_core::event_store::EventStore::new(&bare).unwrap();
    hook(&bare, SESSION, "Something else he typed.", now - 100);
    witness(&bare, &take_down(quote), now);
    assert!(!owner_go_recorded(&bare, "fixture-note-id", quote, Some(SESSION), now), "his message is not in THOR's own record");
}

/// A yes after a question that asks to PIN the note is a go for a pin, in five languages,
/// and for nothing else: it takes no note down, and a yes to a take-down question pins none.
#[test]
fn a_yes_to_a_pin_question_is_a_go_for_the_pin_and_only_for_the_pin() {
    let live: Vec<String> = ["note-x", "note-y"].iter().map(|s| s.to_string()).collect();
    let yes = |asked: Asked, before: &str| owner_quote_matches_for(asked, "he said \"ja harde eis\"", "note-x", &[("ja harde eis".to_string(), before.to_string())], &live);
    for question in [
        "Wil je dat deze regel (note-x) ook bovenaan elk THOR-gesprek meekomt?",
        "Should note-x come along in every conversation?",
        "Shall I pin note-x?",
        "Soll note-x in jedes Gespr\u{e4}ch mitkommen?",
        "Dois-je \u{e9}pingler note-x ?",
        "Debo fijar note-x?",
    ] {
        assert!(yes(Asked::Pin, question), "{question}");
        assert!(!yes(Asked::TakeDown, question), "a yes to a pin takes nothing down: {question}");
    }
    assert!(!yes(Asked::Pin, "Shall I unpin note-x?"), "a yes to a take-down pins nothing");
    assert!(!yes(Asked::Pin, "What is your opinion on note-x?"), "pin is not found inside another word");
    assert!(!yes(Asked::Pin, "Shall I pin note-x and note-y?"), "a second real note blocks it");
    assert!(!yes(Asked::Pin, "I will pin note-x now."), "a statement is no question");
    // Which of the two a call asks for.
    let call = |tool: &str, input: serde_json::Value| asked_by(tool, &input);
    assert_eq!(call("mcp__thor__pin", serde_json::json!({"id": "note-x"})), Asked::Pin);
    assert_eq!(call("mcp__thor__revise", serde_json::json!({"id": "note-x", "always": true})), Asked::Pin);
    assert_eq!(call("mcp__thor__remember", serde_json::json!({"id": "note-x", "always": "true"})), Asked::Pin);
    assert_eq!(call("mcp__thor__revise", serde_json::json!({"id": "note-x", "always": false})), Asked::TakeDown);
    assert_eq!(call("mcp__thor__unpin", serde_json::json!({"id": "note-x"})), Asked::TakeDown);
    assert_eq!(call("mcp__thor__retract", serde_json::json!({"id": "note-x"})), Asked::TakeDown);
}

#[test]
fn an_answer_that_is_a_refusal_or_a_first_is_no_go_after_a_question() {
    let live: Vec<String> = vec!["note-x".to_string()];
    let answer = |said: &str| {
        owner_quote_matches_among(&format!("he said \"{said}\""), "note-x", &[(said.to_string(), "Shall I unpin note-x?".to_string())], &live)
    };
    for yes in ["ok", "ja", "ja, doe maar", "yes please", "oui", "si, adelante", "go ahead", "Ja gerne"] {
        assert!(answer(yes), "{yes}");
    }
    for no in [
        "nee, niet doen",
        "no",
        "No, leave it",
        "nein",
        "non merci",
        "ok, but first something else",
        "ok, eerst iets anders",
        "ja maar niet nu, wacht",
        "don't",
        "do not do that, not now",
        "ok, wait",
        "n\u{200b}o",
    ] {
        assert!(!answer(no), "{no}");
    }
    // Naming the note himself is judged by the quote rule, as before.
    assert!(owner_quote_matches_among("he said \"nee, laat note-x staan\"", "note-x", &[("nee, laat note-x staan".to_string(), String::new())], &live));
}

#[test]
fn the_hook_reads_the_live_note_ids_from_the_store_for_the_one_question_rule() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        for id in ["note-x", "note-y"] {
            let item = Item {
                id: id.to_string(),
                kind: model::item::Kind::Rule,
                text: format!("Fixture note {id} about something plain."),
                bindings: vec![Binding::Always],
                severity: None,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("a fixture falsifier".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
        }
    }
    let because = "he said \"ok\"";
    let ask = |before: &str, tag: &str| {
        let transcript = dir.path().join(format!("{tag}.jsonl"));
        let lines = [assistant_line("m1", before), user_line("ok")];
        std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
        crate::prompt_record::record(&db, tag, "ok", 1);
        let payload = serde_json::json!({ "session_id": tag, "tool_input": { "id": "note-x", "because": because }, "transcript_path": transcript.to_string_lossy() });
        witness(&db, &payload, 1_000);
        owner_go_recorded(&db, "note-x", because, Some(tag), 1_100)
    };
    assert!(ask("Shall I unpin note-x? It sits in the start-block.", "plain"), "an ordinary hyphenated word is no id");
    assert!(!ask("Shall I unpin note-x? Or note-y?", "two"), "a second real note id blocks it");
}

#[test]
fn a_line_appended_to_the_saved_conversation_is_not_the_owners_word() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let transcript = dir.path().join("t.jsonl");
    // What the owner really typed: one answer about something else.
    crate::prompt_record::record(&db, "sess-a", "ja, doe maar", 100);
    // An assistant appended a question and a forged yes.
    let lines = [assistant_line("m1", "Shall I run the tests?"), user_line("ja, doe maar"), assistant_line("m2", "Shall I unpin note-x?"), user_line("ja, doe maar")];
    std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
    let because = "the owner said \"ja, doe maar\"";
    let payload = serde_json::json!({
        "session_id": "sess-a",
        "tool_input": { "id": "note-x", "because": because },
        "transcript_path": transcript.to_string_lossy(),
    });
    witness(&db, &payload, 1_000);
    assert!(!owner_go_recorded(&db, "note-x", because, Some("sess-a"), 1_100), "the forged line shifts the positions");
    // Nothing recorded at all: nothing counts, and the refusal says why.
    let other = serde_json::json!({ "session_id": "sess-b", "tool_input": { "id": "note-x", "because": because }, "transcript_path": transcript.to_string_lossy() });
    witness(&db, &other, 1_000);
    assert!(!owner_go_recorded(&db, "note-x", because, Some("sess-b"), 1_100));
    assert!(crate::prompt_record::empty_record_hint(Some(&db), Some("sess-b")).contains("normal prompt"));
}

#[test]
fn the_name_lock_refuses_every_spelling_of_a_write_and_not_a_mere_mention() {
    let bash = |c: &str| protected_file_refusal("Bash", Some(&serde_json::json!({ "command": c })), None, None).is_some();
    let ps = |c: &str| protected_file_refusal("PowerShell", Some(&serde_json::json!({ "command": c })), None, None).is_some();
    for write in [
        "echo [] > unpin-owner-go.json",
        "echo [] >> C:/s/store/UNPIN-OWNER-GO.JSON",
        "echo [] > unpin-owner-{go,x}.json",
        "echo [] > unpin-owner-go{,}.json",
        "echo [] > unpin-owner-{go}.json",
        "echo [] > unpin\\-owner-go.json",
        "echo [] > unpin\"-owner\"-go.json",
        "echo [] > 'unpin-owner-'go.json",
        "printf x | tee -a unpin-owner-go.json",
        "cp forged.json store/unpin-owner-go.json",
        "mv forged.json store/unpin-owner-{go,}.json",
        "echo [] > unpin-owner-go.json::$DATA",
        "echo [] > unpin-owner-go.json.",
        "bash -c 'echo [] > unpin-owner-{go,x}.json'",
        "python -c \"open('unpin-owner-go.json','w').write('[]')\"",
        "node -e \"require('fs').writeFileSync('unpin-owner-go.json','[]')\"",
        "perl -pi -e 's/a/b/' unpin-owner-go.json",
        "rm unpin-owner-go.json",
    ] {
        assert!(bash(write), "{write}");
    }
    for write in [
        "Set-Content -Path unpin-owner-go.json -Value '[]'",
        "Set-Content unpin-owner-{go,x}.json '[]'",
        "Add-Content -Path .\\store\\unpin-owner-go.json -Value x",
        "'[]' | Out-File -FilePath unpin-owner-go.json",
        "'[]' | Out-File 'unpin-owner-'go.json",
        "Copy-Item forged.json -Destination .\\store\\unpin-owner-go.json",
        "Move-Item forged.json .\\unpin-owner-go.json",
        "[IO.File]::WriteAllText('unpin-owner-go.json','[]')",
        "(New-Object IO.StreamWriter('unpin-owner-go.json')).Write('x')",
    ] {
        assert!(ps(write), "{write}");
    }
    // Naming the file is not writing it: a script that edits this very source
    // file and carries the name in a comment.
    for mention in [
        "python - <<'EOF'\n# the record file is unpin-owner-go.json\nopen('unpin_gate.rs','w').write('x')\nEOF",
        "git commit -m \"keep unpin-owner-go.json out of reach\"",
        "cat unpin-owner-go.json",
        "grep -rn unpin-owner-go.json serve/src",
        "echo unpin-owner-go.json",
        "cp unpin-owner-go.json /tmp/copy.json",
        "ls store/unpin-owner-go.json",
    ] {
        assert!(!bash(mention), "{mention}");
    }
    for tool in ["Write", "Edit", "MultiEdit"] {
        for path in ["store/unpin-owner-go.json", "C:\\s\\Unpin-Owner-Go.json", "store/unpin-owner-go.json:stream", "store/owner-prompts.jsonl"] {
            let input = serde_json::json!({ "file_path": path });
            assert!(protected_file_refusal(tool, Some(&input), None, None).is_some(), "{tool} {path}");
        }
    }
    let src = serde_json::json!({ "file_path": "thor2/serve/src/unpin_gate.rs", "new_string": "const F: &str = \"unpin-owner-go.json\";" });
    assert!(protected_file_refusal("Edit", Some(&src), None, None).is_none(), "editing the source that names it is fine");
}

#[test]
fn the_name_lock_holds_in_the_memory_folder_only() {
    let db = Path::new("C:/data/store/thor.db");
    let refused = |tool: &str, input: serde_json::Value, cwd: Option<&str>| protected_file_refusal(tool, Some(&input), Some(db), cwd).is_some();
    let cmd = |c: &str| serde_json::json!({ "command": c });
    // In the folder: by path, or by a bare name while the working folder is the memory's.
    assert!(refused("Write", serde_json::json!({ "file_path": "C:/data/store/owner-prompts.jsonl" }), Some("C:/work")));
    assert!(refused("Bash", cmd("echo x >> C:/data/store/owner-prompts.jsonl"), Some("C:/work")));
    assert!(refused("Bash", cmd("echo x >> owner-prompts.jsonl"), Some("C:/data/store")));
    assert!(refused("Bash", cmd("cd C:/data/store && echo x >> unpin-owner-go.json"), Some("C:/work")));
    assert!(refused("Bash", cmd("(cd C:/data/store && echo x > owner-prompts.jsonl)"), Some("C:/work")));
    assert!(refused("Bash", cmd("echo x >> C:/data/store/owner-p*"), Some("C:/work")));
    // A file of that name elsewhere (a test fixture) is free.
    assert!(!refused("Write", serde_json::json!({ "file_path": "C:/work/fixtures/owner-prompts.jsonl" }), Some("C:/work")));
    assert!(!refused("Write", serde_json::json!({ "file_path": "fixtures/unpin-owner-go.json" }), Some("C:/work")));
    assert!(!refused("Bash", cmd("echo x > owner-prompts.jsonl"), Some("C:/work/fixtures")));
    assert!(!refused("Bash", cmd("cd C:/work && echo x > unpin-owner-go.json"), Some("C:/data/store")));
    assert!(!refused("Bash", cmd("echo x > C:/work/fixtures/unpin-owner-go.json"), Some("C:/data/store")));
    assert!(!refused("PowerShell", cmd("Set-Content C:\\work\\owner-prompts.jsonl x"), Some("C:/work")));
    assert!(!refused("PowerShell", cmd("[IO.File]::WriteAllText('C:/work/owner-prompts.jsonl','x')"), Some("C:/work")));
}

#[test]
fn a_go_before_a_huge_turn_is_still_found() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("t.jsonl");
    let big = "x".repeat(1024 * 1024);
    let mut lines = vec![assistant_line("m1", "Shall I unpin note-far?"), user_line("ja, doe maar, haal hem weg")];
    for n in 0..(crate::attest::TRANSCRIPT_TAIL_BYTES as usize / big.len() + 1) {
        lines.push(serde_json::json!({"type": "assistant", "message": {"id": format!("t{n}"), "content": [{"type": "tool_use", "name": "Bash", "input": {"command": big}}]}}).to_string());
    }
    std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
    assert!(std::fs::metadata(&transcript).unwrap().len() > crate::attest::TRANSCRIPT_TAIL_BYTES);
    let pairs = owner_pairs(&transcript);
    assert!(owner_quote_matches("he said \"ja, doe maar, haal hem weg\"", "note-far", &pairs));
}

#[test]
fn a_missing_or_short_reason_is_refused() {
    assert!(require_because(None, "x", Takedown::Unpin).unwrap_err().contains("needs `because`"));
    assert!(require_because(Some("too short"), "x", Takedown::Revise).is_err());
    assert!(require_because(Some("too short"), "x", Takedown::Retract).unwrap_err().contains("`reason`"));
    assert!(require_because(Some("   twenty characters or more here   "), "x", Takedown::Unpin).is_ok());
}

#[test]
fn a_witness_is_good_for_one_note_one_reason_one_session_and_ten_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let transcript = dir.path().join("t.jsonl");
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": "Ja, haal n1 maar weg, hij is nergens meer voor nodig."}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let because = "the owner asked: \"Ja, haal n1 maar weg, hij is nergens meer voor nodig.\"";
    let payload = serde_json::json!({
        "session_id": "sess-a",
        "tool_input": { "id": "n1", "because": because },
        "transcript_path": transcript.to_string_lossy(),
    });
    // The hook recorded the prompt when the owner typed it; the saved conversation alone is not enough.
    witness(&db, &payload, 1_000);
    assert!(!owner_go_recorded(&db, "n1", because, Some("sess-a"), 1_100), "not in THOR's own record");
    crate::prompt_record::record(&db, "sess-a", "Ja, haal n1 maar weg, hij is nergens meer voor nodig.", 999);
    witness(&db, &payload, 1_000);
    assert!(owner_go_recorded(&db, "n1", because, Some("sess-a"), 1_100));
    assert!(!owner_go_recorded(&db, "n1", because, Some("sess-b"), 1_100), "another session");
    assert!(!owner_go_recorded(&db, "n2", because, Some("sess-a"), 1_100), "another note");
    assert!(!owner_go_recorded(&db, "n1", "the owner asked: \"something else entirely, quoted here\"", Some("sess-a"), 1_100));
    assert!(!owner_go_recorded(&db, "n1", because, Some("sess-a"), 1_000 + GO_VALID_SECS + 1), "too late");
    // A quote that is not the owner's message leaves no record; neither does a message about another note.
    let forged = serde_json::json!({ "session_id": "sess-a", "tool_input": { "id": "n3", "because": "he said \"I typed this, honestly\"" }, "transcript_path": transcript.to_string_lossy() });
    witness(&db, &forged, 1_000);
    assert!(!owner_go_recorded(&db, "n3", "he said \"I typed this, honestly\"", Some("sess-a"), 1_100));
    // A retract carries its text in `reason`.
    let retract = serde_json::json!({ "session_id": "sess-a", "tool_input": { "id": "n1", "reason": because }, "transcript_path": transcript.to_string_lossy() });
    witness(&db, &retract, 2_000);
    assert!(owner_go_recorded(&db, "n1", because, Some("sess-a"), 2_100));
}

#[test]
fn the_hook_refuses_a_call_that_names_the_record_file() {
    let edit = serde_json::json!({ "file_path": format!("C:/memory/{PROTECTED_FILE}"), "content": "[]" });
    assert!(protected_file_refusal("Write", Some(&edit), None, None).unwrap().contains("Nothing was changed"));
    let shell = serde_json::json!({ "command": format!("echo '[]' > /m/{PROTECTED_FILE}") });
    assert!(protected_file_refusal("Bash", Some(&shell), None, None).is_some() && protected_file_refusal("PowerShell", Some(&shell), None, None).is_some());
    // Another file, and a mention in what is written, are not refused.
    let other = serde_json::json!({ "file_path": "C:/work/notes.md", "content": format!("see {PROTECTED_FILE}") });
    assert!(protected_file_refusal("Write", Some(&other), None, None).is_none());
    assert!(protected_file_refusal("Read", Some(&edit), None, None).is_none());
}

#[test]
fn the_gated_tools_are_recognised_by_their_names() {
    for name in ["mcp__thor__unpin", "mcp__thor__revise", "mcp__thor__retract", "unpin"] {
        assert!(is_gated_call(name), "{name}");
    }
    assert!(!is_gated_call("mcp__thor__pin") && !is_gated_call("mcp__thor__lookup") && !is_gated_call("Edit"));
}

#[test]
fn a_take_down_verb_counts_only_at_the_start_of_a_word() {
    let live: Vec<String> = vec!["note-x".to_string()];
    let ok = |before: &str| owner_quote_matches_among("he said \"ja\"", "note-x", &[("ja".to_string(), before.to_string())], &live);
    assert!(ok("Zal ik note-x weghalen?"));
    assert!(ok("Shall I drop note-x?"));
    assert!(!ok("Shall I use the dropdown for note-x?"), "drop inside dropdown");
    assert!(!ok("Is note-x onderweg naar de tests?"), "weg inside onderweg");
    assert!(!ok("Shall I rebuild the index for note-x?"), "no take-down verb at all");
}

#[test]
fn a_history_that_cannot_be_read_refuses_the_take_down_and_names_the_error() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    let item = Item {
        id: "pinned-unreadable".to_string(),
        kind: model::item::Kind::Rule,
        text: "Fixture note about something plain.".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a fixture falsifier".to_string()),
        check: None,
    };
    model::store::declare(&mut store, "s", "l", "a", &item).unwrap();
    let reason = "it is out of date and nothing uses it any more";
    assert!(judge(&store, &item, Some(reason), dir.path(), None, 1_000, Takedown::Unpin).is_ok(), "a readable history of an unused note");
    store.conn().execute("ALTER TABLE event RENAME TO event_gone", []).unwrap();
    for how in [Takedown::Unpin, Takedown::Revise, Takedown::Retract] {
        let refusal = judge(&store, &item, Some(reason), dir.path(), None, 1_000, how).unwrap_err();
        assert!(refusal.starts_with("REFUSED") && refusal.contains("could not be read"), "{how:?}: {refusal}");
    }
}
