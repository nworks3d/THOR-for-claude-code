use super::*;

/// A SECOND EVALUATION OF A PROJECT ON THE SAME DAY
/// Every text named `eval-<project>-<date>`, which the first
/// evaluation's report already held, so the second one could only
/// overwrite it and never closed. The free id is now named, a filing under
/// the taken one is refused with that id, and filing under it closes the
/// evaluation while the first report stays as it was.
#[test]
fn a_second_evaluation_on_the_same_day_is_told_the_next_free_id_and_closes_under_it() {
    let mut store = EventStore::in_memory().unwrap();
    let day = "2026-11-18";
    let plain = format!("eval-p-{day}");
    assert_eq!(free_evaluation_report_id(&store, "p", day), plain, "nothing holds it yet");

    file_now(&mut store, &eval_report(&plain, "p")).expect("the first evaluation files its report");
    let first_text = show(&store, &plain).unwrap().text;
    assert_eq!(free_evaluation_report_id(&store, "p", day), format!("{plain}-2"));
    assert_eq!(free_evaluation_report_id(&store, "q", day), format!("eval-q-{day}"), "another project is untouched");

    let second = record_start(&mut store, "s", "p");
    assert!(evaluation_still_open(&store, &second, now_unix_secs()));
    let refused = report_id_taken_refusal(&store, &second, &plain, day).expect("the earlier report's id is refused");
    assert!(refused.fix.contains(&format!("'{plain}-2'")) && refused.fix.contains("nothing was written"), "{}", refused.fix);
    assert!(refused.problem.contains(&plain), "{}", refused.problem);
    assert_eq!(report_id_taken_refusal(&store, &second, &format!("{plain}-2"), day), None, "the free id is fine");

    file_in(&mut store, &eval_report(&format!("{plain}-2"), "p"), &second).expect("the free id files");
    assert!(!evaluation_still_open(&store, &second, now_unix_secs()), "filing under -2 closes the second evaluation");
    assert_eq!(show(&store, &plain).unwrap().text, first_text, "the first report is untouched");
    assert_eq!(free_evaluation_report_id(&store, "p", day), format!("{plain}-3"));
    assert_eq!(
        report_id_taken_refusal(&store, &second, &format!("{plain}-2"), day),
        None,
        "a correction of the evaluator's own report of this evaluation stays allowed"
    );
}

/// `eval-Trade bot-2026-11-18` had two heads, `show`
/// fails on it, and the id was not counted taken, so another evaluation
/// could be filed under it. A diverged id is taken, with the usual refusal.
#[test]
fn a_diverged_report_id_counts_as_taken_and_names_the_next_free_id() {
    let mut store = EventStore::in_memory().unwrap();
    let day = "2026-11-18";
    let id = format!("eval-p-{day}");
    store.append_event("s1", "l1", "test", EventKind::FactCreated, &id, None, "not json").unwrap();
    store.append_event("s1", "l1", "test", EventKind::FactRevised, &id, Some("stale"), "also not json").unwrap();
    assert!(matches!(show(&store, &id), Err(ReadError::Diverged(_))), "the fixture is diverged");

    let start = record_start(&mut store, "s", "p");
    let refused = report_id_taken_refusal(&store, &start, &id, day).expect("a diverged id is taken");
    assert!(refused.fix.contains(&format!("'{id}-2'")) && refused.fix.contains("nothing was written"), "{}", refused.fix);
    assert!(refused.problem.contains(&id), "{}", refused.problem);
    assert_eq!(report_id_taken_refusal(&store, &start, &format!("{id}-2"), day), None, "the next id is free");
}

// ------------------------- the verdict cap and the crowded places

/// A rule bound to the file `path`, for the crowded-place tests. Written
/// raw: the write gate refuses a fifth claimant on a full place, and the
/// stores this is about were filled before it did.
fn at_path(id: &str, project: Option<&str>, path: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("fixture rule {id} about {path}"),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this turns out to be wrong".to_string()),
        check: None,
    }
}

/// `at_path`, an informing note: decided by a Note trial.
fn put_note_at(store: &mut EventStore, id: &str, project: Option<&str>, path: &str) {
    let item = at_path(id, project, path);
    legacy_tried(store, &item, &sealed(&item, RecordedVerdict::Note));
}

/// `at_path`, a costly rule whose check can refuse: decided as a wired rule.
fn put_refusing_at(store: &mut EventStore, id: &str, project: Option<&str>, path: &str) {
    let mut item = at_path(id, project, path);
    item.severity = Some(Severity::Costly);
    // The text names the check's literal (A4), or the trial leaves it undecided.
    item.text = format!("fixture rule {id}: never use --force on {path}");
    item.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    legacy_tried(store, &item, &sealed(&item, RecordedVerdict::RuleWired));
}

#[test]
fn the_judgement_threshold_and_caps_are_the_owners_numbers() {
    assert_eq!(JUDGEMENT_DEBT_AFTER, 10);
    assert_eq!((EVALUATION_JUDGEMENT_LIST_MIN, EVALUATION_JUDGEMENT_LIST_MAX, EVALUATION_JUDGEMENT_BACKLOG_EVALUATIONS), (5, 15, 4));
    assert_eq!(EVALUATION_OUTRANKED_LIST, 3);
}

#[test]
fn the_judgement_list_holds_at_most_five_items_the_most_served_first() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..8 {
        declare_noted(&mut store, &light_command_rule(&format!("cap-rule-{n}"), "cap"));
        // 10, 11, ... 17 sessions: rule 7 is the most served.
        serve_in(&mut store, "s", &format!("cap-rule-{n}"), JUDGEMENT_DEBT_AFTER + n);
    }
    let list = evaluation_judgement_list(&store, Some("cap"), "s", i64::MAX);
    assert_eq!(list, ["cap-rule-7", "cap-rule-6", "cap-rule-5", "cap-rule-4", "cap-rule-3"], "{list:?}");
    assert_eq!(judgement_debt_in_project(&store, Some("cap")).len(), 8, "the rest stays owed store-wide");
}

#[test]
fn items_served_in_equally_many_sessions_are_listed_by_id() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["tie-f", "tie-b", "tie-e", "tie-a", "tie-d", "tie-c", "tie-g"] {
        declare_noted(&mut store, &light_command_rule(id, "tie"));
        serve_in(&mut store, "s", id, JUDGEMENT_DEBT_AFTER);
    }
    let list = evaluation_judgement_list(&store, Some("tie"), "s", i64::MAX);
    assert_eq!(list, ["tie-a", "tie-b", "tie-c", "tie-d", "tie-e"], "{list:?}");
}

#[test]
fn one_session_short_of_the_threshold_is_not_on_the_list_and_the_threshold_is() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("short", "t"));
    declare_noted(&mut store, &light_command_rule("enough", "t"));
    serve_in(&mut store, "s", "short", JUDGEMENT_DEBT_AFTER - 1);
    serve_in(&mut store, "s", "enough", JUDGEMENT_DEBT_AFTER);
    assert_eq!(evaluation_judgement_list(&store, Some("t"), "s", i64::MAX), ["enough"]);
}

#[test]
fn a_place_holds_exactly_what_a_block_shows_before_it_is_crowded() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..crate::item::MAX_ITEMS {
        put_note_at(&mut store, &format!("full-{n}"), Some("crowd"), "deploy.sh");
    }
    assert!(outranked_places(&store, "crowd").is_empty(), "four facts fill a block exactly");
    put_note_at(&mut store, "full-4", Some("crowd"), "deploy.sh");
    // A global fact counts for every project, so a project's own five and
    // one global are six.
    put_note_at(&mut store, "global-on-it", None, "deploy.sh");
    let places = outranked_places(&store, "crowd");
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!((places[0].value.as_str(), places[0].occupants.len()), ("deploy.sh", 6), "{places:?}");
    assert!(places[0].occupants.contains(&"global-on-it".to_string()), "{places:?}");
    // Another project sees only the global one of them.
    assert!(outranked_places(&store, "elsewhere").is_empty());
}

