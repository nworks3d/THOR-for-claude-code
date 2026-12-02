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

// ---------------------------------------------------- near-duplicate check
//
// Why: storing a second near-identical copy of a
// fact is not stopped only by a tool description telling the caller
// to search first - a convention, not a mechanism, and one that has been
// observed failing: a caller told a rule already existed stored a second
// copy of it anyway. Each test below is named after the exact failure
// mode it pins shut.

#[test]
fn declare_refuses_an_exact_duplicate_and_names_the_existing_id() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = sample_with("second-item", "the config lives in config/app.toml");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    match err {
        WriteError::Refused(r) => {
            assert!(
                r.problem.contains("first-item") || r.fix.contains("first-item"),
                "the refusal must name the existing item's id, got: {r}"
            );
            assert!(
                r.fix.to_lowercase().contains("revise"),
                "the refusal must say to revise the existing item instead: {r}"
            );
        }
        other => panic!("expected a Refused error for an exact duplicate, got {other:?}"),
    }
}

#[test]
fn a_refused_duplicate_appends_nothing_to_the_log() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();
    let before = store.get_all_events().unwrap().len();

    let second = sample_with("second-item", "the config lives in config/app.toml");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));

    let after = store.get_all_events().unwrap().len();
    assert_eq!(before, after, "a refused near-duplicate must append nothing to the log");
    assert!(
        matches!(show(&store, &second.id), Err(ReadError::NotFound(_))),
        "the refused item must not be readable either - nothing was ever written for it"
    );
}

#[test]
fn a_paraphrase_with_high_word_overlap_is_refused_as_a_near_duplicate() {
    // Not an identical normalised string (the last word differs), but the
    // word-set overlap is well past the threshold - proves the Jaccard
    // path refuses on its own, not just the exact-text-match path.
    let mut store = EventStore::in_memory().unwrap();
    let first =
        sample_with("first-item", "never force-push to the main branch under any circumstance");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second =
        sample_with("second-item", "never force-push to the main branch under any circumstances");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    assert!(
        matches!(err, WriteError::Refused(_)),
        "a high-overlap paraphrase must be refused too, got {err:?}"
    );
}

/// One name apart and bound to another place: another rule, not the same one told twice.
/// The same pair on the same binding is still refused.
#[test]
fn the_same_rule_written_for_another_place_is_accepted() {
    let on = |id: &str, host: &str| {
        let mut item = sample_with(id, &format!("never restart the queue on {host} without draining it first, a restart drops every job that is running"));
        item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: format!("{host}.example.internal") }];
        item
    };
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s1", "l1", "test", &on("drain-api", "api")).unwrap();
    declare(&mut store, "s1", "l1", "test", &on("drain-worker", "worker")).expect("the same rule for another host is another rule");

    let mut same_place = on("drain-api-again", "api");
    same_place.text = same_place.text.replace("api", "api1");
    let err = declare(&mut store, "s1", "l1", "test", &same_place).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)), "one word apart on the SAME binding is still a near-duplicate: {err:?}");
}

#[test]
fn a_genuinely_different_fact_of_the_same_kind_is_accepted() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = sample_with("second-item", "never force-push to the main branch");
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("a genuinely different fact of the same kind must not be refused");
}

/// The defect this guards against, and it is this check working against
/// its own purpose. Two repositories can genuinely need the same rule -
/// the same licence wording, the same release step. Comparing across every
/// project meant the second one could not have it, and the only shape that
/// satisfied both was ONE GLOBAL fact, which then fires in every project on
/// the machine. with a licence rule that was global and
/// therefore fired on a GPLv3 repository claiming it was non-commercial.
#[test]
fn the_same_rule_is_accepted_in_a_different_project() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = sample_with("licence-a", "never call this project free and open-source");
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("licence-b", "never call this project free and open-source");
    second.project = Some("project-b".to_string());
    declare(&mut store, "s1", "l1", "test", &second).expect(
        "the same constraint in a DIFFERENT project is not a second copy - refusing it \
         leaves one global fact as the only option, which is the defect",
    );
}

#[test]
fn the_same_rule_twice_in_one_project_is_still_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = sample_with("licence-a", "never call this project free and open-source");
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("licence-b", "never call this project free and open-source");
    second.project = Some("project-a".to_string());
    assert!(
        matches!(declare(&mut store, "s1", "l1", "test", &second), Err(WriteError::Refused(_))),
        "within ONE project the duplicate check must still bite"
    );
}

