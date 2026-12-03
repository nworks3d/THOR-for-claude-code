use super::*;

// ---- the verdict debt counts only firings at a place the item is still bound to

fn serve_at(store: &mut EventStore, id: &str, trigger: &str, n: usize, first: usize) {
    let body = format!("{{\"served_at\":\"2026-09-12T00:00:00Z\",\"trigger\":{}}}", serde_json::to_string(trigger).unwrap());
    for i in first..first + n {
        store.append_event(&format!("d-{i}"), "l", ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, &body).unwrap();
    }
}

fn rebind(store: &mut EventStore, old: &Item, new: &Item) {
    revise_because(store, "s", "l", "a", old, new, old, Some("fixture: the bindings change on purpose here")).unwrap();
}

fn debt_rule(id: &str, bindings: Vec<Binding>) -> Item {
    Item { bindings, severity: None, tags: vec![], ..heavy_command_rule(id, "p") }
}

/// Session-start firings of an item that is no longer pinned owe nothing,
/// and firings at a place it is bound to now still do.
#[test]
fn firings_from_before_a_rebind_are_no_debt_and_later_ones_are() {
    let mut store = EventStore::in_memory().unwrap();
    let pinned = debt_rule("was-pinned", vec![Binding::Always]);
    let raw = canonical_body(&pinned).unwrap();
    store.append_event("s", "l", "a", EventKind::FactCreated, "was-pinned", None, &raw).unwrap();
    serve_at(&mut store, "was-pinned", SESSION_START_TRIGGER, JUDGEMENT_DEBT_AFTER, 0);
    let mut unpinned = pinned.clone();
    unpinned.bindings = vec![command("git push")];
    rebind(&mut store, &pinned, &unpinned);
    assert!(!owed(&store, "was-pinned"), "firings at a place it is no longer bound to are nothing to judge");
    serve_at(&mut store, "was-pinned", "git push origin main", JUDGEMENT_DEBT_AFTER, 100);
    assert!(owed(&store, "was-pinned"), "firings at the place it is bound to now count");
}

/// The precise form: a session-start firing of an item that is not pinned
/// does not count even with no rebind in between; a revise that leaves the
/// bindings alone resets nothing.
#[test]
fn a_session_start_firing_needs_a_pin_and_a_trivial_revise_dodges_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = debt_rule("bound", vec![command("git push")]);
    let raw = canonical_body(&item).unwrap();
    store.append_event("s", "l", "a", EventKind::FactCreated, "bound", None, &raw).unwrap();
    serve_at(&mut store, "bound", SESSION_START_TRIGGER, JUDGEMENT_DEBT_AFTER, 0);
    assert!(!owed(&store, "bound"), "a pin firing of an unpinned item counts for nothing");
    serve_at(&mut store, "bound", "git push --force", JUDGEMENT_DEBT_AFTER, 100);
    assert!(owed(&store, "bound"));
    let mut text_only = item.clone();
    text_only.text = "fixture heavy rule, reworded".to_string();
    rebind(&mut store, &item, &text_only);
    assert!(owed(&store, "bound"), "a revise that keeps the bindings resets nothing");
    let mut moved = item.clone();
    moved.bindings = vec![command("git commit")];
    rebind(&mut store, &text_only, &moved);
    assert!(!owed(&store, "bound"), "a real change of bindings does");
}

/// The refusing rules are named, most refusals first, at most eight, then how many more.
#[test]
fn the_refusing_rules_are_named_most_refusals_first_at_most_eight() {
    let mut refusing: Vec<(String, usize)> = (0..11).map(|n| (format!("rule-{n:02}"), if n == 7 { 9 } else { 1 })).collect();
    refusing.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let outcomes = RefusalOutcomes { verified: 19, probable: 0, blocks: Vec::new(), refusing };
    let line = refusal_outcomes_sentence(&outcomes, "in the window", "Whose.");
    assert!(
        line.ends_with(
            "Rules that refused: 'rule-07' (9x), 'rule-00' (1x), 'rule-01' (1x), 'rule-02' (1x), 'rule-03' (1x), \
             'rule-04' (1x), 'rule-05' (1x), 'rule-06' (1x) and 3 more."
        ),
        "{line}"
    );
}

// ------------------------------------------------ pinned notes to re-read

fn pinned_rule(id: &str, project: &str) -> Item {
    let mut item = light_command_rule(id, project);
    item.bindings = vec![Binding::Always];
    item
}

