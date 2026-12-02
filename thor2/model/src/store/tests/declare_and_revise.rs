use super::*;

#[test]
fn carriers_in_words_names_the_count_and_only_the_last_three_past_three() {
    let carrier = |n: usize| Carrier {
        session: format!("s{n}"),
        agent: None,
        filed_at: "2026-09-01T10:00:00Z".to_string(),
        report: format!("eval-{n}"),
    };
    let all: Vec<Carrier> = (1..=127).map(carrier).collect();
    assert_eq!(carriers_in_words(&all[..3]), "session s1 on 2026-09-01, s2 on 2026-09-01, s3 on 2026-09-01");
    let words = carriers_in_words(&all);
    assert_eq!(words, "127 valid evaluation(s), the last 3: session s125 on 2026-09-01, s126 on 2026-09-01, s127 on 2026-09-01");
    assert!(words.len() < 200 && !words.contains("s124"), "{words}");
}

#[test]
fn declare_then_show_round_trips_through_a_real_store() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    let back = show(&store, &item.id).unwrap();
    assert_eq!(item, back);
}

#[test]
fn declare_refuses_and_writes_nothing_on_a_bad_item() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample();
    item.kind = Kind::Rule;
    item.bindings = vec![]; // ground 1: a Rule with no binding
    let err = declare(&mut store, "s1", "l1", "test", &item).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));
    assert!(store.get_all_events().unwrap().is_empty(), "a refused declare must write nothing");
}

/// A remember under the id of a live item would be stored as a second head
/// of it: the item diverges, and every gate a revise passes is sidestepped.
#[test]
fn declare_under_the_id_of_a_live_item_is_refused_and_writes_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    let before = store.get_all_events().unwrap().len();

    let other = sample_with(&item.id, "a completely different statement about the build output folder");
    let err = declare(&mut store, "s1", "l1", "test", &other).unwrap_err();
    match err {
        WriteError::Refused(refusal) => {
            assert!(refusal.problem.contains("already in use"), "{}", refusal.problem);
            assert!(refusal.fix.contains("revise"), "{}", refusal.fix);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(store.get_all_events().unwrap().len(), before, "a refused declare must write nothing");
    assert_eq!(show(&store, &item.id).unwrap(), item, "the live item is untouched and still readable");
}

#[test]
fn declare_under_a_retracted_id_still_works() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    retract(&mut store, "s1", "l1", "test", &item.id, "config/app.toml is gone, the fixture note is obsolete", None).unwrap();
    assert!(matches!(show(&store, &item.id), Err(ReadError::Retracted(_))));

    let again = sample_with(&item.id, "a completely different statement about the build output folder");
    declare(&mut store, "s1", "l1", "test", &again).expect("a retracted id may be stored again");
}

#[test]
fn two_writers_declaring_one_new_id_at_once_give_one_item() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("race.db");
    drop(EventStore::new(&db).unwrap());
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = ["the first statement about the cache folder", "the second statement about the log folder"]
        .into_iter()
        .map(|text| {
            let db = db.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut store = EventStore::new(&db).unwrap();
                let item = sample_with("raced-id", text);
                barrier.wait();
                declare(&mut store, "s1", "l1", "test", &item).is_ok()
            })
        })
        .collect();
    let wins = handles.into_iter().map(|h| h.join().unwrap()).filter(|won| *won).count();
    assert_eq!(wins, 1, "exactly one writer may create the id");
    let store = EventStore::new(&db).unwrap();
    let heads = compute_head_sets(&store.get_events_by_entity("raced-id").unwrap());
    assert_eq!(heads["raced-id"].heads.len(), 1, "one item, not two heads");
    assert!(show(&store, "raced-id").is_ok());
}

#[test]
fn show_reports_not_found_for_an_unknown_id() {
    let store = EventStore::in_memory().unwrap();
    let err = show(&store, "does-not-exist").unwrap_err();
    assert!(matches!(err, ReadError::NotFound(_)));
}

#[test]
fn revise_round_trips_and_keeps_the_hash_chain_valid() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut updated = item.clone();
    updated.bindings.push(Binding::Moment(Action::Configure));
    revise(&mut store, "s1", "l1", "test", &item, &updated).unwrap();

    let back = show(&store, &item.id).unwrap();
    assert_eq!(back, updated);

    let events = store.get_all_events().unwrap();
    assert_eq!(events.len(), 2);
    thor_core::auditor::verify_chain_integrity(&events).expect("hash chain stays intact across a model-level revise");
}

#[test]
fn revise_refuses_and_writes_nothing_when_a_field_is_dropped() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut updated = item.clone();
    updated.tags = vec![]; // ground 9: existing had tags, this drops them

    let err = revise(&mut store, "s1", "l1", "test", &item, &updated).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));
    assert_eq!(store.get_all_events().unwrap().len(), 1, "a refused revise must append nothing");
}

/// Why: without GROUND 28, clearing a
/// real check through `revise` cost nothing but the four bytes `""` on
/// `check_kind` - see `model::gate::weakenings`'s own doc comment.
#[test]
fn revise_because_refuses_a_weakening_with_no_because_and_writes_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = checked_sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut updated = item.clone();
    updated.check = None; // GROUND 28's own shape 1: clearing the check

    // `existing` (the ground-9 baseline) is deliberately blanked here,
    // exactly the way `mcp::revise` blanks it for a real `check_kind ""`
    // call (see `gate::ClearedFields`) - otherwise ground 9 would refuse
    // this same call first, for an unrelated reason, and this test would
    // pass for the wrong one. `before` stays the true, unblanked item:
    // that is the whole point of GROUND 28.
    let existing_baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&item);
    let err =
        revise_because(&mut store, "s1", "l1", "test", &existing_baseline, &updated, &item, None).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));
    assert_eq!(store.get_all_events().unwrap().len(), 1, "a refused weakening must append nothing beyond the declare");
}