/// A global item already fires inside every project, so a scoped copy of
/// it really is a second copy of something already being served there.
/// Skipping this pairing would let the store fill with per-project echoes
/// of one global rule.
#[test]
fn a_scoped_copy_of_a_global_rule_is_still_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut global = sample_with("global-rule", "never call this project free and open-source");
    global.project = None;
    declare(&mut store, "s1", "l1", "test", &global).unwrap();

    let mut scoped = sample_with("scoped-rule", "never call this project free and open-source");
    scoped.project = Some("project-a".to_string());
    assert!(
        matches!(declare(&mut store, "s1", "l1", "test", &scoped), Err(WriteError::Refused(_))),
        "a global rule already fires here, so a scoped copy is a second copy"
    );
}

#[test]
fn the_same_text_under_a_different_kind_is_accepted() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("second-item", "the config lives in config/app.toml");
    second.kind = Kind::Chunk;
    second.bindings = vec![]; // archive kinds may carry no binding (gate ground 3)
    second.falsifier = None; // only Rule/Orientation require one (gate ground 10)
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("identical text under a DIFFERENT kind must not be refused as a near-duplicate");
}

// --------------------------------------------- GROUND 29: check_opposition
//
// Deliberately DISTINCT text between the two sides of every pair below,
// the same reason the capacity tests further down use `DISTINCT`: the
// near-duplicate check (above) runs BEFORE this ground in `declare`, so a
// near-identical pair would be refused for the wrong reason and quietly
// test nothing about opposition at all.

/// A minimal, otherwise-valid Rule carrying (or not carrying) `check` -
/// built fresh for this section rather than reusing `sample_with`, whose
/// own default text is close enough between any two calls to trip the
/// near-duplicate check first (see this section's own banner comment).
fn opposable(id: &str, text: &str, check: Option<Check>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Costly),
        project: Some("thor2".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("{text} turns out to be false")),
        check,
    }
}

/// THE GROUND ITSELF: `Contains` and `Absent` on the exact same literal,
/// in the exact same file, can never both hold - refused, and the
/// refusal names the rival by id and quotes its own text.
#[test]
fn declare_refuses_a_direct_opposition_and_names_the_rival() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "license-must-not-say-gpl",
        "the license file must never mention GPLv3",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    match err {
        WriteError::Refused(r) => {
            assert!(r.problem.contains("license-says-gpl"), "the refusal must name the rival's id, got: {r}");
            assert!(
                r.problem.contains("the license file must say GPLv3"),
                "the refusal must quote the rival's own text, got: {r}"
            );
            assert!(
                r.fix.to_lowercase().contains("correct one of the two"),
                "the refusal must say to correct one of the two rather than store both, got: {r}"
            );
        }
        other => panic!("expected a Refused error for a direct opposition, got {other:?}"),
    }
    assert!(
        matches!(show(&store, &second.id), Err(ReadError::NotFound(_))),
        "a refused opposition must write nothing"
    );
}

/// The same file, but a DIFFERENT literal: both checks can hold at once
/// (the license file can perfectly well mention GPLv3 and never mention
/// MIT), so this is not an opposition at all and must be stored.
#[test]
fn a_same_file_pair_that_is_not_an_opposition_is_stored() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "license-must-not-say-mit",
        "the license file must never mention the MIT license",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "MIT".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("a same-file pair on different literals is not an opposition and must be stored");
}

/// A note with no check at all can never be in opposition with anything,
/// however loud its text is about the same file a rival's check anchors.
#[test]
fn a_note_without_a_check_is_unaffected() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    // Severity dropped to `HouseStyle` (never Costly/Irreversible) so
    // this exercises ONLY the fact under test - GROUND 29 - and not
    // GROUND 11's own, unrelated demand that a HEAVY rule with no check
    // carry a reasoned `no-literal` tag instead.
    let mut second =
        opposable("license-note", "the license choice was made deliberately, see the project README", None);
    second.severity = Some(Severity::HouseStyle);
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("an item with no check at all can never be in opposition with anything");
}