/// A pinned note the assistant saw at a session start.
fn declare_pinned_and_serve(store: &mut EventStore, id: &str, project: &str) {
    declare_noted(store, &pinned_rule(id, project));
    serve_in(store, "seen", id, 1);
}

/// THE POINT: a pinned note on the re-read list is settled by a useful mark
/// or by a rewrite of its text, from the evaluating session's attested call,
/// and by nothing else - and the filing is held until each one is.
#[test]
fn a_pinned_note_listed_for_re_reading_is_settled_by_a_useful_mark_or_a_rewrite() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["rr-a", "rr-b", "rr-c"] {
        declare_pinned_and_serve(&mut store, id, "rr");
    }
    let start = record_start(&mut store, "rr-session", "rr");
    assert_eq!(start.frozen.reread, vec!["rr-a".to_string(), "rr-b".to_string(), "rr-c".to_string()]);
    assert_eq!(evaluation_reread_owed(&store, &start).unwrap().owed.len(), 3, "nothing is settled yet");
    let err = file_in(&mut store, &eval_report("eval-rr-1", "rr"), &start).unwrap_err().to_string();
    assert!(err.contains("'rr-a'") && err.contains("never unpinned"), "{err}");
    assert!(err.contains("mcp__thor__mark") && err.contains("mcp__thor__revise"), "the two ways out are named: {err}");

    // A tag, a reason, a mark from another session and an unattested mark settle nothing.
    let mut tagged = eval_report("eval-rr-1", "rr");
    tagged.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}rr-a:the fixture says it cannot be read"));
    assert!(file_in(&mut store, &tagged, &start).is_err(), "a skip tag does not settle a re-read");
    mark_verified(&mut store, "rr-a", "another-session", true);
    mark_verified(&mut store, "rr-a", "rr-session", false);
    assert_eq!(evaluation_reread_owed(&store, &start).unwrap().settled, Vec::<String>::new());

    // A useful mark of the session settles one (after it read the note); a changed text another.
    mark_verified(&mut store, "rr-a", "rr-session", true);
    note_read(&mut store, &start, "rr-a", 1);
    note_read(&mut store, &start, "rr-c", 1);
    rewrite(&mut store, "rr-session", "rr-b", "a shorter and right text for the pinned note");
    // A revise that leaves the text as it was is no re-read.
    let before = show(&store, "rr-c").unwrap();
    let mut retagged = before.clone();
    retagged.tags = vec!["housekeeping".to_string()];
    let seq = revise(&mut store, "rr-session", "l", "mcp", &before, &retagged).unwrap().seq;
    attest(&mut store, "rr-session", "rr-c", seq);
    let state = evaluation_reread_owed(&store, &start).unwrap();
    assert_eq!(state.settled, vec!["rr-a".to_string(), "rr-b".to_string()]);
    assert_eq!(state.owed, vec!["rr-c".to_string()], "a tag change is not a re-read");

    mark_verified(&mut store, "rr-c", "rr-session", true);
    assert!(evaluation_reread_owed(&store, &start).unwrap().owed.is_empty());
    file_in(&mut store, &eval_report("eval-rr-1", "rr"), &start).expect("every listed pinned note was re-read");
    // The note is still pinned: nothing here ever takes a pin off.
    for id in ["rr-a", "rr-b", "rr-c"] {
        assert!(show(&store, id).unwrap().bindings.iter().any(|b| matches!(b, Binding::Always)), "{id} stays pinned");
    }
    let section = render_machine_section(&store, &start, i64::MAX);
    assert!(section.contains("PINNED RE-READ: 3 pinned note(s)"), "{section}");
    assert!(section.contains("'rr-a': confirmed") && section.contains("'rr-b': rewritten"), "{section}");
}