#[test]
fn revise_because_accepts_a_weakening_with_a_because_and_the_event_body_carries_it() {
    let mut store = EventStore::in_memory().unwrap();
    let item = checked_sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut updated = item.clone();
    updated.check = None;
    let existing_baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&item);

    let event = revise_because(
        &mut store,
        "s1",
        "l1",
        "test",
        &existing_baseline,
        &updated,
        &item,
        Some("the config file check was replaced by CI"),
    )
    .unwrap();
    assert!(
        event.body.contains("\"because\":\"the config file check was replaced by CI\""),
        "the stored event body must carry the reason verbatim: {}",
        event.body
    );

    let back = show(&store, &item.id).unwrap();
    assert_eq!(back, updated, "the extra `because` key must not disturb the item itself");
}

#[test]
fn history_shows_the_because_line_for_a_weakening_revise_and_none_for_an_ordinary_one() {
    let mut store = EventStore::in_memory().unwrap();
    let item = checked_sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut weakened = item.clone();
    weakened.check = None;
    let existing_baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&item);
    revise_because(&mut store, "s1", "l1", "test", &existing_baseline, &weakened, &item, Some("superseded by CI"))
        .unwrap();

    let mut reworded = weakened.clone();
    reworded.text = "the config lives in config/app.toml, reworded".to_string();
    revise(&mut store, "s1", "l1", "test", &weakened, &reworded).unwrap();

    let log = history(&store, &item.id).unwrap();
    assert_eq!(log.len(), 3, "declare, the weakening revise and the ordinary revise must all be there");
    assert_eq!(log[0].because, None, "a declare carries no because");
    assert_eq!(
        log[1].because,
        Some("superseded by CI".to_string()),
        "history must show why the check was cleared"
    );
    assert_eq!(log[2].because, None, "an ordinary revise with nothing to explain carries none");
}

/// Point 2 of the task's own rule: `because` is accepted and stored if
/// given, never REQUIRED, on a revise `weakenings` finds nothing in.
#[test]
fn revise_because_stores_a_because_even_when_the_revise_is_not_a_weakening() {
    let mut store = EventStore::in_memory().unwrap();
    let item = checked_sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let mut updated = item.clone();
    updated.text = "the config lives in config/app.toml, read once at start".to_string();

    revise_because(&mut store, "s1", "l1", "test", &item, &updated, &item, Some("clarifying when it is read"))
        .unwrap();

    let log = history(&store, &item.id).unwrap();
    assert_eq!(
        log[1].because,
        Some("clarifying when it is read".to_string()),
        "a because given on a non-weakening revise is still stored, never required but never discarded either"
    );
}

/// The defect this guards against: a retracted item that still answers
/// `show` as if it were live. A wrong fact that cannot be taken out is
/// worse than no memory, and one that reads as live after removal is worse
/// still - the caller cannot tell.
#[test]
fn a_retracted_item_stops_answering_show_and_says_why() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    show(&store, &item.id).expect("live before the retraction");

    retract(&mut store, "s1", "l1", "test", &item.id, "config/app.toml moved", None).unwrap();

    match show(&store, &item.id) {
        Err(ReadError::Retracted(why)) => assert!(
            why.contains("config/app.toml moved"),
            "the reason given at retraction must come back out, got {why:?}"
        ),
        other => panic!("a retracted item must report itself retracted, got {other:?}"),
    }
}

/// The defect this guards against: a silent removal. Six weeks on, nobody
/// can tell a deliberate retraction from an accident without a reason.
#[test]
fn a_retraction_with_no_reason_is_refused_and_writes_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let err = retract(&mut store, "s1", "l1", "test", &item.id, "   ", None).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));
    assert_eq!(
        store.get_all_events().unwrap().len(),
        1,
        "a refused retraction must append nothing"
    );
    show(&store, &item.id).expect("and the item must still be live");
}

/// Nothing is deleted: the log keeps every step, retraction included, so
/// the history is still walkable after the item stops being live.
#[test]
fn history_still_walks_an_item_that_was_retracted() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    let mut updated = item.clone();
    updated.text = "the config lives in config/app.toml, and is read once at start".to_string();
    revise(&mut store, "s1", "l1", "test", &item, &updated).unwrap();
    retract(&mut store, "s1", "l1", "test", &item.id, "app.toml was superseded by the new layout", None).unwrap();

    let log = history(&store, &item.id).unwrap();
    assert_eq!(log.len(), 3, "declare, revise and retract must all still be there");
    assert_eq!(log[0].kind, "fact_created");
    assert_eq!(log[2].kind, "fact_retracted");
    assert!(log[0].item.is_some(), "a readable body parses back into an item");
    assert!(log[2].item.is_none(), "a tombstone is not an item, and is not pretended to be one");
    assert!(log[0].seq < log[1].seq && log[1].seq < log[2].seq, "oldest first");
}

#[test]
fn history_of_an_unknown_id_is_empty_not_an_error() {
    let store = EventStore::in_memory().unwrap();
    assert!(history(&store, "never-existed").unwrap().is_empty());
}