/// The exact same literal, opposite polarity - but a DIFFERENT file, so
/// the two are not about the same fact at all and this ground must stay
/// silent.
#[test]
fn the_refusal_does_not_fire_for_a_pair_on_different_files() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "readme-must-not-say-gpl",
        "the README must never mention GPLv3",
        Some(Check::Absent { path: "README.md".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("an opposition on a DIFFERENT file must never be refused");
}

/// PROJECT SCOPING, the same rule `unsettled_neighbours` already
/// established and `find_opposing_check`'s own doc comment explains: a
/// path is only unique WITHIN a project, so an opposition across two
/// DIFFERENT projects' own copies of a same-named file is not a real
/// conflict - each checkout has its own file.
#[test]
fn a_direct_opposition_in_a_different_project_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = opposable(
        "license-must-not-say-gpl",
        "the license file must never mention GPLv3",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    second.project = Some("project-b".to_string());
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("the same path in a DIFFERENT project names a different real file, not an opposition");
}

fn bound_to(id: &str, nth: usize, moment: intent::Action, severity: Option<Severity>) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Moment(moment)];
    item.severity = severity;
    item
}

/// Why: and CONTRACT R1 named it long before anything
/// implemented it: an item every one of whose bindings is already full of
/// heavier rivals is stored, fires nowhere, and nothing says so. Severity
/// is compared before closeness, so no future moment can lift it in - it
/// is not unlucky, it is unreachable.
#[test]
fn an_item_that_can_never_reach_a_block_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let heavy = bound_to(&format!("heavy-{i}"), i, intent::Action::Commit, Some(Severity::Irreversible));
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let light = bound_to("light-one", 8, intent::Action::Commit, Some(Severity::HouseStyle));
    let err = declare(&mut store, "s", "l", "t", &light).expect_err("it can never be shown");
    let msg = format!("{err}");
    assert!(msg.contains("never reach a block"), "the refusal must say why: {msg}");
    assert!(msg.contains("heavy-"), "and name what holds the places: {msg}");
    // The fix text must not float "or raise its severity
    // if that is honestly what it is" as one of the ways out - exactly
    // the compensating knob the evaluation routine forbids (it pushes a
    // heavier warning out to show a lighter one). That INVITATION must
    // be gone; the new text still names the same three words, but only
    // inside a PROHIBITION ("Do not raise its severity"), which is why
    // this checks the old lead-in specifically rather than banning the
    // phrase outright.
    assert!(!msg.contains("or raise its severity"), "must not invite winning the place by raising severity: {msg}");
    assert!(
        msg.contains("Do not raise its severity to win the place"),
        "must say plainly why not, instead: {msg}"
    );
}

/// The other half, and the reason the refusal is narrow: a rival of the
/// SAME weight might still lose to this item on closeness at some future
/// moment. Refusing on that would be refusing on a guess, which is how a
/// gate teaches people to route around it.
#[test]
fn a_full_pool_of_equals_is_a_note_and_never_a_refusal() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS + 2 {
        let peer = bound_to(&format!("peer-{i}"), i, intent::Action::Commit, Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &peer).expect("fixture must store");
    }
    let another = bound_to("another-peer", 8, intent::Action::Commit, Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &another).expect("an equal must still be storable");

    match capacity(&store, &another).unwrap() {
        Capacity::Crowded(note) => assert!(note.contains("same weight or heavier"), "{note}"),
        other => panic!("a full pool of equals must be reported, got {other:?}"),
    }
}

/// A second binding that is free saves the item: it is only dead when
/// EVERY door is shut. Refusing while one is open would delete a fact that
/// works perfectly well somewhere else.
#[test]
fn one_free_binding_is_enough_to_be_storable() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let heavy = bound_to(&format!("h-{i}"), i, intent::Action::Commit, Some(Severity::Irreversible));
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let mut light = bound_to("two-doors", 8, intent::Action::Commit, Some(Severity::HouseStyle));
    light.bindings.push(Binding::Target { kind: TargetKind::Path, value: "src/lonely.rs".to_string() });
    declare(&mut store, "s", "l", "t", &light).expect("the free target binding must save it");
}

