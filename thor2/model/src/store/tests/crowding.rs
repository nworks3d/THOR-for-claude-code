use super::*;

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

/// The list is a share of what is owed, kept between the minimum and the maximum.
#[test]
fn the_judgement_list_cap_is_a_share_of_the_backlog_between_its_bounds() {
    let share = EVALUATION_JUDGEMENT_BACKLOG_EVALUATIONS;
    assert_eq!(judgement_list_cap(0), EVALUATION_JUDGEMENT_LIST_MIN, "an empty backlog still asks for the minimum");
    assert_eq!(judgement_list_cap(EVALUATION_JUDGEMENT_LIST_MIN * share), EVALUATION_JUDGEMENT_LIST_MIN);
    assert_eq!(judgement_list_cap((EVALUATION_JUDGEMENT_LIST_MIN + 1) * share), EVALUATION_JUDGEMENT_LIST_MIN + 1);
    assert_eq!(judgement_list_cap((EVALUATION_JUDGEMENT_LIST_MAX + 1) * share), EVALUATION_JUDGEMENT_LIST_MAX);
    assert_eq!(judgement_list_cap(usize::MAX / 2), EVALUATION_JUDGEMENT_LIST_MAX);
}

/// A backlog above the minimum lists its share, not the minimum.
#[test]
fn a_larger_backlog_lists_its_share_of_the_most_served() {
    let owed = (EVALUATION_JUDGEMENT_LIST_MIN + 2) * EVALUATION_JUDGEMENT_BACKLOG_EVALUATIONS;
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..owed {
        declare_noted(&mut store, &light_command_rule(&format!("share-{n:02}"), "share"));
        serve_in(&mut store, "s", &format!("share-{n:02}"), JUDGEMENT_DEBT_AFTER + n);
    }
    let list = evaluation_judgement_list(&store, Some("share"), "s", i64::MAX).unwrap();
    assert_eq!(list.len(), EVALUATION_JUDGEMENT_LIST_MIN + 2, "{list:?}");
    assert_eq!(list[0], format!("share-{:02}", owed - 1), "the most served comes first");
}

#[test]
fn a_small_backlog_lists_the_minimum_the_most_served_first() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..8 {
        declare_noted(&mut store, &light_command_rule(&format!("cap-rule-{n}"), "cap"));
        // 10, 11, ... 17 sessions: rule 7 is the most served.
        serve_in(&mut store, "s", &format!("cap-rule-{n}"), JUDGEMENT_DEBT_AFTER + n);
    }
    let list = evaluation_judgement_list(&store, Some("cap"), "s", i64::MAX).unwrap();
    assert_eq!(list.len(), EVALUATION_JUDGEMENT_LIST_MIN, "{list:?}");
    assert_eq!(list, ["cap-rule-7", "cap-rule-6", "cap-rule-5", "cap-rule-4", "cap-rule-3"], "{list:?}");
    assert_eq!(judgement_debt_in_project(&store, Some("cap")).unwrap().len(), 8, "the rest stays owed store-wide");
}

#[test]
fn items_served_in_equally_many_sessions_are_listed_by_id() {
    let mut store = EventStore::in_memory().unwrap();
    for id in ["tie-f", "tie-b", "tie-e", "tie-a", "tie-d", "tie-c", "tie-g"] {
        declare_noted(&mut store, &light_command_rule(id, "tie"));
        serve_in(&mut store, "s", id, JUDGEMENT_DEBT_AFTER);
    }
    let list = evaluation_judgement_list(&store, Some("tie"), "s", i64::MAX).unwrap();
    assert_eq!(list, ["tie-a", "tie-b", "tie-c", "tie-d", "tie-e"], "{list:?}");
}

#[test]
fn one_session_short_of_the_threshold_is_not_on_the_list_and_the_threshold_is() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("short", "t"));
    declare_noted(&mut store, &light_command_rule("enough", "t"));
    serve_in(&mut store, "s", "short", JUDGEMENT_DEBT_AFTER - 1);
    serve_in(&mut store, "s", "enough", JUDGEMENT_DEBT_AFTER);
    assert_eq!(evaluation_judgement_list(&store, Some("t"), "s", i64::MAX).unwrap(), ["enough"]);
}

#[test]
fn a_place_holds_exactly_what_a_block_shows_before_it_is_crowded() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..crate::item::MAX_ITEMS {
        put_note_at(&mut store, &format!("full-{n}"), Some("crowd"), "deploy.sh");
    }
    assert!(outranked_places(&store, "crowd").unwrap().is_empty(), "four facts fill a block exactly");
    put_note_at(&mut store, "full-4", Some("crowd"), "deploy.sh");
    // A global fact counts for every project, so a project's own five and
    // one global are six.
    put_note_at(&mut store, "global-on-it", None, "deploy.sh");
    let places = outranked_places(&store, "crowd").unwrap();
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!((places[0].value.as_str(), places[0].occupants.len()), ("deploy.sh", 6), "{places:?}");
    assert!(places[0].occupants.contains(&"global-on-it".to_string()), "{places:?}");
    // Another project sees only the global one of them.
    assert!(outranked_places(&store, "elsewhere").unwrap().is_empty());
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
            assert!(outranked_places(&store, "crowd").unwrap().is_empty(), "four facts on a host fill a block exactly");
        }
    }
    let places = outranked_places(&store, "crowd").unwrap();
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
    let places = outranked_places(&store, "order").unwrap();
    assert_eq!(places[0].occupants[0], "z-rule", "{places:?}");
}

