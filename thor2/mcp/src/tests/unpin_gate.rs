use super::*;

/// A pinned note created and then REVISED just now: in use by the rule's third test
/// (a creation alone is no maintenance).
async fn pinned_note_revised_now(srv: &ThorMcpServer, id: &str) {
    pinned_note(srv, id, &serve::time::now_iso8601()).await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), append: Some("Mind it.".to_string()), ..Default::default() }))
        .await;
    assert!(reply.starts_with("revised"), "{reply}");
}

async fn try_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
    srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: id.to_string(), because: because.map(str::to_string) })).await
}

#[tokio::test]
async fn an_unpin_without_a_reason_is_refused_and_writes_nothing() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "up-none", "2026-01-01T00:00:00Z").await;
    for because in [None, Some("too short")] {
        let reply = try_unpin(&srv, "up-none", because).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("needs `because`") && reply.contains("20"), "{reply}");
    }
    assert!(still_pinned(&srv, "up-none"));
}

/// (c) revised in the last 30 days: someone just maintained it.
#[tokio::test]
async fn an_unpin_of_a_note_revised_in_the_last_thirty_days_is_refused() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note_revised_now(&srv, "up-new").await;
    let reply = try_unpin(&srv, "up-new", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
    assert!(reply.contains("standing choice") && reply.contains("mcp__thor__revise") && reply.contains("whole message"), "{reply}");
    assert!(still_pinned(&srv, "up-new"), "a refused unpin writes nothing");
}

/// (b) a useful mark in the last 90 days: it is still used.
#[tokio::test]
async fn an_unpin_of_a_note_marked_useful_in_the_last_ninety_days_is_refused() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "up-used", "2026-01-01T00:00:00Z").await;
    let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
    srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-used", None, &body).unwrap();
    let reply = try_unpin(&srv, "up-used", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("useful mark in the last 90 days"), "{reply}");
    assert!(still_pinned(&srv, "up-used"));
    // An old mark does not count.
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "up-old-mark", "2026-01-01T00:00:00Z").await;
    srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-old-mark", None, "{\"marked_at\":\"2026-01-02T00:00:00Z\"}").unwrap();
    assert!(try_unpin(&srv, "up-old-mark", Some(STALE_BECAUSE)).await.starts_with("unpinned"));
}

/// (a) a check that holds right now; once the check fails the note is proven
/// stale and the unpin goes through with its reason, which the history keeps.
#[tokio::test]
async fn a_check_that_holds_refuses_and_a_check_that_failed_lets_the_unpin_through() {
    let (dir, _db, srv) = unpin_fixture();
    // A note that carries a check (written straight through the owner's path:
    // the tool only keeps a check that can refuse a call).
    std::fs::write(dir.path().join("proof.txt"), "here").unwrap();
    dated_serving(&srv, "2026-01-01T00:00:00Z");
    let item = model::item::Item {
        id: "up-check".to_string(),
        kind: Kind::Rule,
        text: "The file proof.txt is the proof this note is current.".to_string(),
        bindings: vec![Binding::Target { kind: model::item::TargetKind::Path, value: "proof.txt".to_string() }, Binding::Always],
        severity: None,
        project: Some("some-project".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("proof.txt is gone and nothing replaces it".to_string()),
        check: Some(model::item::Check::PathExists { path: "proof.txt".to_string() }),
    };
    model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "owner", &item).unwrap();
    let stored = model::store::show(&srv.store.lock().unwrap(), "up-check").unwrap();
    let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("its own check holds right now"), "{reply} / {stored:?}");
    assert!(still_pinned(&srv, "up-check"));

    std::fs::remove_file(dir.path().join("proof.txt")).unwrap();
    let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("unpinned"), "{reply}");
    assert!(!still_pinned(&srv, "up-check"));
    let history = srv.history(Parameters(HistoryArgs { id: "up-check".to_string(), ..Default::default() })).await;
    assert!(history.contains(STALE_BECAUSE), "the reason is kept in the history: {history}");
    // Nothing the owner said: it is listed for him.
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].id.as_str(), listed[0].because.as_str(), listed[0].stamp.witnessed), ("up-check", STALE_BECAUSE, false));
    assert_eq!(listed[0].stamp.kind, model::store::UNPIN_CHECK_FAILED, "a check that failed: proven out of date");
}