/// Why: and it is one this file caused itself. For a
/// few hours a rule here made a Dir-bound rival compete with
/// a Path-bound item, on the belief that a file touch offers the parent
/// directory as a second target. It does not: `ServeInput::add_file` adds
/// one target, a Path, and `normalize::target_matches` refuses a kind
/// mismatch, so that pool is never assembled anywhere. (The false sentence
/// itself is not repeated here; `serve/tests/
/// a_comment_never_claims_what_the_code_does_not_do.rs` fails if it comes
/// back, because copying it from one file to another is how it spread.)
///
/// This count decides a REFUSAL, so an over-count is not an error in the
/// safe direction: it refuses an honest write for rivals it will never
/// meet. Two independent reviews found it the same evening, both by
/// reading `input.rs` rather than the comment that claimed otherwise.
///
/// FOUR RIVALS, NOT SIX. This fixture over-provisions the Dir
/// anchor on purpose, to prove a refusal survives more rivals than the cap
/// needs. Since `full_reliable_anchor` now refuses a FIFTH Dir-bound
/// arrival at the very same anchor too - the same "no crowding" rule this
/// test is not about - the fixture can no longer be built past the cap
/// through the front door, so it stops at exactly `MAX_ITEMS`, which is
/// still every bit as full.
#[test]
fn a_directory_bound_rival_now_shares_the_pool_of_a_file_inside_it() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let mut heavy = sample_with(&format!("dir-{i}"), DISTINCT[i % DISTINCT.len()]);
        heavy.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];
        heavy.severity = Some(Severity::Irreversible);
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let mut light = sample_with("newcomer", "a webhook retry backs off before it gives up entirely");
    light.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/deep/mod.rs".to_string() }];
    light.severity = Some(Severity::HouseStyle);

    // BEFORE this write went through, because a directory
    // anchor could not reach a file inside it at all - which also meant
    // those four rules were silent at every file they were written for.
    // Now they do reach it, so they are real rivals and the count says
    // so. The refusal names them, and a heavier or more precise binding
    // is the way past it.
    let refused = declare(&mut store, "s", "l", "t", &light)
        .expect_err("four heavier rivals at a place with four seats is exactly what crowding means");
    let said = format!("{refused:?}");
    assert!(said.contains("src/deep/mod.rs"), "the place it could not get into: {said}");
    assert!(said.contains("dir-0"), "and who is holding it: {said}");
}

/// A note, never a refusal: a directory anchor is a legitimate thing to
/// write. But its breadth has to be SAID, because a rule about a whole
/// tree reads like a rule about the file you are touching, and is served
/// after one.
///
/// `Capacity::Broad`, not `Capacity::Crowded`, - see
/// `Capacity::Broad`'s own doc comment for the measured case a shared
/// shape with `Crowded` caused: `crowding_debt` (`bin/serve.rs`) read
/// this exact note as a rival pool being full and nagged the writer to
/// fold, re-anchor, or tag the item crowded-on-purpose, for a place that
/// was never actually full.
#[test]
fn a_directory_only_item_is_told_how_broadly_it_reaches() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample_with("dir-only", "a webhook retry backs off before it gives up entirely");
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];

    match capacity(&store, &item).unwrap() {
        Capacity::Broad(note) => {
            assert!(note.contains("DIRECTORY"), "{note}");
            assert!(note.contains("every file inside that directory"), "how far it reaches: {note}");
            assert!(note.contains("read AFTER"), "and where that puts it in the order: {note}");
        }
        other => panic!("a directory-only item must be warned about, with Broad specifically, got {other:?}"),
    }
    declare(&mut store, "s", "l", "t", &item).expect("a note never refuses the write");

    // A Path binding beside it takes the note away, because then the item
    // really is reachable at a file touch.
    let mut reachable = sample_with("dir-plus-path", "the estimator rounds a quote up to whole cents");
    reachable.bindings = vec![
        Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() },
        Binding::Target { kind: TargetKind::Path, value: "src/deep/mod.rs".to_string() },
    ];
    assert!(
        matches!(capacity(&store, &reachable).unwrap(), Capacity::Fine),
        "a path binding beside the directory makes it reachable"
    );
}

/// A pinned item is never in a pool: session start serves every pin in
/// full and caps nothing, so a pin cannot take another pin's place.
/// Counting them would refuse writes for crowding that does not exist.
#[test]
fn a_pinned_item_is_never_refused_for_crowding() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS + 3 {
        let mut pin = sample_with(&format!("pin-{i}"), DISTINCT[i % DISTINCT.len()]);
        pin.bindings = vec![Binding::Always];
        pin.severity = Some(Severity::Irreversible);
        declare(&mut store, "s", "l", "t", &pin).expect("fixture must store");
    }
    let mut another = sample_with("pin-more", "a webhook retry backs off before it gives up entirely");
    another.bindings = vec![Binding::Always];
    another.severity = Some(Severity::HouseStyle);
    declare(&mut store, "s", "l", "t", &another).expect("a pin never competes for a place");
}