/// A HOST crowds like a file: five facts on one host are listed, four are
/// not, and the write gate (which counts Path, Dir and Command) still takes
/// the fifth.
#[test]
fn a_crowded_host_is_listed_and_the_write_gate_still_accepts_a_fifth() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        let mut item = at_path(&format!("host-{n}"), Some("crowd"), "127.0.0.1:27182");
        item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: "127.0.0.1:27182".to_string() }];
        legacy_tried(&mut store, &item, &sealed(&item, RecordedVerdict::Note));
        if n == 3 {
            assert!(outranked_places(&store, "crowd").is_empty(), "four facts on a host fill a block exactly");
        }
    }
    let places = outranked_places(&store, "crowd");
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!((places[0].kind, places[0].value.as_str(), places[0].occupants.len()), (TargetKind::Host, "127.0.0.1:27182", 5));
    assert_eq!(places[0].label(), "127.0.0.1:27182");
}

#[test]
fn a_crowded_place_lists_its_refusing_rules_first() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..4 {
        put_note_at(&mut store, &format!("a-note-{n}"), Some("order"), "go.sh");
    }
    put_refusing_at(&mut store, "z-rule", Some("order"), "go.sh");
    let places = outranked_places(&store, "order");
    assert_eq!(places[0].occupants[0], "z-rule", "{places:?}");
}

#[test]
fn a_place_where_nothing_honest_can_give_way_is_never_listed() {
    let mut store = EventStore::in_memory().unwrap();
    // Six heavier refusing rules: every exit would clear a true check.
    for n in 0..6 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("hard"), "release.sh");
    }
    assert!(outranked_places(&store, "hard").is_empty());
    // Four of them and two informing notes: removing the notes is honest.
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..4 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("mix"), "release.sh");
    }
    put_note_at(&mut store, "soft-0", Some("mix"), "release.sh");
    put_note_at(&mut store, "soft-1", Some("mix"), "release.sh");
    assert_eq!(outranked_places(&store, "mix").len(), 1);
    // Five of them and one note: removing the note still leaves five.
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("five"), "release.sh");
    }
    put_note_at(&mut store, "soft-0", Some("five"), "release.sh");
    assert!(outranked_places(&store, "five").is_empty());
}

#[test]
fn an_evaluation_lists_at_most_three_crowded_places_the_most_crowded_first() {
    let mut store = EventStore::in_memory().unwrap();
    for (file, count) in [("a.sh", 5), ("b.sh", 9), ("c.sh", 6), ("d.sh", 7), ("e.sh", 5)] {
        for n in 0..count {
            put_note_at(&mut store, &format!("{}-{n}", file.trim_end_matches(".sh")), Some("many"), file);
        }
    }
    let places = outranked_places(&store, "many");
    let named: Vec<(&str, usize)> = places.iter().map(|p| (p.value.as_str(), p.occupants.len())).collect();
    assert_eq!(named, [("b.sh", 9), ("d.sh", 7), ("c.sh", 6)]);
}

#[test]
fn a_start_freezes_the_crowded_places_and_a_real_retract_settles_one() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..6 {
        put_note_at(&mut store, &format!("crowd-{n}"), Some("crowd"), "deploy.sh");
    }
    let start = record_start(&mut store, "s", "crowd");
    assert_eq!(start.frozen.outranked.len(), 1, "{:?}", start.frozen.outranked);
    let ids = frozen_ids(&start);
    assert!(ids.contains(&"crowd-0".to_string()) && ids.contains(&"crowd-5".to_string()), "its occupants are frozen: {ids:?}");
    assert_eq!(evaluation_outranked_owed(&store, &start).len(), 1);

    retract(&mut store, "s", "l", "a", "crowd-5", "stale, the deploy moved to CI", None).unwrap();
    assert_eq!(evaluation_outranked_owed(&store, &start).len(), 1, "five facts are still more than a block shows");
    retract(&mut store, "s", "l", "a", "crowd-4", "stale, the deploy moved to CI", None).unwrap();
    assert!(evaluation_outranked_owed(&store, &start).is_empty(), "four facts fill a block: settled");
}

// ------------------------------------------- the always place (the session start block)

fn pinned_item(id: &str, project: Option<&str>, text_len: usize) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("{id} {}", "w".repeat(text_len)),
        bindings: vec![Binding::Always],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this turns out to be wrong".to_string()),
        check: None,
    }
}

fn standing_bytes(store: &EventStore, project: &str) -> usize {
    let candidates = all_live_items(store);
    standing_block_bytes(&standing_in_block(&candidates, Some(project), None))
}

/// A store whose block of project `p` is as full as 260-character pins make
/// it: less than one more of them fits. Returns the bytes still free.
fn fill_standing_block(store: &mut EventStore) -> usize {
    let mut n = 0;
    while standing_bytes(store, "p") + 280 <= crate::item::STANDING_BLOCK_LIMIT_BYTES {
        legacy_tried(store, &pinned_item(&format!("pin-{n:03}"), Some("p"), 260), &sealed(&pinned_item(&format!("pin-{n:03}"), Some("p"), 260), RecordedVerdict::Note));
        n += 1;
    }
    crate::item::STANDING_BLOCK_LIMIT_BYTES - standing_bytes(store, "p")
}

#[test]
fn a_pin_that_would_overflow_the_session_start_block_is_refused_and_stores_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let free = fill_standing_block(&mut store);
    assert!(free < 280, "fixture: the block is full");
    let before = all_live_items(&store).len();

    let err = declare(&mut store, "s", "l", "a", &pinned_item("one-too-many", Some("p"), 270)).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("session start block of project 'p'"), "{}", refusal.problem);
    assert!(refusal.problem.contains(&crate::item::STANDING_BLOCK_LIMIT_BYTES.to_string()), "{}", refusal.problem);
    // The order: fold what says the same, unpin or retract what carries nothing, then ask the owner.
    let (fold, down, owner) = (refusal.fix.find("(1) FOLD"), refusal.fix.find("(2) UNPIN OR RETRACT"), refusal.fix.find("(3) If none can go, ASK THE OWNER"));
    assert!(fold.is_some() && down > fold && owner > down, "{}", refusal.fix);
    assert_eq!(all_live_items(&store).len(), before, "nothing was stored");
    assert!(show(&store, "one-too-many").is_err());

    // A global pin is judged in every project that has pins.
    let err = declare(&mut store, "s", "l", "a", &pinned_item("global-too-many", None, 270)).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)), "{err}");
}

#[test]
fn a_pin_that_fits_the_session_start_block_passes() {
    let mut store = EventStore::in_memory().unwrap();
    let free = fill_standing_block(&mut store);
    let len = free - "- [fits] fits ".len() - 1;
    let fits = pinned_item("fits", Some("p"), len);
    assert_eq!(crate::item::standing_line("fits", &fits.text).len() + 1, free, "fixture: exactly the room left");
    declare(&mut store, "s", "l", "a", &fits).expect("a pin that fits is stored");
    assert_eq!(standing_bytes(&store, "p"), crate::item::STANDING_BLOCK_LIMIT_BYTES);
    // An empty store takes a first pin.
    let mut empty = EventStore::in_memory().unwrap();
    declare(&mut empty, "s", "l", "a", &pinned_item("first", Some("p"), 280)).expect("room is plenty");
}

#[test]
fn pinning_revising_longer_and_other_writes_follow_the_same_count() {
    let mut store = EventStore::in_memory().unwrap();
    fill_standing_block(&mut store);
    // A fact bound to a file is not in the block; it may be written freely.
    let mut elsewhere = at_path("elsewhere", Some("p"), "src/a.rs");
    elsewhere.text = format!("{} {}", elsewhere.text, "w".repeat(250));
    declare(&mut store, "s", "l", "a", &elsewhere).expect("a file-bound fact never touches the block");
    // Pinning it (the pin tool is a revise adding Always) is refused.
    let mut pinned = elsewhere.clone();
    pinned.bindings.push(Binding::Always);
    let err = revise(&mut store, "s", "l", "a", &elsewhere, &pinned).unwrap_err();
    assert!(matches!(err, WriteError::Refused(ref r) if r.problem.contains("session start block")), "{err}");
    // A pinned fact made longer is refused, shorter or equal passes.
    let pin = show(&store, "pin-000").unwrap();
    let mut longer = pin.clone();
    longer.text.push_str(&"w".repeat(300));
    assert!(matches!(revise(&mut store, "s", "l", "a", &pin, &longer), Err(WriteError::Refused(_))));
    let mut shorter = pin.clone();
    shorter.text.truncate(100);
    revise(&mut store, "s", "l", "a", &pin, &shorter).expect("a shorter pin makes room");
}