/// THE OWNER'S OWN DECISION: his whole message, quoted and witnessed by the
/// hook, lets the unpin through although the note was just marked useful; a
/// piece of it, or a quote nobody witnessed, does not.
#[tokio::test]
async fn the_owners_whole_message_lets_an_unpin_through_and_a_piece_of_it_does_not() {
    let (dir, db, srv) = unpin_fixture();
    pinned_note(&srv, "up-owner", "2026-01-01T00:00:00Z").await;
    let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
    srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-owner", None, &body).unwrap();
    let message = "Haal up-owner maar los, die heb ik niet meer nodig.";
    let transcript = dir.path().join("session.jsonl");
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    serve::prompt_record::record(&db, "", message, serve::time::now_unix());
    let hook = |because: &str| {
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "up-owner", "because": because }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        )
    };

    // A quote the hook never witnessed is only text.
    let whole = format!("the owner asked for it: \"{message}\"");
    assert!(try_unpin(&srv, "up-owner", Some(&whole)).await.contains("could not confirm"), "an unwitnessed quote exempts nothing");
    // A piece of his message is not his message.
    let piece = "the owner asked for it: \"Haal up-owner maar los\"";
    hook(piece);
    assert!(try_unpin(&srv, "up-owner", Some(piece)).await.starts_with("REFUSED"), "a partial quote does not count");
    assert!(still_pinned(&srv, "up-owner"));
    // The whole message, witnessed.
    hook(&whole);
    let reply = try_unpin(&srv, "up-owner", Some(&whole)).await;
    assert!(reply.starts_with("unpinned"), "{reply}");
    assert!(!still_pinned(&srv, "up-owner"));
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].stamp.witnessed && listed[0].stamp.kind == model::store::UNPIN_OWNER_WORDS, "{listed:?}");
    assert!(model::store::unpin_line(&listed[0]).starts_with("unpinned on the owner's own words: up-owner"), "{listed:?}");
}

async fn try_revise_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
    srv.revise(
        Meta::new(),
        RawArgs::default(),
        Parameters(ReviseArgs {
            id: id.to_string(),
            always: Some(false),
            targets: Some(vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }]),
            because: because.map(str::to_string),
            ..Default::default()
        }),
    )
    .await
}

/// ITEM 6: a revise that removes `Always`, and a retract of a pinned note, pass the
/// SAME gate as the unpin tool: refused while the note is in use (the refusal for a
/// retract says to rewrite the text or bring the owner's words), through when its
/// check failed, and through on the owner's own words.
#[tokio::test]
async fn a_revise_that_drops_the_pin_and_a_retract_pass_the_same_gate_as_unpin() {
    let (dir, db, srv) = unpin_fixture();
    // In use: revised in the last 30 days.
    pinned_note_revised_now(&srv, "gate-new").await;
    let reply = try_revise_unpin(&srv, "gate-new", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
    assert!(still_pinned(&srv, "gate-new"), "a refused revise writes nothing");
    let reply = try_retract(&srv, "gate-new", STALE_BECAUSE).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("rewrite the text so it is right again") && reply.contains("owner's own words"), "{reply}");
    assert!(!is_retracted(&srv, "gate-new"), "nothing was retracted");
    // A reason is required for both.
    assert!(try_revise_unpin(&srv, "gate-new", None).await.contains("needs `because`"));
    assert!(try_retract(&srv, "gate-new", "short").await.contains("needs `reason`"));

    // Through when the note is old and its check failed (no check, no recent use).
    pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
    let reply = try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await;
    assert!(reply.starts_with("revised"), "an old unused note: {reply}");
    assert!(!still_pinned(&srv, "gate-old"));
    pinned_note(&srv, "gate-old2", "2026-01-01T00:00:00Z").await;
    let retracted = try_retract(&srv, "gate-old2", STALE_BECAUSE).await;
    assert!(retracted.starts_with("retracted"), "{retracted}");
    assert!(is_retracted(&srv, "gate-old2"));
    // Every one is listed, with how it was let through.
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.iter().map(|u| (u.id.as_str(), u.how)).collect::<Vec<_>>(), [("gate-old", "unpinned"), ("gate-old2", "retracted")]);

    // The owner's own words about THIS note lift the refusal, retract included.
    let message = "Gooi gate-new maar weg, dat is verouderd en ik wil het niet meer.";
    let transcript = dir.path().join("session.jsonl");
    std::fs::write(&transcript, format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": message}}))).unwrap();
    let because = format!("the owner asked for it: \"{message}\"");
    serve::prompt_record::record(&db, "", message, serve::time::now_unix());
    serve::unpin_gate::witness(
        &db,
        &serde_json::json!({ "tool_input": { "id": "gate-new", "reason": because }, "transcript_path": transcript.to_string_lossy() }),
        serve::time::now_unix(),
    );
    assert!(try_retract(&srv, "gate-new", &because).await.starts_with("retracted"));
    assert!(is_retracted(&srv, "gate-new"));
}