/// Why: a big hygiene pass left a displaced fact behind
/// because the write gate only ever NOTED a full pool of equals, never
/// refused it - an agent could ignore the note and move on. A Path
/// binding's sitting rivals are countable exactly the way
/// `full_reliable_anchor` requires, so this is now provable, not a guess -
/// see that function's own doc comment for why a Moment binding still
/// only gets the note (`a_full_pool_of_equals_is_a_note_and_never_a_refusal`
/// above proves that half is unchanged).
#[test]
fn a_fifth_equal_weight_fact_on_a_full_path_anchor_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/config.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("newcomer", 8, "src/shared/config.rs", Some(Severity::Costly));
    let err = declare(&mut store, "s", "l", "t", &newcomer).expect_err("the anchor already holds the cap");
    let msg = format!("{err}");
    assert!(msg.contains("src/shared/config.rs"), "names the place: {msg}");
    assert!(msg.contains("sit-0"), "names a sitting fact so the agent can choose: {msg}");
    assert!(msg.contains("fold"), "says how to make room: {msg}");
    assert!(msg.contains("no crowding, no loose ends"), "names the rule by its own words: {msg}");
    // Field test 14 (collect C1): an agent stored the refused fact as an
    // unbound Report instead. A Report never fires, so the refusal says so.
    assert!(msg.contains("A Report never fires"), "warns that a Report is no way out: {msg}");
    // Field test 2: each occupant's severity AND whether it
    // carries a check, so the writer can tell a description from a guard.
    assert!(msg.contains("'sit-0' (costly, no check)"), "severity and check status per occupant: {msg}");
}

/// The other half of the same defect: a HEAVIER newcomer is not a free
/// pass either. Neither the hopeless check (needs rivals STRICTLY
/// heavier) nor the equal-or-heavier note (needs rivals AT LEAST as
/// heavy) ever looks at a rival LIGHTER than the newcomer, so before this
/// fix a heavier arrival on a full anchor of lighter facts sailed through
/// both unmentioned, silently bumping the lightest one.
#[test]
fn a_heavier_fact_on_a_full_path_anchor_is_also_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("light-{i}"), i, "src/shared/legacy.rs", Some(Severity::HouseStyle));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("heavy-newcomer", 8, "src/shared/legacy.rs", Some(Severity::Irreversible));
    let err = declare(&mut store, "s", "l", "t", &newcomer)
        .expect_err("a heavier arrival must not silently displace a lighter sitting fact");
    assert!(format!("{err}").contains("light-0"), "{err}");
}

/// A place under the cap is exactly as free as it looks - three sitting
/// facts leave a fourth seat open, no fold or archive required.
#[test]
fn a_path_anchor_with_room_accepts_one_more() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS - 1 {
        let sitting = path_bound(&format!("room-{i}"), i, "src/shared/roomy.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("fits", 8, "src/shared/roomy.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &newcomer).expect("three sitting facts leave a fourth seat open");
}

/// The scope is "Path, Dir or Command", not "Path alone" - a Command
/// anchor at capacity is counted and refused the same way.
#[test]
fn a_command_anchor_at_capacity_is_also_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let mut sitting = sample_with(&format!("cmd-{i}"), DISTINCT[i % DISTINCT.len()]);
        sitting.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: "terraform apply".to_string() }];
        // Heavy and anchored to a command, so ground 11 (continued) asks
        // its own sharper question here - this fixture is about a FULL
        // anchor, not about teeth, and answers it so the two grounds stay
        // testable apart.
        sitting.tags.push(format!(
            "{}this fixture fills an anchor where 'the same text' is also legitimate",
            crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
        ));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let mut newcomer = sample_with("cmd-newcomer", "a webhook retry backs off before it gives up entirely");
    newcomer.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "terraform apply".to_string() }];
    newcomer.tags.push(format!(
        "{}this fixture fills an anchor where 'the same text' is also legitimate",
        crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
    ));
    declare(&mut store, "s", "l", "t", &newcomer).expect_err("a full Command anchor refuses too");
}

/// Clearing room first, then writing, is exactly the order the refusal's
/// own fix text asks for - retracting one sitting fact is enough on its
/// own for the write that was refused a moment ago to go through
/// untouched.
#[test]
fn retracting_a_sitting_fact_clears_room_for_the_next_write() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/queue.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("newcomer", 8, "src/shared/queue.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &newcomer).expect_err("fixture sanity: the anchor starts full");

    retract(&mut store, "s", "l", "t", "sit-0", "folded into 'sit-1'", None).unwrap();
    declare(&mut store, "s", "l", "t", &newcomer).expect("one retraction is enough room");
}