#[test]
fn retracting_a_pin_makes_room_for_the_write_that_was_refused() {
    let mut store = EventStore::in_memory().unwrap();
    fill_standing_block(&mut store);
    let probe = pinned_item("probe", Some("p"), 270);
    assert!(declare(&mut store, "s", "l", "a", &probe).is_err());
    retract(&mut store, "s", "l", "a", "pin-000", "stale, the deploy moved to CI", None).unwrap();
    declare(&mut store, "s", "l", "a", &probe).expect("room after the retract");
}

#[test]
fn an_overflowing_session_start_block_is_the_first_crowded_place_and_a_retract_settles_it() {
    let mut store = EventStore::in_memory().unwrap();
    // Fixtures written straight to the log, as the owner's store got there:
    // 40 pins of 260 characters do not fit in 9,800 bytes.
    for n in 0..40 {
        let item = pinned_item(&format!("pin-{n:03}"), Some("p"), 260);
        legacy_tried(&mut store, &item, &sealed(&item, RecordedVerdict::Note));
    }
    // And a crowded file place that has more occupants than the pinned one.
    for n in 0..9 {
        put_note_at(&mut store, &format!("crowd-{n}"), Some("p"), "deploy.sh");
    }
    let places = outranked_places(&store, "p");
    assert!(places[0].always && places[0].label() == STANDING_PLACE_LABEL, "{places:?}");
    assert_eq!(places[1].value, "deploy.sh", "{places:?}");
    let left_out = places[0].occupants.len();
    assert!(left_out >= 5, "40 pins of 272 bytes leave about 6 out: {left_out}");

    let start = record_start(&mut store, "s", "p");
    assert!(start.frozen.outranked[0].always);
    assert!(evaluation_outranked_owed(&store, &start).iter().any(|(label, _)| label == STANDING_PLACE_LABEL));

    // Retract until the block fits: settled.
    for n in 0..40 {
        if !evaluation_outranked_owed(&store, &start).iter().any(|(label, _)| label == STANDING_PLACE_LABEL) {
            break;
        }
        retract(&mut store, "s", "l", "a", &format!("pin-{n:03}"), "stale, the deploy moved to CI", None).unwrap();
    }
    assert!(!evaluation_outranked_owed(&store, &start).iter().any(|(label, _)| label == STANDING_PLACE_LABEL));
    assert!(standing_bytes(&store, "p") <= crate::item::STANDING_BLOCK_LIMIT_BYTES);
    assert!(outranked_places(&store, "p").iter().all(|p| !p.always), "a block that fits is not listed");
    // A place of another project that holds no pins is never listed for it.
    assert!(outranked_places(&store, "elsewhere").iter().all(|p| !p.always));
}

#[test]
fn a_move_settles_a_crowded_place_too() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        put_note_at(&mut store, &format!("move-{n}"), Some("mv"), "deploy.sh");
    }
    let start = record_start(&mut store, "s", "mv");
    assert_eq!(evaluation_outranked_owed(&store, &start).len(), 1);
    let before = at_path("move-4", Some("mv"), "deploy.sh");
    let mut after = before.clone();
    after.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "scripts/ci.sh".to_string() }];
    revise(&mut store, "s", "l", "a", &before, &after).unwrap();
    assert!(evaluation_outranked_owed(&store, &start).is_empty());
}

#[test]
fn a_report_is_refused_while_a_crowded_place_is_still_crowded_and_files_once_it_is_not() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..6 {
        put_note_at(&mut store, &format!("crowd-{n}"), Some("crowd"), "deploy.sh");
    }
    let err = file_now(&mut store, &eval_report("eval-crowd-1", "crowd")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("1 crowded place(s)") && refusal.problem.contains("'deploy.sh' (6 facts"), "{}", refusal.problem);
    assert!(refusal.problem.contains("FOLD") && refusal.problem.contains("MOVE") && refusal.problem.contains("RETRACT"), "{}", refusal.problem);

    retract(&mut store, "s", "l", "a", "crowd-5", "stale, the deploy moved to CI", None).unwrap();
    retract(&mut store, "s", "l", "a", "crowd-4", "stale, the deploy moved to CI", None).unwrap();
    file_now(&mut store, &eval_report("eval-crowd-1", "crowd")).expect("a place a block can show whole holds nothing back");
}

/// B5, B6: a point in the OWNER QUEUE - its subject carried by a valid
/// evaluation, still blocked at the next start - holds no filing: the
/// report of that next evaluation files. It counts against the owner's
/// budget, and only more than `OPEN_POINTS_OWNER_BUDGET` of them open the
/// owner's session with the banner.
#[test]
fn a_point_in_the_owner_queue_does_not_hold_the_filing() {
    let mut store = EventStore::in_memory().unwrap();
    let blocker = Blocker::NoWorkingCopy { project: "q".to_string() };
    let mut held = heavy_command_rule("q-file", "q");
    held.check = Some(Check::Contains { path: "README.md".to_string(), literal: "alpha line".to_string() });
    legacy(&mut store, &held);
    let machine = SystemActor::new(EVAL_MACHINE_ACTOR);
    let point_id = machine_point_id("q", &blocker);
    write_machine_point(&mut store, machine, "s1", "q", &blocker, "fixture point: no working copy of q").unwrap();
    let carried = |carried_by: Vec<Carrier>| MachinePass {
        blocked: 1,
        items: vec![machine_item("q-file", MachineOutcome::Blocked, "no working copy", Some(&blocker))],
        points: vec![MachinePoint {
            id: point_id.clone(),
            blocker: MachineBlocker::of(&blocker),
            rules: vec!["q-file".to_string()],
            carried_by,
        }],
        ..MachinePass::default()
    };
    let first = record_start_only(&mut store, "s1", "q");
    record_evaluation_batch(&mut store, machine, &first, "fixture, decided", vec![], 0, vec![], carried(vec![])).unwrap();
    assert!(owner_queue(&store, "q").is_empty(), "no valid evaluation has carried it yet");

    // The validator's record of a valid filing while the point held.
    let validation = EvaluationValidation {
        valid: true,
        why: String::new(),
        drift: false,
        report: "eval-q-1".to_string(),
        report_seq: 1,
        project: Some("q".to_string()),
        session: "s1".to_string(),
        agent: None,
        started_seq: Some(first.frozen.started_seq),
        filed_seq: Some(first.frozen.started_seq + 2),
        filed_at: Some("2026-09-29T10:00:00Z".to_string()),
        machine_sha256: Some("x".to_string()),
        verdicts: VerdictShares::default(),
        carry: vec![CarryEntry { subject: "q".to_string(), carried: 0, session: "s1".to_string(), agent: None }],
    };
    let validator = SystemActor::new(EVAL_VALIDATOR_ACTOR);
    assert!(record_evaluation_validation(&mut store, validator, &validation).unwrap().is_some());
    assert!(record_evaluation_validation(&mut store, validator, &validation).unwrap().is_none(), "recorded once");
    let err = record_evaluation_validation(&mut store, machine, &validation).unwrap_err().to_string();
    assert!(err.contains("eval-validator only"), "{err}");

    let queue = owner_queue(&store, "q");
    assert_eq!(queue.len(), 1);
    assert_eq!((queue[0].0.id.as_str(), queue[0].1.len()), (point_id.as_str(), 1));
    assert_eq!(carriers_in_words(&queue[0].1), "session s1 on 2026-09-29");
    assert_eq!(owner_queue_banner("q", queue.len()), None, "within the budget: no banner");
    assert_eq!(owner_queue_banner("q", OPEN_POINTS_OWNER_BUDGET), None);
    assert_eq!(
        owner_queue_banner("q", OPEN_POINTS_OWNER_BUDGET + 1).as_deref(),
        Some("[THOR] 9 open points wait on YOU in q (budget 8) - each one says what to do, step by step")
    );

    // The next evaluation, the point in the owner queue: the report files.
    let carriers = carriers_of(&store, "q", "q", i64::MAX);
    let second = record_start_only(&mut store, "s2", "q");
    let second = record_evaluation_batch(&mut store, machine, &second, "fixture, decided", vec![], 0, vec![], carried(carriers)).unwrap();
    let filed = file_in(&mut store, &eval_report("eval-q-2", "q"), &second).expect("an owner-queue point holds no filing");
    let text = show(&store, "eval-q-2").unwrap().text;
    assert!(
        text.contains(&format!("'{point_id}' about 'q' (no-working-copy): holds 1 rule(s); carried by 1 valid evaluation(s) - in the owner queue: the owner decides - the last 1: session s1 on 2026-09-29")),
        "{text}"
    );
    assert!(filed.seq > second.seq);
}