/// ITEM 3: an "ok" lifts the refusal only for the note the assistant had just asked
/// about; an "ok" about something else unlocks nothing.
#[tokio::test]
async fn an_ok_about_another_note_does_not_unlock_an_unpin() {
    let (dir, db, srv) = unpin_fixture();
    pinned_note_revised_now(&srv, "ask-a").await;
    pinned_note_revised_now(&srv, "ask-b").await;
    let transcript = dir.path().join("session.jsonl");
    let lines = [
        serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Shall I unpin the note ask-a?"}]}}),
        serde_json::json!({"type": "user", "message": {"role": "user", "content": "ok, that is fine"}}),
    ];
    std::fs::write(&transcript, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let because = "he said \"ok, that is fine\"";
    serve::prompt_record::record(&db, "", "ok, that is fine", serve::time::now_unix());
    for id in ["ask-b", "ask-a"] {
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": id, "because": because }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
    }
    let other = try_unpin(&srv, "ask-b", Some(because)).await;
    assert!(other.starts_with("REFUSED") && other.contains("could not confirm"), "an ok about another note: {other}");
    assert!(still_pinned(&srv, "ask-b"));
    assert!(try_unpin(&srv, "ask-a", Some(because)).await.starts_with("unpinned"), "the ok answered a question about ask-a");
}

/// ITEM 2: the label comes from the event's own stamp. An unwitnessed reason that
/// imitates the owner's label is listed as unwitnessed, in the owner's words for it.
#[tokio::test]
async fn a_reason_that_imitates_the_owners_label_is_listed_as_unwitnessed() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "imitate", "2026-01-01T00:00:00Z").await;
    let because = "the owner's own words, checked by THOR: \"he told me so in the chat earlier\"";
    assert!(try_unpin(&srv, "imitate", Some(because)).await.starts_with("unpinned"), "an old unused note may come down");
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].stamp.witnessed, "{listed:?}");
    assert!(model::store::unpin_line(&listed[0]).contains("without the owner's own words"), "{listed:?}");
}

/// ITEM 7: from a copy, a queued take-down of a pinned note says in one plain line that
/// it is done on the main machine, and nothing is written locally.
#[tokio::test]
async fn a_queued_take_down_from_a_copy_says_it_is_done_on_the_main_machine() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db_path).unwrap();
        let item = model::item::Item {
            id: "rp-pinned".to_string(),
            kind: Kind::Rule,
            text: "Say which folder a command ran in.".to_string(),
            bindings: vec![Binding::Always, Binding::Target { kind: model::item::TargetKind::Path, value: "src/rp-pinned.rs".to_string() }],
            severity: None,
            project: Some("some-project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a command ran with no folder named and nobody minded".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "s", "l", "owner", &item).unwrap();
    }
    let inbox = dir.path().join("inbox");
    let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_capture_inbox(inbox);
    let unpin = try_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
    let revise = try_revise_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
    let retract = try_retract(&srv, "rp-pinned", STALE_BECAUSE).await;
    for reply in [&unpin, &revise, &retract] {
        assert!(reply.starts_with("queued for the main machine") && reply.contains("comes down on the main machine only"), "{reply}");
    }
    assert!(still_pinned(&srv, "rp-pinned"), "nothing is written on a copy");
}

// ------------------------------------------------ the last review round

async fn shorten(srv: &ThorMcpServer, id: &str, text: &str) -> String {
    srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), text: Some(text.to_string()), ..Default::default() }))
        .await
}