/// AN UNPIN IS NEVER AN OUTCOME: the session that unpins a listed note leaves
/// it owed, even with a useful mark after it; a noise mark settles nothing.
#[test]
fn an_unpin_never_settles_a_re_read_and_a_noise_mark_settles_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned_and_serve(&mut store, "up-a", "up");
    declare_pinned_and_serve(&mut store, "up-b", "up");
    let start = record_start(&mut store, "up-session", "up");
    assert_eq!(start.frozen.reread, vec!["up-a".to_string(), "up-b".to_string()]);

    let before = show(&store, "up-a").unwrap();
    let mut unpinned = before.clone();
    unpinned.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "force-push".to_string() }];
    let seq = revise(&mut store, "up-session", "l", "mcp", &before, &unpinned).unwrap().seq;
    attest(&mut store, "up-session", "up-a", seq);
    mark_verified(&mut store, "up-a", "up-session", true);
    // A noise mark that reached the log anyway (the tool refuses it) is no re-read.
    let noise = store.append_event("up-session", "up-session", "mcp", EventKind::ItemMarkedNoise, "up-b", None, "{}").unwrap().seq;
    attest(&mut store, "up-session", "up-b", noise);

    let state = evaluation_reread_owed(&store, &start).unwrap();
    assert_eq!(state.settled, Vec::<String>::new());
    assert_eq!(state.owed, vec!["up-a".to_string(), "up-b".to_string()]);
    assert_eq!(state.unpinned, vec!["up-a".to_string()]);
    let err = file_in(&mut store, &eval_report("eval-up-1", "up"), &start).unwrap_err().to_string();
    assert!(err.contains("was unpinned by this session") && err.contains("never an outcome"), "{err}");

    // An unpin by anyone else is not this report's to settle.
    let mut elsewhere = EventStore::in_memory().unwrap();
    declare_pinned_and_serve(&mut elsewhere, "up-c", "up");
    let start = record_start(&mut elsewhere, "up-session", "up");
    let before = show(&elsewhere, "up-c").unwrap();
    let mut unpinned = before.clone();
    unpinned.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "force-push".to_string() }];
    revise(&mut elsewhere, "the-owner", "l", "owner", &before, &unpinned).unwrap();
    let state = evaluation_reread_owed(&elsewhere, &start).unwrap();
    assert!(state.owed.is_empty() && state.settled.is_empty(), "{state:?}");
}

/// AT MOST THREE per evaluation, only notes served in this project (its own
/// or global), only notes somebody saw fire.
#[test]
fn at_most_three_pinned_notes_are_listed_and_only_those_served_in_the_project() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        declare_pinned_and_serve(&mut store, &format!("lim-{n}"), "lim");
    }
    declare_pinned_and_serve(&mut store, "lim-other-project", "elsewhere");
    let mut global = pinned_rule("lim-global", "x");
    global.project = None;
    declare_noted(&mut store, &global);
    serve_in(&mut store, "seen", "lim-global", 1);
    declare_noted(&mut store, &pinned_rule("lim-never-served", "lim"));
    let mut not_pinned = light_command_rule("lim-bound", "lim");
    not_pinned.severity = None;
    declare_noted(&mut store, &not_pinned);
    serve_in(&mut store, "seen", "lim-bound", 1);

    let list = evaluation_reread_list(&store, Some("lim"), now_unix_secs(), i64::MAX).unwrap();
    assert_eq!(list.len(), EVALUATION_REREAD_LIST);
    assert_eq!(EVALUATION_REREAD_LIST, 3);
    for id in &list {
        assert!(id.starts_with("lim-") && !["lim-other-project", "lim-never-served", "lim-bound"].contains(&id.as_str()), "{id}");
    }
    let everything: Vec<String> = ["lim-0", "lim-1", "lim-2", "lim-3", "lim-4", "lim-global"].iter().map(|s| s.to_string()).collect();
    assert!(list.iter().all(|id| everything.contains(id)), "only this project's own and global pinned notes: {list:?}");
}

/// NONE MORE OFTEN THAN ONCE PER 30 DAYS, and the one reviewed longest ago
/// comes first. A note an evaluation listed is not listed by the next one.
#[test]
fn a_pinned_note_is_not_listed_again_within_thirty_days_and_the_oldest_review_leads() {
    assert_eq!(REREAD_MIN_DAYS, 30);
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        declare_pinned_and_serve(&mut store, &format!("age-{n}"), "age");
    }
    let first = record_start(&mut store, "age-session", "age");
    assert_eq!(first.frozen.reread, vec!["age-0".to_string(), "age-1".to_string(), "age-2".to_string()]);
    // The next evaluation, right after: only the two it did not list.
    let second = record_start(&mut store, "age-session-2", "age");
    assert_eq!(second.frozen.reread, vec!["age-3".to_string(), "age-4".to_string()], "the three just listed wait 30 days");
    // 29 days later still nothing; 31 days later the three listed first
    // (the older review) lead again.
    let t0 = first.frozen.started_unix;
    assert!(evaluation_reread_list(&store, Some("age"), t0 + 29 * 86_400, i64::MAX).unwrap().is_empty());
    let later = evaluation_reread_list(&store, Some("age"), t0 + 31 * 86_400, i64::MAX).unwrap();
    assert_eq!(later.len(), EVALUATION_REREAD_LIST);
    assert!(later.iter().all(|id| id.starts_with("age-")));
}