#[test]
fn start_record_round_trips_its_frozen_lists() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("rt-judge", "rt"));
    serve_in(&mut store, "rt-session", "rt-judge", JUDGEMENT_DEBT_AFTER);
    legacy_thinly_answered(&mut store, "rt-owed", Some("rt"));
    declare(&mut store, "s", "l", "a", &open_point("open-rt-1", "rt")).unwrap();
    let start = record_start(&mut store, "rt-session", "rt");

    assert_eq!(start.id, format!("evaluation-start-rt-{}", start.frozen.started_seq));
    assert_eq!(start.seq, start.frozen.started_seq + 1, "written right at the tip it froze");
    assert_eq!(start.frozen.judgement, vec!["rt-judge".to_string()]);
    assert_eq!(start.frozen.batch, Some(vec!["rt-owed".to_string()]));
    assert_eq!(start.frozen.batch_later, 0);
    assert_eq!(start.frozen.a4_list, Some(vec![]));
    assert_eq!(start.frozen.open_points, vec!["open-rt-1".to_string()]);
    assert_eq!(start.frozen.machine.as_ref().map(|m| m.needs_agent), Some(1));

    assert_eq!(open_evaluation_start(&store, "rt-session", "rt"), Some(start.clone()), "read back from the log");
    assert_eq!(evaluation_starts_of_session(&store, "rt-session"), vec![start.clone()]);
    assert_eq!(open_evaluation_start(&store, "another-session", "rt"), None);
    // Two events, both by eval-machine in the evaluating session: the
    // start record with no batch, then the ONE revise that adds it.
    let events = store.get_events_by_entity(&start.id).unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![EventKind::FactCreated, EventKind::FactRevised]);
    assert!(events.iter().all(|e| e.actor == EVAL_MACHINE_ACTOR && e.session_id == "rt-session"));
    assert!(!events[0].body.contains("\"batch\":"), "the start record is written before the batch exists: {}", events[0].body);
    assert!(frozen_of(&events[0].body).is_some_and(|f| !f.decided() && f.judgement == start.frozen.judgement));
    assert_eq!(start.batch_seq, Some(events[1].seq));
    let event = events.last().unwrap();
    assert!(event.body.ends_with(&format!(",\"frozen\":{}}}", serde_json::to_string(&start.frozen).unwrap())), "{}", event.body);
    let item = show(&store, &start.id).unwrap();
    assert_eq!((item.kind, item.tags.clone()), (Kind::Report, vec![EVALUATION_START_TAG.to_string()]));

    // Only eval-machine writes one, and never twice on one id.
    let again = Item { text: "again".to_string(), ..item.clone() };
    assert!(record_evaluation_start(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &again, &start.frozen).is_err());
    let other = Item { id: evaluation_start_id("rt", 999_999), ..item.clone() };
    assert!(record_evaluation_start(&mut store, SystemActor::new("retest"), &other, &start.frozen).is_err());
    let err = declare(&mut store, "s", "l", "mcp", &other).unwrap_err();
    assert!(err.to_string().contains("does not begin with 'evaluation-start-'"), "{err}");
    assert_eq!(evaluation_starts_of_session(&store, "rt-session").len(), 1);
}

/// D9: a verdict outside an attested THOR call - a `serve mark` from a
/// shell - before the start cannot shrink the frozen list; an attested
/// one can.
#[test]
fn an_unattested_verdict_does_not_shrink_the_frozen_list() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ua-1", "ua-2", "ua-3"] {
        declare_noted(&mut store, &light_command_rule(id, "ua"));
        serve_in(&mut store, "ua-session", id, JUDGEMENT_DEBT_AFTER);
    }
    mark_verified(&mut store, "ua-1", "shell", false);
    store.append_event("shell", "shell", "cli", EventKind::ItemMarkedNoise, "ua-2", None, "{}").unwrap();
    mark_verified(&mut store, "ua-3", "ua-session", true);
    let start = record_start(&mut store, "ua-session", "ua");
    assert_eq!(start.frozen.judgement, vec!["ua-1".to_string(), "ua-2".to_string()], "only the attested verdict cleared its item");
}

#[test]
fn verdict_from_another_session_does_not_settle_the_judgement_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("vs-item", "vs"));
    serve_in(&mut store, "vs-session", "vs-item", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "vs-session", "vs");
    assert_eq!(start.frozen.judgement, vec!["vs-item".to_string()]);

    mark_verified(&mut store, "vs-item", "another-session", true);
    mark_verified(&mut store, "vs-item", "vs-session", false);
    let err = file_in(&mut store, &eval_report("eval-vs-1", "vs"), &start).unwrap_err();
    assert!(err.to_string().contains("'vs-item'"), "another session's verdict, and an unattested one, settle nothing: {err}");

    mark_verified(&mut store, "vs-item", "vs-session", true);
    file_in(&mut store, &eval_report("eval-vs-1", "vs"), &start).expect("this session's attested verdict settles it");
}

/// F15: folding a listed item into another (an attested retract) settles
/// it; the same retract from a shell does not; a listed item pinned
/// mid-evaluation is skipped. None of them holds the filing for good: the
/// unattested one can still be skipped with a reason.
#[test]
fn an_attested_retract_after_the_start_settles_a_listed_item() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ar-folded", "ar-shell", "ar-pinned"] {
        declare_noted(&mut store, &light_command_rule(id, "ar"));
        serve_in(&mut store, "ar-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "ar-session", "ar");
    assert_eq!(start.frozen.judgement.len(), 3);

    let folded = retract(&mut store, "ar-session", "l", "mcp", "ar-folded", "folded into 'ar-pinned'", None).unwrap();
    attest(&mut store, "ar-session", "ar-folded", folded.seq);
    let mut pinned = show(&store, "ar-pinned").unwrap();
    let before = pinned.clone();
    pinned.bindings.push(Binding::Always);
    let pin = revise(&mut store, "ar-session", "l", "mcp", &before, &pinned).unwrap();
    attest(&mut store, "ar-session", "ar-pinned", pin.seq);

    let judgement = evaluation_judgement_owed(&store, &start, &[]);
    assert_eq!(judgement.settled, vec!["ar-folded".to_string()]);
    assert_eq!(judgement.owed, vec!["ar-shell".to_string()], "nothing was done about this one yet");
    assert!(!judgement.owed.contains(&"ar-pinned".to_string()) && !judgement.settled.contains(&"ar-pinned".to_string()), "pinned: skipped");
    assert!(frozen_writes_in_window(&store, &start, None).outside.is_empty(), "attested writes are no side door");

    let mut skipping = eval_report("eval-ar-1", "ar");
    skipping.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}ar-shell:its command is gone and I never saw it fire"));
    file_in(&mut store, &skipping, &start).expect("the one left owed can be skipped with a reason");
}