#[test]
fn a_place_where_nothing_honest_can_give_way_is_never_listed() {
    let mut store = EventStore::in_memory().unwrap();
    // Six heavier refusing rules: every exit would clear a true check.
    for n in 0..6 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("hard"), "release.sh");
    }
    assert!(outranked_places(&store, "hard").unwrap().is_empty());
    // Four of them and two informing notes: removing the notes is honest.
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..4 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("mix"), "release.sh");
    }
    put_note_at(&mut store, "soft-0", Some("mix"), "release.sh");
    put_note_at(&mut store, "soft-1", Some("mix"), "release.sh");
    assert_eq!(outranked_places(&store, "mix").unwrap().len(), 1);
    // Five of them and one note: removing the note still leaves five.
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        put_refusing_at(&mut store, &format!("hard-{n}"), Some("five"), "release.sh");
    }
    put_note_at(&mut store, "soft-0", Some("five"), "release.sh");
    assert!(outranked_places(&store, "five").unwrap().is_empty());
}

#[test]
fn an_evaluation_lists_at_most_three_crowded_places_the_most_crowded_first() {
    let mut store = EventStore::in_memory().unwrap();
    for (file, count) in [("a.sh", 5), ("b.sh", 9), ("c.sh", 6), ("d.sh", 7), ("e.sh", 5)] {
        for n in 0..count {
            put_note_at(&mut store, &format!("{}-{n}", file.trim_end_matches(".sh")), Some("many"), file);
        }
    }
    let places = outranked_places(&store, "many").unwrap();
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
    assert_eq!(evaluation_outranked_owed(&store, &start).unwrap().len(), 1);

    retract(&mut store, "s", "l", "a", "crowd-5", "stale, the deploy moved to CI", None).unwrap();
    assert_eq!(evaluation_outranked_owed(&store, &start).unwrap().len(), 1, "five facts are still more than a block shows");
    retract(&mut store, "s", "l", "a", "crowd-4", "stale, the deploy moved to CI", None).unwrap();
    assert!(evaluation_outranked_owed(&store, &start).unwrap().is_empty(), "four facts fill a block: settled");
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
    let candidates = all_live_items(store).unwrap();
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
    let before = all_live_items(&store).unwrap().len();

    let err = declare(&mut store, "s", "l", "a", &pinned_item("one-too-many", Some("p"), 270)).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("session start block of project 'p'"), "{}", refusal.problem);
    assert!(refusal.problem.contains(&crate::item::STANDING_BLOCK_LIMIT_BYTES.to_string()), "{}", refusal.problem);
    // The order: fold what says the same, unpin or retract what carries nothing, then ask the owner.
    let (fold, down, owner) = (refusal.fix.find("(1) FOLD"), refusal.fix.find("(2) UNPIN OR RETRACT"), refusal.fix.find("(3) If none can go, ASK THE OWNER"));
    assert!(fold.is_some() && down > fold && owner > down, "{}", refusal.fix);
    assert_eq!(all_live_items(&store).unwrap().len(), before, "nothing was stored");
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
    let places = outranked_places(&store, "p").unwrap();
    assert!(places[0].always && places[0].label() == STANDING_PLACE_LABEL, "{places:?}");
    assert_eq!(places[1].value, "deploy.sh", "{places:?}");
    let left_out = places[0].occupants.len();
    assert!(left_out >= 5, "40 pins of 272 bytes leave about 6 out: {left_out}");

    let start = record_start(&mut store, "s", "p");
    assert!(start.frozen.outranked[0].always);
    assert!(evaluation_outranked_owed(&store, &start).unwrap().iter().any(|(label, _)| label == STANDING_PLACE_LABEL));

    // Retract until the block fits: settled.
    for n in 0..40 {
        if !evaluation_outranked_owed(&store, &start).unwrap().iter().any(|(label, _)| label == STANDING_PLACE_LABEL) {
            break;
        }
        retract(&mut store, "s", "l", "a", &format!("pin-{n:03}"), "stale, the deploy moved to CI", None).unwrap();
    }
    assert!(!evaluation_outranked_owed(&store, &start).unwrap().iter().any(|(label, _)| label == STANDING_PLACE_LABEL));
    assert!(standing_bytes(&store, "p") <= crate::item::STANDING_BLOCK_LIMIT_BYTES);
    assert!(outranked_places(&store, "p").unwrap().iter().all(|p| !p.always), "a block that fits is not listed");
    // A place of another project that holds no pins is never listed for it.
    assert!(outranked_places(&store, "elsewhere").unwrap().iter().all(|p| !p.always));
}

#[test]
fn a_move_settles_a_crowded_place_too() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..5 {
        put_note_at(&mut store, &format!("move-{n}"), Some("mv"), "deploy.sh");
    }
    let start = record_start(&mut store, "s", "mv");
    assert_eq!(evaluation_outranked_owed(&store, &start).unwrap().len(), 1);
    let before = at_path("move-4", Some("mv"), "deploy.sh");
    let mut after = before.clone();
    after.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "scripts/ci.sh".to_string() }];
    revise(&mut store, "s", "l", "a", &before, &after).unwrap();
    assert!(evaluation_outranked_owed(&store, &start).unwrap().is_empty());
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