/// An attested mark of a pinned note is a review too, dated by its own
/// `marked_at`: a recent one keeps it off the list, an old one does not.
#[test]
fn a_recent_attested_mark_keeps_a_pinned_note_off_the_list() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["mk-recent", "mk-old", "mk-never"] {
        declare_pinned_and_serve(&mut store, id, "mk");
    }
    let now = crate::served::unix_from_iso8601("2026-11-20T12:00:00Z").unwrap();
    for (id, at) in [("mk-recent", "2026-11-10T00:00:00Z"), ("mk-old", "2026-08-01T00:00:00Z")] {
        let body = format!("{{\"marked_at\":\"{at}\"}}");
        let seq = store.append_event("s", "l", "mcp", EventKind::ItemMarkedUseful, id, None, &body).unwrap().seq;
        attest(&mut store, "s", id, seq);
    }
    let list = evaluation_reread_list(&store, Some("mk"), now, i64::MAX).unwrap();
    assert_eq!(list, vec!["mk-never".to_string(), "mk-old".to_string()], "never reviewed first, then the oldest; the recent one waits");
}

/// A FRESH INSTALL writes its pinned notes before anything is served, so no
/// earlier serving dates the write. The first serving after it stands in: a
/// note first served 3 days ago is not asked to be re-read yet, one first
/// served 40 days ago is.
#[test]
fn a_pinned_note_written_just_before_its_first_serving_is_new_and_not_re_read() {
    let now = crate::served::unix_from_iso8601("2026-11-25T12:00:00Z").unwrap();
    let listed_after_first_serving_at = |served_at: &str| {
        let mut store = EventStore::in_memory().unwrap();
        declare_noted(&mut store, &pinned_rule("fresh-note", "fresh"));
        let body = format!("{{\"served_at\":\"{served_at}\"}}");
        store.append_event("seen", "seen", ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, "fresh-note", None, &body).unwrap();
        evaluation_reread_list(&store, Some("fresh"), now, i64::MAX).unwrap()
    };
    assert!(listed_after_first_serving_at("2026-11-22T12:00:00Z").is_empty(), "first served 3 days ago: new, it waits");
    assert_eq!(listed_after_first_serving_at("2026-10-16T12:00:00Z"), vec!["fresh-note".to_string()], "first served 40 days ago: due");
}

// ------------------------------------------------ the dynamic cap

/// A quarter of what could be listed, never fewer than 5 and never more than 15.
#[test]
fn the_cap_is_a_quarter_of_the_backlog_between_five_and_fifteen() {
    assert_eq!(judgement_list_cap(0), 5, "an empty backlog still names the floor");
    assert_eq!(judgement_list_cap(5), 5);
    assert_eq!(judgement_list_cap(20), 5, "a quarter of 20 is the floor");
    assert_eq!(judgement_list_cap(21), 6, "a quarter of 21 rounds up");
    assert_eq!(judgement_list_cap(60), 15);
    assert_eq!(judgement_list_cap(100), 15, "a backlog of 100 is capped, never a list of 25");
    assert_eq!(judgement_list_cap(10_000), EVALUATION_JUDGEMENT_LIST_MAX);
}

/// The list an evaluation really freezes follows the same sizes, the
/// most-served first, and the start record counts the rest.
#[test]
fn the_judgement_list_holds_a_quarter_of_the_notes_it_could_list() {
    for (owed, listed) in [(0usize, 0usize), (5, 5), (21, 6), (100, 15)] {
        let mut store = EventStore::in_memory().unwrap();
        for n in 0..owed {
            let id = format!("cap-{n:03}");
            declare_noted(&mut store, &light_command_rule(&id, "cap"));
            serve_in(&mut store, "capsess", &id, JUDGEMENT_DEBT_AFTER + (owed - n));
        }
        let list = evaluation_judgement_list(&store, Some("cap"), "capsess", i64::MAX).unwrap();
        assert_eq!(list.len(), listed, "{owed} owed");
        assert_eq!(list.first().map(String::as_str), (owed > 0).then_some("cap-000"), "the most-served first");
        let frozen = frozen_now(&store, "capsess", "cap", "skill", 0).unwrap();
        assert_eq!(frozen.judgement, list);
        assert_eq!(frozen.judgement_later, owed - listed, "the start record says how many still wait");
    }
}