/// D10: the same retract from a shell - no stamp of the tool server - is
/// a write to a frozen item behind the evaluation. It settles nothing,
/// the filing is refused naming the item, the log seq and the door, and
/// once the start record is closed as void the session has no evaluation
/// open any more. THOR's own writes in the window (a retest, the machine
/// pass, the attester) never do that (G15.4).
#[test]
fn a_side_door_write_to_a_frozen_item_refuses_the_filing_and_voids_the_evaluation() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["sd-shell", "sd-machine"] {
        declare_noted(&mut store, &light_command_rule(id, "sd"));
        serve_in(&mut store, "sd-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "sd-session", "sd");
    assert_eq!(start.frozen.judgement.len(), 2);

    // THOR's own writes: a revise by the retest, and the attester's record.
    let rule = show(&store, "sd-machine").unwrap();
    let record = sealed(&rule, RecordedVerdict::Note);
    let by_retest =
        revise_tried_scoped(&mut store, "retest", "retest", SystemActor::new("retest"), &rule, &rule, &rule, None, None, Some(&record), None, None)
            .unwrap();
    assert_eq!(by_retest.actor, "retest");
    mark_verified(&mut store, "sd-machine", "sd-session", true);
    mark_verified(&mut store, "sd-shell", "sd-session", true);
    assert_eq!(frozen_writes_in_window(&store, &start, None), FrozenWrites::default(), "machine writes and verdicts void nothing");
    assert!(check_evaluation_report_filing(&store, &eval_report("eval-sd-1", "sd"), FilingContext::new(INFLIGHT_UNSEEN, start.clone()).as_ref()).is_none());

    let shell = retract(&mut store, "shell", "l", "cli", "sd-shell", "fixture-command-sd-shell no longer exists", None).unwrap();
    let written = frozen_writes_in_window(&store, &start, None);
    assert_eq!(written.outside.len(), 1, "{written:?}");
    assert_eq!((written.outside[0].id.as_str(), written.outside[0].seq), ("sd-shell", shell.seq));
    assert!(written.outside[0].door.contains("written by 'cli' with no stamp of THOR's tool server"), "{:?}", written.outside[0]);
    assert_eq!(frozen_writes_in_window(&store, &start, Some(shell.seq - 1)).outside.len(), 0, "truncated before it: nothing");

    let err = file_in(&mut store, &eval_report("eval-sd-1", "sd"), &start).unwrap_err().to_string();
    assert!(
        err.starts_with(&format!("'sd-shell' was changed at log seq {} outside an attested THOR call of this evaluation (", shell.seq)),
        "{err}"
    );
    assert!(err.contains("An evaluation whose list was changed behind it cannot count. The next Stop starts a fresh evaluation with a fresh list"), "{err}");
    assert!(show(&store, "eval-sd-1").is_err(), "nothing filed");

    // Closing it: one more revise by eval-machine on the start record.
    assert_eq!(open_evaluation_start(&store, "sd-session", "sd").map(|s| s.id), Some(start.id.clone()));
    let actor = || SystemActor::new(EVAL_MACHINE_ACTOR);
    assert!(record_evaluation_void(&mut store, SystemActor::new("retest"), &start, &written.outside[0]).is_err(), "eval-machine only");
    let void = record_evaluation_void(&mut store, actor(), &start, &written.outside[0]).unwrap();
    assert_eq!(void.frozen.void.as_ref(), Some(&written.outside[0]));
    assert_eq!(void.batch_seq, start.batch_seq, "the batch record's seq stays the batch record's");
    assert_eq!(open_evaluation_start(&store, "sd-session", "sd"), None, "a void evaluation is not open");
    let events = store.get_events_by_entity(&start.id).unwrap();
    assert_eq!(events.len(), 3, "the start, the batch record, the void mark");
    assert!(events.iter().all(|e| e.actor == EVAL_MACHINE_ACTOR));
    assert!(show(&store, &start.id).unwrap().text.contains("THIS EVALUATION IS VOID: 'sd-shell' was changed at log seq"));
    let again = record_evaluation_void(&mut store, actor(), &start, &written.outside[0]).unwrap();
    assert_eq!(again, void, "voided once");
    assert_eq!(store.get_events_by_entity(&start.id).unwrap().len(), 3);
    // Filing under the void record is refused with the same sentence,
    // and the refusal for "nothing open" names why.
    let err = file_in(&mut store, &eval_report("eval-sd-1", "sd"), &void).unwrap_err().to_string();
    assert!(err.starts_with("'sd-shell' was changed at log seq"), "{err}");
    let none = no_open_evaluation_refusal(&store, "sd-session", "sd");
    assert!(none.problem.contains("is void: 'sd-shell' was changed at log seq"), "{}", none.problem);
    // A fresh start has a fresh list: the retracted item is not on it.
    let fresh = record_start(&mut store, "sd-session", "sd");
    assert_eq!(fresh.frozen.judgement, Vec::<String>::new(), "sd-machine was judged, sd-shell is gone");
    file_in(&mut store, &eval_report("eval-sd-1", "sd"), &fresh).expect("the fresh evaluation files");
}

/// A write of the filing turn: stamped as the evaluating session's own
/// THOR call, not verified yet. It counts as not yet attested, and the
/// refusal says to end the turn once - it is never a side door.
#[test]
fn a_write_of_the_filing_turn_is_not_yet_attested_and_the_refusal_says_end_the_turn() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["tn-marked", "tn-folded"] {
        declare_noted(&mut store, &light_command_rule(id, "tn"));
        serve_in(&mut store, "tn-session", id, JUDGEMENT_DEBT_AFTER);
    }
    let start = record_start(&mut store, "tn-session", "tn");
    let stamp = |tool_use_id: &str| Att {
        tool_use_id: Some(tool_use_id.to_string()),
        args_sha256: "fixture".to_string(),
        session_hint: Some("tn-session".to_string()),
        inflight: Some(INFLIGHT_UNSEEN.to_string()),
        side_door: None,
        unpin: None,
    };
    let body = with_att(serde_json::json!({"id": "tn-marked"}).to_string(), Some(&stamp("toolu_mark"))).unwrap();
    let mark = store.append_event("tn-session", "tn-session", "mcp", EventKind::ItemMarkedUseful, "tn-marked", None, &body).unwrap();
    let fold = retract(&mut store, "tn-session", "l", "mcp", "tn-folded", "folded into 'tn-marked'", Some(&stamp("toolu_fold"))).unwrap();

    let judgement = evaluation_judgement_owed(&store, &start, &[]);
    assert_eq!(judgement.owed.len(), 2, "{judgement:?}");
    assert_eq!(judgement.unverified, vec![("tn-folded".to_string(), fold.seq), ("tn-marked".to_string(), mark.seq)]);
    let written = frozen_writes_in_window(&store, &start, None);
    assert!(written.outside.is_empty(), "a call of this session waiting for its check is no side door: {written:?}");
    assert_eq!(written.pending, vec![("tn-folded".to_string(), fold.seq)]);

    let err = file_in(&mut store, &eval_report("eval-tn-1", "tn"), &start).unwrap_err().to_string();
    assert!(err.contains(TURN_NOT_ENDED), "{err}");
    assert!(err.contains("the verdicts you gave in this turn are checked when the turn ends - end the turn once, then file again"), "{err}");
    assert!(err.contains(&format!("'tn-marked' (its verdict at log seq {})", mark.seq)), "{err}");

    // The turn ends: the Stop records both as attested.
    attest(&mut store, "tn-session", "tn-marked", mark.seq);
    attest(&mut store, "tn-session", "tn-folded", fold.seq);
    file_in(&mut store, &eval_report("eval-tn-1", "tn"), &start).expect("verified, so the report files");
}