/// A FOLD counts only when the survivor's id stands in the reason as a whole word, the
/// survivor is live, pinned, OLD (created over 24 hours ago) and was rewritten in the
/// last hour after the retracted note's last change. Anything else is no fold.
#[tokio::test]
async fn only_an_honest_fold_into_an_old_rewritten_pinned_survivor_passes_and_the_survivor_is_then_protected() {
    let (_dir, _db, srv) = unpin_fixture();
    // An old pinned survivor, a seeded unrelated old pinned note, and a note in use.
    pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
    pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await; // unrelated, old, never rewritten
    pinned_note(&srv, "fold-bb", "2026-01-01T00:00:00Z").await; // its id merely CONTAINS fold-b
    pinned_note_revised_now(&srv, "fold-a").await;
    // Shortening the text of a pinned note in use is not a take-down.
    assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
    assert!(still_pinned(&srv, "fold-a"));

    // No fold: no survivor named; an unrelated pinned note's id; a survivor named only as part of a longer word.
    let reason = "it says the same as the other note, to my eye, so folding it is fine";
    assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
    let unrelated = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner").await;
    assert!(unrelated.starts_with("REFUSED") && unrelated.contains("not rewritten in the last 60 minutes"), "{unrelated}");
    assert!(unrelated.contains("rewrite the surviving pinned note so it carries this point, then retract this one naming its id"), "{unrelated}");
    // A fold into an old pinned note that was NOT rewritten is refused (fold-b, so far).
    assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner").await.starts_with("REFUSED"));
    // A fold into a note pinned in THIS session (created just now, even if rewritten) is refused.
    pinned_note_revised_now(&srv, "fold-c").await;
    let fresh = try_retract(&srv, "fold-a", "folded into fold-c, which now carries the point about dinner").await;
    assert!(fresh.starts_with("REFUSED") && fresh.contains("not an old pinned note"), "{fresh}");
    assert!(!is_retracted(&srv, "fold-a"), "nothing was retracted so far");

    // The survivor is rewritten just now to carry the point; a token that is only a substring of a longer id does not count.
    dated_serving(&srv, &serve::time::now_iso8601());
    // A trivial edit of the survivor (no real text added, no reason naming the note) is no fold.
    assert!(shorten(&srv, "fold-b", "The ferry to the island leaves at nine!").await.starts_with("revised"));
    let trivial = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
    assert!(trivial.starts_with("REFUSED") && trivial.contains("must add at least 20 characters"), "{trivial}");
    // Adds text but its reason does not name the retracted note: no fold either.
    let unnamed = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "fold-b".to_string(),
                text: Some("The ferry leaves at nine, bring a coat, a scarf and wear good boots.".to_string()),
                because: Some("adds the ferry time and the coat".to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(unnamed.starts_with("revised"), "{unnamed}");
    assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("REFUSED"));
    let named = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "fold-b".to_string(),
                text: Some("Sunday dinners start at six, the ferry leaves at nine, bring a coat and a torch and a spare key.".to_string()),
                because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(named.starts_with("revised"), "{named}");
    let substring = try_retract(&srv, "fold-a", "folded into fold-bb, which now carries the point about dinner").await;
    assert!(substring.starts_with("REFUSED"), "fold-b only as a substring of fold-bb is no token: {substring}");
    // The honest fold.
    let folded = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
    assert!(folded.starts_with("retracted"), "{folded}");
    assert!(is_retracted(&srv, "fold-a"));
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(model::store::unpin_line(&listed[0]).contains("retracted folded into fold-b: fold-a"), "{listed:?}");

    // The survivor was revised just now, so it is in use itself: neither retract nor unpin passes without the owner.
    let retract = try_retract(&srv, "fold-b", "folded into keep-pin, which says it better than this one").await;
    assert!(retract.starts_with("REFUSED") && retract.contains("revised in the last 30 days"), "{retract}");
    let unpin = try_unpin(&srv, "fold-b", Some(STALE_BECAUSE)).await;
    assert!(unpin.starts_with("REFUSED") && unpin.contains("revised in the last 30 days"), "{unpin}");
    assert!(still_pinned(&srv, "fold-b"));
}

/// A filler sentence in an old pinned note, with a reason naming the victim, is no fold: the
/// new text must carry the retracted note's own points.
#[tokio::test]
async fn a_filler_sentence_is_no_fold() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await;
    pinned_note_revised_now(&srv, "fold-a").await;
    dated_serving(&srv, &serve::time::now_iso8601());
    let filler = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "keep-pin".to_string(),
                text: Some("Receipts for the accountant are scanned on the first of each month. The weather is mild this week.".to_string()),
                because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(filler.starts_with("revised"), "{filler}");
    let refused = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner.").await;
    assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
    assert!(!is_retracted(&srv, "fold-a"));
}