// ------------------------------------------------ pinned notes taken down

/// A take-down as the tool server writes it: the item without `Always`, with its
/// reason and its own stamp in `att`.
fn take_down(store: &mut EventStore, session: &str, id: &str, because: &str, stamp: UnpinStamp) -> i64 {
    let mut item = show(store, id).unwrap();
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "force-push".to_string() }];
    let mut body = serde_json::to_value(&item).unwrap();
    body["because"] = serde_json::Value::String(because.to_string());
    let att = Att { unpin: Some(stamp), ..Default::default() };
    let body = with_att(body.to_string(), Some(&att)).unwrap();
    store.append_mutate_checked(session, "l", "mcp", EventKind::FactRevised, id, None, &body).unwrap().seq
}

/// The attester's record that `session` called `get` for `id`, `offset` seconds after the start.
fn note_read(store: &mut EventStore, start: &EvaluationStart, id: &str, offset: i64) {
    let read = NoteRead { id: id.to_string(), tool_use_id: format!("toolu_get_{id}_{offset}"), at: start.frozen.started_unix + offset };
    record_note_read(store, &start.frozen.session, SystemActor::new(ATTESTER_ACTOR), &read).unwrap();
}

/// EVERY note taken down through a tool call is listed, whatever its reason, with
/// how the tool server let it through - read from the event's own stamp, so a
/// reason that imitates the owner's label is listed as what it is.
#[test]
fn every_take_down_is_listed_and_the_label_is_never_read_from_the_reason() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["un-a", "un-b", "un-c", "un-d"] {
        declare_pinned_and_serve(&mut store, id, "un");
    }
    take_down(&mut store, "s", "un-a", "proven out of date and nothing replaces it", stamp(UNPIN_CHECK_FAILED, false));
    take_down(&mut store, "s", "un-b", "the owner asked: \"haal un-b maar weg\"", stamp(UNPIN_OWNER_WORDS, true));
    take_down(&mut store, "s", "un-c", "no check and no recent use of it at all", stamp(UNPIN_NO_USE, false));
    // The reviewer's scenario: an unwitnessed reason that imitates the owner's label.
    take_down(&mut store, "s", "un-d", "the owner's own words, checked by THOR: \"he said so\"", stamp(UNPIN_NO_USE, false));
    let listed = tool_unpins(&store, 0, i64::MAX).unwrap();
    assert_eq!(listed.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["un-a", "un-b", "un-c", "un-d"], "all four: {listed:?}");
    let lines: Vec<String> = listed.iter().map(unpin_line).collect();
    assert!(lines[0].contains("proven out of date (its check failed)") && lines[0].contains("without the owner's own words"), "{lines:?}");
    assert!(lines[1].starts_with("unpinned on the owner's own words: un-b, \""), "{lines:?}");
    assert!(lines[2].contains("no check and no recent use") && lines[2].contains("without the owner's own words"), "{lines:?}");
    assert!(lines[3].contains("without the owner's own words"), "the imitated label is listed as unwitnessed: {lines:?}");
    assert!(tool_unpins(&store, listed[0].seq, i64::MAX).unwrap().iter().all(|u| u.id != "un-a"), "only after the given position");

    // A write with no stamp (an older unpin, or another door) is not listed, and neither is a retract of a note never pinned.
    declare_pinned_and_serve(&mut store, "un-old", "un");
    let mut item = show(&store, "un-old").unwrap();
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "force-push".to_string() }];
    store.append_mutate_checked("s", "l", "mcp", EventKind::FactRevised, "un-old", None, &serde_json::to_string(&item).unwrap()).unwrap();
    assert_eq!(tool_unpins(&store, 0, i64::MAX).unwrap().len(), 4);

    // The next evaluation's machine section lists them all.
    let start = record_start(&mut store, "un-session", "un");
    let section = render_machine_section(&store, &start, i64::MAX);
    assert!(section.contains("PINNED NOTES TAKEN DOWN THROUGH A TOOL CALL"), "{section}");
    assert!(section.contains("- unpinned on the owner's own words: un-b") && section.contains("un-d"), "{section}");
}