/// A write of ANOTHER session in the window, still waiting for its own
/// session's check, is not listed as "checked at the end of this turn" in
/// this session's machine section: that session's Stop attests it.
#[test]
fn another_sessions_pending_write_is_not_listed_as_checked_at_the_end_of_this_turn() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("ow-rule", "ow"));
    serve_in(&mut store, "ow-session", "ow-rule", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "ow-session", "ow");
    let stamp = |session: &str, tool_use_id: &str| Att {
        tool_use_id: Some(tool_use_id.to_string()),
        args_sha256: "fixture".to_string(),
        session_hint: Some(session.to_string()),
        inflight: Some(INFLIGHT_UNSEEN.to_string()),
        side_door: None,
        unpin: None,
    };
    let theirs = with_att(serde_json::json!({"id": "ow-rule"}).to_string(), Some(&stamp("other-session", "toolu_theirs"))).unwrap();
    store.append_event("other-session", "other-session", "mcp", EventKind::ItemMarkedNoise, "ow-rule", None, &theirs).unwrap();
    let ours = with_att(serde_json::json!({"id": "ow-rule"}).to_string(), Some(&stamp("ow-session", "toolu_ours"))).unwrap();
    let mine = store.append_event("ow-session", "ow-session", "mcp", EventKind::ItemMarkedUseful, "ow-rule", None, &ours).unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("checked at the end of this turn: 1 write(s)."), "{section}");
    assert!(section.contains(&format!("at log seq {}: a THOR call not verified yet", mine.seq)), "{section}");
    assert!(!section.contains("toolu_theirs") && section.matches("a THOR call not verified yet").count() == 1, "{section}");
}

/// R15.6 at the store: a verdict on an item that is NOT on the frozen
/// list settles nothing on it, and neither does an unattested verdict on
/// one that is - a side-door mark, a mark from another session. The list
/// stays owed for exactly those ids, and the evaluation is not voided: a
/// verdict is no write to the item.
#[test]
fn off_list_and_unattested_verdicts_do_not_settle_the_list() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["ol-a", "ol-b", "ol-c"] {
        declare_noted(&mut store, &light_command_rule(id, "ol"));
        serve_in(&mut store, "ol-session", id, JUDGEMENT_DEBT_AFTER);
    }
    declare_noted(&mut store, &light_command_rule("ol-off-list", "ol"));
    serve_in(&mut store, "ol-session", "ol-off-list", 3);
    let start = record_start(&mut store, "ol-session", "ol");
    assert_eq!(start.frozen.judgement, vec!["ol-a".to_string(), "ol-b".to_string(), "ol-c".to_string()]);

    // Off the list: an attested verdict of this very session.
    mark_verified(&mut store, "ol-off-list", "ol-session", true);
    // On the list, none attested for this session: a side-door client
    // (recorded unattested), a shell mark with no stamp at all (never
    // recorded), another session's attested verdict.
    mark_verified(&mut store, "ol-a", "ol-session", false);
    store.append_event("shell", "shell", "cli", EventKind::ItemMarkedUseful, "ol-b", None, "{}").unwrap();
    mark_verified(&mut store, "ol-c", "another-session", true);

    let judgement = evaluation_judgement_owed(&store, &start, &[]);
    assert_eq!(judgement.owed, vec!["ol-a".to_string(), "ol-b".to_string(), "ol-c".to_string()]);
    assert!(judgement.settled.is_empty() && judgement.unverified.is_empty(), "{judgement:?}");
    assert_eq!(frozen_writes_in_window(&store, &start, None), FrozenWrites::default(), "a verdict voids nothing");
    let err = file_in(&mut store, &eval_report("eval-ol-1", "ol"), &start).unwrap_err().to_string();
    assert!(err.contains("3 item(s) fired in this session"), "{err}");
    for id in ["'ol-a'", "'ol-b'", "'ol-c'"] {
        assert!(err.contains(id), "{id}: {err}");
    }
    assert!(!err.contains("ol-off-list"), "the off-list item is not this report's: {err}");

    // The machine section of the report that does file lists them as
    // side doors, and the three items as skipped.
    let mut skipping = eval_report("eval-ol-1", "ol");
    for id in ["ol-a", "ol-b", "ol-c"] {
        skipping.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}{id}:judged through a side door, never read here"));
    }
    file_in(&mut store, &skipping, &start).expect("skipped with a reason");
    let text = show(&store, "eval-ol-1").unwrap().text;
    assert!(text.contains("totals: 0 useful, 0 noise, 3 skipped"), "{text}");
    let side = text.split("SIDE DOORS: ").nth(1).expect("the side-door block");
    assert!(side.starts_with("2 write(s) outside an attested THOR call during the evaluation itself (log seq "), "{side}");
    assert!(side.contains("- 'ol-a' item_marked_useful at log seq") && side.contains("fixture: no toolUseId in the call's _meta"), "{side}");
    assert!(side.contains("- 'ol-b' item_marked_useful at log seq") && side.contains("written by 'cli' with no stamp"), "{side}");
    assert!(!side.contains("'ol-c'") && !side.contains("ol-off-list"), "an attested call of any session is no side door: {side}");
}

/// Field test 11: the TEETH sentence left out the rules tried again and
/// left as they were, so "tried 36" listed parts that summed to 35. Every
/// outcome the pass can record has a part in the sentence.
#[test]
fn the_teeth_sentence_parts_add_up_to_the_number_tried() {
    let mut store = EventStore::in_memory().unwrap();
    let outcomes = [
        MachineOutcome::Rule,
        MachineOutcome::Rule,
        MachineOutcome::Note,
        MachineOutcome::PendingHung,
        MachineOutcome::PendingKept,
        MachineOutcome::PendingKept,
        MachineOutcome::Blocked,
        MachineOutcome::NeedsAgent,
        MachineOutcome::A4Only,
        MachineOutcome::Unchanged,
        MachineOutcome::Unchanged,
        MachineOutcome::Unchanged,
    ];
    let items: Vec<MachineItem> =
        outcomes.iter().enumerate().map(|(n, o)| machine_item(&format!("tp-{n}"), *o, "fixture", None)).collect();
    let count = |o: MachineOutcome| items.iter().filter(|i| i.outcome == o).count();
    let pass = MachinePass {
        bites: count(MachineOutcome::Rule),
        notes: count(MachineOutcome::Note),
        pending_hung: count(MachineOutcome::PendingHung),
        blocked: count(MachineOutcome::Blocked),
        needs_agent: count(MachineOutcome::NeedsAgent),
        a4_only: count(MachineOutcome::A4Only),
        items: items.clone(),
        ..MachinePass::default()
    };
    assert_eq!(
        pass.bites + pass.notes + pass.pending_hung + pass.blocked + pass.needs_agent + pass.a4_only + pass.left_as_they_were(),
        items.len(),
        "every outcome has exactly one part"
    );
    let first = record_start_only(&mut store, "tp-session", "tp");
    let start = record_evaluation_batch(&mut store, SystemActor::new(EVAL_MACHINE_ACTOR), &first, "fixture, decided", vec![], 0, vec![], pass)
        .unwrap();
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    let line = section.lines().find(|l| l.starts_with("TEETH: THOR tried")).expect("the TEETH sentence");
    let tried: usize = line.split_whitespace().nth(3).and_then(|n| n.parse().ok()).expect("the tried count");
    let parts = line.split("): ").nth(1).and_then(|p| p.split(", not reached").next()).expect("the parts");
    let sum: usize =
        parts.split(", ").map(|part| part.split_whitespace().next().and_then(|n| n.parse::<usize>().ok()).expect("a count")).sum();
    assert_eq!((tried, sum), (12, 12), "{line}");
    assert!(line.contains("5 tried again and left as they were"), "{line}");
}

/// B1: the machine section is a pure function of the log truncated at F.
/// The filed report records what the false-block sweep found at the start,
/// beside the proxy that cannot see it - and nothing when it found nothing.
#[test]
fn the_machine_section_records_the_sweeps_findings_from_the_start_record() {
    let mut signals = SignalsSoFar::default();
    let mut frozen = Frozen {
        session: "s".to_string(),
        project: "demo".to_string(),
        started_seq: 5,
        started_by: "command".to_string(),
        started_unix: 1_790_000_000,
        prev_report_seq: 0,
        judgement: vec![],
        judgement_later: 0,
        reread: vec![],
        batch: Some(vec![]),
        batch_later: 0,
        a4_list: Some(vec![]),
        open_points: vec![],
        machine: Some(MachinePass { signals: Some(signals.clone()), ..MachinePass::default() }),
        void: None,
        superseded: None,
        fired: Default::default(),
        outranked: Vec::new(),
        report_id: String::new(),
        said: None,
    };
    assert_eq!(false_block_sweep_line(&frozen), "", "nothing found, nothing said");
    signals.sweep = vec![
        SweepHit { rule: "acme-wipe-ban".into(), kind: "rule".into(), refuses: 4, of: 900, ran_fine: 2, example: "x".into() },
        SweepHit { rule: "ask-user-to-check".into(), kind: "answer".into(), refuses: 3, of: 80, ran_fine: 1, example: "y".into() },
    ];
    signals.sweep_more = 1;
    frozen.machine = Some(MachinePass { signals: Some(signals), ..MachinePass::default() });
    let line = false_block_sweep_line(&frozen);
    assert_eq!(
        line,
        "\nFALSE-BLOCK SWEEP at the start: 3 item(s) would refuse or fire on real calls or replies of the last 30 days \
         that ran fine: 'acme-wipe-ban', 'ask-user-to-check' and 1 more (the start note lists each with its example)."
    );
}