/// The fold order the refusal itself recommends - revise the survivor to
/// carry the point BEFORE retracting the one it absorbs - must not be
/// refused for standing exactly where it already stood: `full_reliable_
/// anchor` only judges a binding new to this write, never one the item
/// already carried, so the survivor can be revised while the anchor is
/// still at capacity.
#[test]
fn revising_a_sitting_fact_in_place_on_a_full_anchor_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/worker.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let existing = show(&store, "sit-0").unwrap();
    let mut folded = existing.clone();
    folded.text = format!("{} - and also covers the point sit-1 made", existing.text);
    revise(&mut store, "s", "l", "t", &existing, &folded)
        .expect("revising a sitting fact in place must not be refused for a crowd it did not add to");
}

/// A revise that ADDS a Path/Dir/Command binding the item did not already
/// carry is a genuinely new arrival at that anchor, and `revise` judges it
/// exactly like `declare` would.
#[test]
fn revise_adding_a_new_binding_onto_a_full_anchor_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/gateway.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let elsewhere = path_bound("elsewhere", 8, "src/shared/other.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &elsewhere).expect("fixture must store");

    let existing = show(&store, "elsewhere").unwrap();
    let mut widened = existing.clone();
    widened.bindings.push(Binding::Target { kind: TargetKind::Path, value: "src/shared/gateway.rs".to_string() });
    revise(&mut store, "s", "l", "t", &existing, &widened)
        .expect_err("adding a binding to a full anchor is a new arrival there, judged as one");
}

fn command_bound(id: &str, nth: usize, command: &str) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: command.to_string() }];
    item
}

/// Why: a full command anchor
/// (`node tools/push.mjs`, four facts) was dodged by binding the new rule
/// to the narrower `node tools/push.mjs 10.0.0.5`. The gate counted
/// rivals as path strings, so the broad anchor was no rival; at runtime
/// (`shell::reaches_any`) the broad anchor reaches every call the narrow
/// one is meant for, so the new rule was crowded out the moment it landed.
#[test]
fn a_narrower_command_anchor_under_a_full_broader_one_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let narrow = command_bound("narrow", 8, "node tools/push.mjs 10.0.0.5");
    let err = declare(&mut store, "s", "l", "t", &narrow).expect_err("the broad anchor reaches every call the narrow one does");
    let msg = format!("{err}");
    assert!(msg.contains("sit-0"), "the refusal must name the occupants: {msg}");
    assert!(msg.contains("fold, move or archive"), "and the three exits: {msg}");
}

/// The other direction of the same runtime relation: a new BROAD anchor
/// fires on the calls four existing narrower rules fire on.
#[test]
fn a_broader_command_anchor_over_four_narrower_ones_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs 10.0.0.5");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let broad = command_bound("broad", 8, "node tools/push.mjs");
    declare(&mut store, "s", "l", "t", &broad).expect_err("the narrow anchors fire on calls the broad one fires on");
}

/// Narrower anchors only crowd a broad one when a single call reaches them
/// all: four DIFFERENT `node tools/push.mjs <host>` anchors never fire on
/// the same call, so a broad `node tools/push.mjs` rule is not displaced.
#[test]
fn a_broad_command_anchor_over_unrelated_narrower_ones_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, &format!("node tools/push.mjs host-{i}"));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let broad = command_bound("broad", 8, "node tools/push.mjs");
    declare(&mut store, "s", "l", "t", &broad).expect("no single call reaches all four narrower anchors");
}

/// A command that shares only its first word, and is not a word prefix of
/// the other, never fires on the same calls: not a rival.
#[test]
fn a_command_anchor_that_is_not_a_word_prefix_is_not_a_rival() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    for (n, other) in ["node other.mjs", "node tools/push.mjs.bak", "node tools/push", "nodejs tools/push.mjs"].iter().enumerate() {
        let unrelated = command_bound(&format!("unrelated-{n}"), 4 + n, other);
        declare(&mut store, "s", "l", "t", &unrelated)
            .unwrap_or_else(|e| panic!("'{other}' is no word prefix of 'node tools/push.mjs': {e}"));
    }
}

/// An existing crowded item is never demoted or re-checked: revising it in
/// place (same command binding) is judged only for bindings new to the
/// write.
#[test]
fn an_existing_crowded_command_item_is_untouched() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    // Crowded already: stored through a back door, as a pre-fix write.
    let crowded = command_bound("crowded", 8, "node tools/push.mjs 10.0.0.5");
    seed_live(&mut store, &crowded);
    let existing = show(&store, "crowded").unwrap();
    let mut reworded = existing.clone();
    reworded.text = format!("{} - reworded", existing.text);
    revise(&mut store, "s", "l", "t", &existing, &reworded).expect("a binding the item already stood on is never refused");
}