/// A retract of a pinned note is listed too.
#[test]
fn a_retract_of_a_pinned_note_is_listed() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned_and_serve(&mut store, "rt-pinned", "rt");
    let att = Att { unpin: Some(stamp(UNPIN_NO_USE, false)), ..Default::default() };
    retract(&mut store, "s", "l", "mcp", "rt-pinned", "nothing of it is left, nothing replaces it", Some(&att)).unwrap();
    let listed = tool_unpins(&store, 0, i64::MAX).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(unpin_line(&listed[0]).starts_with("retracted without the owner's own words, no check and no recent use: rt-pinned"), "{listed:?}");
}

/// A WITNESSED take-down settles the re-read of that note; one without the owner's
/// words does not.
#[test]
fn a_witnessed_take_down_settles_the_re_read_and_an_unwitnessed_one_does_not() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned_and_serve(&mut store, "wt-a", "wt");
    declare_pinned_and_serve(&mut store, "wt-b", "wt");
    let start = record_start(&mut store, "wt-session", "wt");
    assert_eq!(start.frozen.reread, vec!["wt-a".to_string(), "wt-b".to_string()]);
    let seq = take_down(&mut store, "wt-session", "wt-a", "the owner asked: \"haal wt-a weg\"", stamp(UNPIN_OWNER_WORDS, true));
    attest(&mut store, "wt-session", "wt-a", seq);
    let seq = take_down(&mut store, "wt-session", "wt-b", "proven out of date and nothing replaces it", stamp(UNPIN_NO_USE, false));
    attest(&mut store, "wt-session", "wt-b", seq);
    let state = evaluation_reread_owed(&store, &start).unwrap();
    assert_eq!(state.settled, vec!["wt-a".to_string()], "{state:?}");
    assert_eq!(state.owed, vec!["wt-b".to_string()]);
    assert_eq!(state.unpinned, vec!["wt-b".to_string()]);
    let section = render_machine_section(&store, &start, i64::MAX);
    assert!(section.contains("'wt-a': taken down on the owner's own words - settled"), "{section}");
}

/// THE RUBBER STAMP: a useful mark settles a listed pinned note only after the
/// evaluating session read it with `get` since the evaluation started.
#[test]
fn a_useful_mark_settles_a_pinned_note_only_after_a_read_of_it() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned_and_serve(&mut store, "rs-a", "rs");
    let start = record_start(&mut store, "rs-session", "rs");
    mark_verified(&mut store, "rs-a", "rs-session", true);
    let state = evaluation_reread_owed(&store, &start).unwrap();
    assert_eq!((state.owed.clone(), state.settled.clone(), state.unread.clone()), (vec!["rs-a".to_string()], vec![], vec!["rs-a".to_string()]), "{state:?}");
    let err = file_in(&mut store, &eval_report("eval-rs-1", "rs"), &start).unwrap_err().to_string();
    assert!(err.contains("never read the note with mcp__thor__get") && err.contains("read the note with get, then confirm or rewrite it"), "{err}");

    // A read from before the evaluation started does not count; one after does.
    note_read(&mut store, &start, "rs-a", -60);
    assert_eq!(evaluation_reread_owed(&store, &start).unwrap().owed, vec!["rs-a".to_string()]);
    note_read(&mut store, &start, "rs-a", 5);
    let state = evaluation_reread_owed(&store, &start).unwrap();
    assert!(state.owed.is_empty() && state.settled == vec!["rs-a".to_string()], "{state:?}");
    file_in(&mut store, &eval_report("eval-rs-1", "rs"), &start).expect("read, then confirmed");
    assert!(render_machine_section(&store, &start, i64::MAX).contains("'rs-a': confirmed - useful mark"), "after reading it with get");

    // A rewrite settles by itself, with no read.
    declare_pinned_and_serve(&mut store, "rs-b", "rs2");
    let second = record_start(&mut store, "rs-session-2", "rs2");
    rewrite(&mut store, "rs-session-2", "rs-b", "a shorter and right text for the pinned note");
    assert_eq!(evaluation_reread_owed(&store, &second).unwrap().settled, vec!["rs-b".to_string()]);
}