/// The same start and the same F give the same bytes - whatever was
/// appended after F, and on a copy of the log that ends at F.
#[test]
fn machine_section_is_a_pure_function_of_the_log() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["mp-useful", "mp-noise", "mp-skipped"] {
        declare_noted(&mut store, &light_command_rule(id, "mp"));
        serve_in(&mut store, "mp-session", id, JUDGEMENT_DEBT_AFTER);
    }
    legacy_thinly_answered(&mut store, "mp-batch", Some("mp"));
    serve_n(&mut store, "mp-batch", "hook", 1);
    let start = record_start(&mut store, "mp-session", "mp");
    assert_eq!(start.frozen.batch(), ["mp-batch".to_string()]);

    let useful = mark_verified(&mut store, "mp-useful", "mp-session", true);
    let noise = store.append_event("mp-session", "mp-session", "mcp", EventKind::ItemMarkedNoise, "mp-noise", None, "{}").unwrap().seq;
    record_write_verification(&mut store, "mp-session", SystemActor::new(ATTESTER_ACTOR), &WriteCheck { entity_id: "mp-noise", event_seq: noise, attested: true, agent_id: Some("a1"), why: "fixture" }).unwrap();
    let settled = settle_by_naming_the_trigger(&mut store, "mp-batch");
    attest(&mut store, "mp-session", "mp-batch", settled.seq);
    store.append_event("x", "x", "hook", EventKind::GateRefused, "mp-batch", None, "{}").unwrap();

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert_eq!(render_machine_section(&store, &start, filed_seq), section, "twice the same");
    let expected_first = format!("=== MACHINE SECTION: derived from the log, seq {} to {filed_seq}; renderer {}; it cannot be edited ===", start.frozen.started_seq, gate::MACHINE_RENDERER_REV);
    assert_eq!(section.lines().next(), Some(expected_first.as_str()));
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
    assert!(section.contains(&format!("EVALUATION: project 'mp'; session mp-session (the main session, agent a1); started by skill (THOR's record '{}'", start.id)), "{section}");
    assert!(section.contains(&format!("- 'mp-useful': useful - verdict at log seq {useful} by the main session")), "{section}");
    assert!(section.contains(&format!("- 'mp-noise': noise - verdict at log seq {noise} by agent a1")), "{section}");
    assert!(section.contains("- 'mp-skipped': skipped - no verdict from this evaluation"), "{section}");
    assert!(section.contains("totals: 1 useful, 1 noise, 1 skipped, 0 retracted or taken off the rule track, 0 pinned; 50% useful of 2 verdict(s)."), "{section}");
    assert!(section.contains("frozen batch: 1 rule(s)."), "{section}");
    assert!(
        section.contains(&format!("- 'mp-batch': a note by THOR's trial at log seq {}, written by an attested THOR call of the main session", settled.seq)),
        "{section}"
    );
    assert!(section.contains("frozen A4 list: 0 rule(s)."), "{section}");
    assert!(section.contains("OPEN POINTS: 0 of THOR's own, 0 legacy."), "{section}");
    assert!(section.contains("1 not verified yet"), "the hook's refusal in the window has no recorded check: {section}");
    assert!(section.contains("SIDE DOORS: 0 write(s) outside an attested THOR call during the evaluation itself (log seq "), "{section}");
    assert_eq!(
        machine_section_summary(&store, &start, filed_seq),
        MachineSummary {
            started_seq: start.frozen.started_seq,
            filed_seq,
            listed: 3,
            useful: 1,
            noise: 1,
            skipped: 1,
            teeth_listed: 1,
            ..MachineSummary::default()
        }
    );

    // A copy of the log that ENDS at F gives the same bytes.
    let shipped: Vec<thor_core::event_store::ShippedEvent> =
        store.get_all_events().unwrap().iter().filter(|e| e.seq <= filed_seq).map(|e| e.to_shipped()).collect();
    let mut truncated = EventStore::in_memory().unwrap();
    truncated.ingest_batch(&shipped).unwrap();
    assert_eq!(truncated.get_next_seq().unwrap() - 1, filed_seq);
    assert_eq!(render_machine_section(&truncated, &start, filed_seq), section, "the truncated log renders the same bytes");

    // Everything appended after F changes nothing about the section at F:
    // a side-door verdict, a retract of a listed item, a new verdict, the
    // attester's record of each, more refusals.
    mark_verified(&mut store, "mp-skipped", "mp-session", true);
    mark_verified(&mut store, "mp-useful", "shell", false);
    retract(&mut store, "shell", "l", "cli", "mp-noise", "fixture-command-mp-noise no longer exists", None).unwrap();
    store.append_event("x", "x", "hook", EventKind::GateRefused, "mp-batch", None, "{}").unwrap();
    let other = record_start(&mut store, "other-session", "mp");
    file_in(&mut store, &eval_report("eval-mp-other", "mp"), &other).unwrap();
    assert_eq!(render_machine_section(&store, &start, filed_seq), section, "later events do not reach a section at F");
    assert_ne!(render_machine_section(&store, &start, store.get_next_seq().unwrap() - 1), section, "a later F reads them");
}

/// An agent cleared a TRUE check with a because and the
/// machine section said "0 weakenings", so the owner could only see it in
/// the item's history. A check cleared, moved to another file or changed in
/// the window by a write that is not THOR's own is listed and counted; THOR's
/// own verdict clearing a check (a note by its trial) is the pass's, not a
/// weakening to report.
#[test]
fn a_check_cleared_or_moved_in_the_window_is_in_the_machine_section() {
    let mut store = EventStore::in_memory().unwrap();
    let rule_with = |id: &str, anchor: &str, check: Check| {
        let mut item = checked_sample();
        item.id = id.to_string();
        item.project = Some("mp".to_string());
        item.text = format!("{anchor} keeps the line `keep me` for {id}.");
        item.bindings = vec![Binding::Target { kind: crate::item::TargetKind::Path, value: anchor.to_string() }];
        item.check = Some(check);
        // A check that guards its point carries no "nothing can catch
        // this" reason beside it.
        item.tags.clear();
        item
    };
    let plan = rule_with("plan-here", "files/PLAN.md", Check::PathExists { path: "files/PLAN.md".to_string() });
    let moved = rule_with("moved-here", "docs/A.md", Check::Contains { path: "docs/A.md".to_string(), literal: "keep me".to_string() });
    let noted = rule_with("noted-here", "docs/B.md", Check::PathExists { path: "docs/B.md".to_string() });
    for item in [&plan, &moved, &noted] {
        declare(&mut store, "mp-session", "l", "test", item).unwrap();
    }
    let start = record_start(&mut store, "mp-session", "mp");

    // An agent clears one check and moves another's file, each with a because.
    let mut cleared = plan.clone();
    cleared.check = None;
    let baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&plan);
    let cleared_at = revise_because(&mut store, "mp-session", "l", "mcp", &baseline, &cleared, &plan, Some("the file is in a full anchor")).unwrap().seq;
    let mut elsewhere = moved.clone();
    elsewhere.check = Some(Check::Contains { path: "docs/B.md".to_string(), literal: "keep me".to_string() });
    let moved_at = revise_because(&mut store, "mp-session", "l", "mcp", &moved, &elsewhere, &moved, Some("the file moved")).unwrap().seq;
    // THOR's own verdict clears a check as well (a note): not listed.
    let mut as_note = noted.clone();
    as_note.check = None;
    let body = canonical_body(&as_note).unwrap();
    store.append_event("mp-session", "l", "teeth-eval", EventKind::FactRevised, &noted.id, None, &body).unwrap();

    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(
        section.contains("rules whose check was cleared, moved or changed by an agent's write rather than THOR's own trial in the window: 2."),
        "{section}"
    );
    assert!(
        section.contains(&format!("- 'plan-here': check cleared (path_exists files/PLAN.md) at log seq {cleared_at} by")),
        "{section}"
    );
    assert!(section.contains("reason: the file is in a full anchor"), "{section}");
    assert!(
        section.contains(&format!("- 'moved-here': check moved from contains docs/A.md to contains docs/B.md at log seq {moved_at} by")),
        "{section}"
    );
    assert!(!section.contains("'noted-here'"), "THOR's own verdict is not an agent's weakening: {section}");
    assert_eq!(machine_section_summary(&store, &start, filed_seq).checks_weakened, 2);
}