/// A WORD SALAD IS NO FOLD: the survivor's added text must carry a real share of the retracted
/// note's own words (two thirds, at least three), not a handful picked out of a long note. A
/// survivor that already said the words, with a filler sentence added, is none either.
#[tokio::test]
async fn a_word_salad_is_no_fold_and_an_honest_restatement_is() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
    pinned_note_revised_now(&srv, "fold-a").await;
    let long = "Sunday dinners start early, family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.";
    assert!(shorten(&srv, "fold-a", long).await.starts_with("revised"));
    dated_serving(&srv, &serve::time::now_iso8601());
    let rewrite = |text: &'static str| {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "fold-b".to_string(),
                text: Some(text.to_string()),
                because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                ..Default::default()
            }),
        )
    };
    let reason = "folded into fold-b, which now carries the point about dinner.";
    // Four words of thirteen, padded: a salad.
    let salad = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert.").await;
    assert!(salad.starts_with("revised"), "{salad}");
    let refused = try_retract(&srv, "fold-a", reason).await;
    assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
    assert!(!is_retracted(&srv, "fold-a"));
    // The same salad, said once more with the words already in place and a filler sentence: still none.
    let again = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert. The weather is mild.").await;
    assert!(again.starts_with("revised"), "{again}");
    assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
    // An honest restatement of the whole point passes.
    let honest = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early: family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.").await;
    assert!(honest.starts_with("revised"), "{honest}");
    let folded = try_retract(&srv, "fold-a", reason).await;
    assert!(folded.starts_with("retracted"), "{folded}");
    assert!(is_retracted(&srv, "fold-a"));
}

/// A rewrite, then a revert, then a retract passes nothing: the survivor's CURRENT text is what is judged.
#[tokio::test]
async fn a_rewrite_that_was_reverted_is_no_fold() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
    pinned_note_revised_now(&srv, "fold-a").await;
    assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
    dated_serving(&srv, &serve::time::now_iso8601());
    let original = "The ferry to the island leaves at nine and returns before dusk.";
    let rewrite = |text: &str, because: &str| {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs { id: "fold-b".to_string(), text: Some(text.to_string()), because: Some(because.to_string()), ..Default::default() }),
        )
    };
    let carried = rewrite(
        "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
        "now also carries the point of fold-a, so that one can be folded",
    )
    .await;
    assert!(carried.starts_with("revised"), "{carried}");
    // Reverted to the old text.
    let reverted = rewrite(original, "putting the old text back after all, for now").await;
    assert!(reverted.starts_with("revised"), "{reverted}");
    let refused = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
    assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
    assert!(!is_retracted(&srv, "fold-a"));
    // Written again, it is a fold again.
    let again = rewrite(
        "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
        "now carries the point of fold-a again, so that one can be folded",
    )
    .await;
    assert!(again.starts_with("revised"), "{again}");
    assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("retracted"));
}

/// ITEM 3: a revise that gives targets and does not mention `always` KEEPS the pin; an
/// explicit `always: false` is the take-down and passes the gate: refused on a note in
/// use (naming the gate), through and listed on a stale one.
#[tokio::test]
async fn a_revise_without_always_keeps_the_pin_and_always_false_is_gated() {
    let (_dir, _db, srv) = unpin_fixture();
    pinned_note_revised_now(&srv, "keep-pin").await;
    let kept = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "keep-pin".to_string(),
                targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                because: Some("the note moves to the place it is really about, it is not going away".to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(kept.starts_with("revised"), "{kept}");
    assert!(still_pinned(&srv, "keep-pin"), "no `always` mentioned: the pin stays");
    let item = model::store::show(&srv.store.lock().unwrap(), "keep-pin").unwrap();
    assert!(item.bindings.iter().any(|b| matches!(b, Binding::Target { value, .. } if value == "src/other-place.rs")), "{item:?}");

    // Explicit always false on a note in use (revised just now): refused, naming the rule.
    let refused = srv
        .revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: "keep-pin".to_string(),
                always: Some(false),
                targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                because: Some(STALE_BECAUSE.to_string()),
                ..Default::default()
            }),
        )
        .await;
    assert!(refused.starts_with("REFUSED") && refused.contains("owner's rule for taking a pinned note down"), "{refused}");
    assert!(still_pinned(&srv, "keep-pin"));

    // A stale one passes and is listed.
    pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
    assert!(try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await.starts_with("revised"));
    assert!(!still_pinned(&srv, "gate-old"));
    let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX).unwrap();
    assert_eq!(listed.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["gate-old"]);
}