/// The disputes of the window, one line each, derived from the log: the
/// argument, the calls or spans it names and the writer's own reason -
/// "no reason recorded" when there is none.
#[test]
fn the_machine_section_lists_every_dispute_with_its_argument_its_literal_and_its_reason() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "md-session", "demo");
    declare_disputed(&mut store, "dsp-span", Some("the version line moves with every release, so it may change"), may_change("version"));
    declare_disputed(&mut store, "dsp-call", None, |f| {
        f.disputes.legitimate_calls = vec!["git bundle list-heads backup.bundle".to_string()]
    });
    declare_disputed(&mut store, "dsp-kept", Some("refusing every push is the whole intent of this ban"), |f| {
        f.accept_refusing = vec!["git push origin main".to_string()]
    });
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains("\nnotes by dispute written in the window: 2.\n- 'dsp-span' at log seq"), "{section}");
    assert!(
        section.contains(": may_change ['version'] - because: the version line moves with every release, so it may change"),
        "{section}"
    );
    assert!(
        section.contains(": legitimate_calls ['git bundle list-heads backup.bundle'] - because: no reason recorded"),
        "a dispute with no reason says so: {section}"
    );
    assert!(section.contains("\nrules kept with accept_refusing written in the window: 1.\n- 'dsp-kept' at log seq"), "{section}");
    assert!(
        section.contains(": accept_refusing ['git push origin main'] - because: refusing every push is the whole intent of this ban"),
        "{section}"
    );
    assert!(section.is_ascii() && !section.contains('\r'), "plain ASCII, LF only");
}

/// The agent's later revise with a reason is the dispute verified, and the
/// section says so on the same line.
#[test]
fn the_machine_section_says_when_a_dispute_was_verified_afterwards() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "mv-session", "demo");
    declare_disputed(&mut store, "dsp-later", Some("the first reason, written with the dispute"), may_change("version"));
    let existing = show(&store, "dsp-later").unwrap();
    let seq = revise_tried_scoped(&mut store, "mv-session", "l", "a", &existing, &existing, &existing, Some("restated: only the version number moves"), None, None, None, None)
        .unwrap()
        .seq;
    let filed_seq = store.get_next_seq().unwrap() - 1;
    let section = render_machine_section(&store, &start, filed_seq);
    assert!(section.contains(&format!("- since then verified at log seq {seq} by ")), "{section}");
    assert!(section.contains(": restated: only the version number moves"), "{section}");
}

/// THOR's own retest carries a dispute forward under its own name; the
/// reason is still the writer's, looked up through it.
#[test]
fn a_dispute_reason_is_read_through_thors_own_retest_writes() {
    let mut store = EventStore::in_memory().unwrap();
    declare_disputed(&mut store, "dsp-carried", Some("the version line moves with every release"), may_change("version"));
    let existing = show(&store, "dsp-carried").unwrap();
    let mut fields = trial_fields(&existing, RecordedVerdict::Note);
    fields.disputes.may_change = vec!["version".to_string()];
    let record = TrialRecord::seal(fields);
    revise_tried_scoped(&mut store, "retest", "l", SystemActor::new("retest"), &existing, &existing, &existing, Some("no tooth bites"), None, Some(&record), None, None)
        .unwrap();
    assert_eq!(current_dispute_reason(&store, "dsp-carried").as_deref(), Some("the version line moves with every release"));
    declare_disputed(&mut store, "dsp-silent", None, may_change("version"));
    assert_eq!(current_dispute_reason(&store, "dsp-silent"), None, "no reason was ever recorded");
    assert_eq!(current_dispute_reason(&store, "no-such-item"), None);
}

/// The agent's "confirm the dispute" call is a bare revise with a reason: no
/// trial record of its own. The reason it gives is the newest one for the
/// dispute, and doctor reads it from here - a dispute the writer left no
/// reason for shows the confirming one, and a later confirmation beats an
/// earlier reason. A reason given before the dispute began is not its reason.
#[test]
fn a_dispute_reason_follows_a_later_bare_revise_with_a_reason() {
    let mut store = EventStore::in_memory().unwrap();
    // The reason of an earlier life of the same item, before any dispute.
    declare(&mut store, "s", "l", "a", &plain_note("dsp-bare")).unwrap();
    let before = show(&store, "dsp-bare").unwrap();
    revise_tried_scoped(&mut store, "s", "l", "a", &before, &before, &before, Some("an older reason from before the dispute"), None, None, None, None).unwrap();
    declare_disputed(&mut store, "dsp-bare2", None, may_change("version"));
    assert_eq!(current_dispute_reason(&store, "dsp-bare2"), None, "none was given yet");
    let existing = show(&store, "dsp-bare2").unwrap();
    revise_tried_scoped(&mut store, "s", "l", "a", &existing, &existing, &existing, Some("checked the file: only the version number moves"), None, None, None, None).unwrap();
    assert_eq!(current_dispute_reason(&store, "dsp-bare2").as_deref(), Some("checked the file: only the version number moves"));
    revise_tried_scoped(&mut store, "s", "l", "a", &existing, &existing, &existing, Some("restated later: the heading never changes, the number does"), None, None, None, None).unwrap();
    assert_eq!(
        current_dispute_reason(&store, "dsp-bare2").as_deref(),
        Some("restated later: the heading never changes, the number does"),
        "the newest reason wins"
    );
    // THOR's own retest after the confirmation keeps it visible.
    let mut fields = trial_fields(&existing, RecordedVerdict::Note);
    fields.disputes.may_change = vec!["version".to_string()];
    let record = TrialRecord::seal(fields);
    revise_tried_scoped(&mut store, "retest", "l", SystemActor::new("retest"), &existing, &existing, &existing, Some("no tooth bites"), None, Some(&record), None, None).unwrap();
    assert_eq!(
        current_dispute_reason(&store, "dsp-bare2").as_deref(),
        Some("restated later: the heading never changes, the number does")
    );
    // An item that carries no dispute has no dispute reason, whatever it was revised for.
    assert_eq!(current_dispute_reason(&store, "dsp-bare"), None);
}

/// A refusal in an item's history carries the call it refused, as the
/// log kept it (redacted when it was written), cut to a short excerpt -
/// so a reader can tell a wrong refusal from a right one.
#[test]
fn history_carries_the_call_a_refusal_refused() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "hr-session", "l", "test", &plain_note("hr-rule")).unwrap();
    let body = r#"{"at":"2026-10-01T00:00:00Z","target":"git push --force-with-lease origin main","tool_use_id":"toolu_1"}"#;
    store.append_event("other", "other", "hook", EventKind::GateRefused, "hr-rule", None, body).unwrap();
    store.append_event("other", "other", "hook", EventKind::GateRefused, "hr-rule", None, "not json").unwrap();
    let steps = history(&store, "hr-rule").unwrap();
    assert_eq!(steps[0].refused_call, None, "a write refused nothing");
    assert_eq!(steps[1].refused_call.as_deref(), Some("git push --force-with-lease origin main"));
    assert_eq!(steps[2].refused_call, None, "a body that is not readable names no call");
}
