use super::*;

/// THE MEASUREMENT ITSELF: a revise that leaves its bindings untouched,
/// on an item the log shows was actually served at that very binding,
/// gets a measured line instead of a guess - see `capacity_for_revise`'s
/// own doc comment for the day a prediction and a 55-servings measurement
/// disagreed about the same binding.
#[test]
fn capacity_for_revise_reports_a_measured_line_when_served_and_bindings_are_unchanged() {
    let mut store = EventStore::in_memory().unwrap();
    let existing = seeded_crowded_item(&mut store, "src/ops/install.rs");
    seed_served(&mut store, &existing.id, RECENTLY);
    seed_served(&mut store, &existing.id, RECENTLY);

    let mut updated = existing.clone();
    updated.falsifier = Some("a different falsifier entirely".to_string());

    match capacity_for_revise(&store, &existing, &updated, NOW).unwrap() {
        Capacity::Crowded(note) => {
            assert!(note.contains("shown 2 time(s)"), "{note}");
            assert!(note.contains("not crowded out"), "{note}");
            assert!(!note.contains("may well never be shown"), "the measured line replaces the guess: {note}");
        }
        other => panic!("expected a measured Crowded note, got {other:?}"),
    }
}

/// FIELD DEFECT 6: THOR's machine pass said a rule standing on
/// dashboard.html "can never reach a block" (6 heavier rivals) while the
/// revise reply said "shown 1028 time(s)... not crowded out" - the log
/// showed 432 servings at that very file. One rule now: an item that keeps
/// every binding it stands on is answered by its servings, for the
/// dead-on-arrival estimate exactly as for the crowded one.
#[test]
fn capacity_for_revise_answers_a_dead_on_arrival_estimate_by_servings() {
    let mut store = EventStore::in_memory().unwrap();
    let path = "server/public/dashboard.html";
    let mine = path_bound("light", 0, path, Some(Severity::HouseStyle));
    seed_live(&mut store, &mine);
    for i in 0..crate::item::MAX_ITEMS + 2 {
        seed_live(&mut store, &path_bound(&format!("heavy-{i}"), i + 1, path, Some(Severity::Irreversible)));
    }
    let mut updated = mine.clone();
    updated.text = format!("{} Reworded.", mine.text);
    assert!(matches!(capacity(&store, &updated).unwrap(), Capacity::DeadOnArrival(_)), "fixture: the estimate says hopeless");
    assert!(
        matches!(capacity_for_revise(&store, &mine, &updated, NOW).unwrap(), Capacity::DeadOnArrival(_)),
        "never served: the estimate stands"
    );
    seed_served(&mut store, &mine.id, RECENTLY);
    match capacity_for_revise(&store, &mine, &updated, NOW).unwrap() {
        Capacity::Crowded(note) => assert!(note.contains("shown 1 time(s)") && note.contains("not crowded out"), "{note}"),
        other => panic!("served at its own binding, so never 'can never reach a block': {other:?}"),
    }
}

/// THE OTHER HALF: no servings on record at all, so there is nothing to
/// measure - the ordinary prediction stands exactly as it did before this
/// fix existed.
#[test]
fn capacity_for_revise_keeps_the_prediction_when_never_served() {
    let mut store = EventStore::in_memory().unwrap();
    let existing = seeded_crowded_item(&mut store, "src/ops/never-served.rs");

    let mut updated = existing.clone();
    updated.falsifier = Some("a different falsifier entirely".to_string());

    match capacity_for_revise(&store, &existing, &updated, NOW).unwrap() {
        Capacity::Crowded(note) => assert!(note.contains("may well never be shown there"), "{note}"),
        other => panic!("expected the ordinary predicted Crowded note, got {other:?}"),
    }
}

/// A revise that also moves the item - even just ADDING a binding, the
/// old ones untouched - is a real unknown again: the service history at
/// the binding that stayed put says nothing about whether the new one
/// will ever be reached, so this keeps the prediction too.
#[test]
fn capacity_for_revise_keeps_the_prediction_when_bindings_changed() {
    let mut store = EventStore::in_memory().unwrap();
    let existing = seeded_crowded_item(&mut store, "src/ops/moved.rs");
    seed_served(&mut store, &existing.id, RECENTLY);

    let mut updated = existing.clone();
    updated.bindings.push(Binding::Target { kind: TargetKind::Path, value: "src/ops/also.rs".to_string() });

    match capacity_for_revise(&store, &existing, &updated, NOW).unwrap() {
        Capacity::Crowded(note) => {
            assert!(note.contains("may well never be shown there"), "a changed binding is a new unknown: {note}")
        }
        other => panic!("expected the ordinary predicted Crowded note, got {other:?}"),
    }
}

/// A brand new `declare` has no `existing` to compare against at all -
/// plain `capacity` (what `declare`'s own response note still reads)
/// never measures, however often the id happens to have fired under some
/// earlier life of the same string.
#[test]
fn plain_capacity_never_measures_even_when_served() {
    let mut store = EventStore::in_memory().unwrap();
    let mine = seeded_crowded_item(&mut store, "src/ops/fresh.rs");
    seed_served(&mut store, &mine.id, RECENTLY);

    match capacity(&store, &mine).unwrap() {
        Capacity::Crowded(note) => assert!(note.contains("may well never be shown there"), "{note}"),
        other => panic!("expected the ordinary predicted Crowded note, got {other:?}"),
    }
}

/// GATE-LEVEL: the same measurement, proved through the real `revise`
/// entry point on a temp store rather than against the decision function
/// in isolation - the write actually lands (bindings unchanged, so
/// `full_reliable_anchor` never sees a new arrival at a full anchor), and
/// the note `with_warnings` would attach is computed the same way
/// production does.
#[test]
fn a_real_revise_that_keeps_its_binding_gets_the_measured_line() {
    let mut store = EventStore::in_memory().unwrap();
    let existing = seeded_crowded_item(&mut store, "src/ops/real-revise.rs");
    for _ in 0..3 {
        seed_served(&mut store, &existing.id, RECENTLY);
    }

    let mut updated = existing.clone();
    updated.falsifier = Some("the install script stops writing this file".to_string());
    revise(&mut store, "s", "l", "t", &existing, &updated).expect("bindings unchanged, must not be refused");

    match capacity_for_revise(&store, &existing, &updated, NOW).unwrap() {
        Capacity::Crowded(note) => {
            assert!(note.contains("shown 3 time(s)"), "{note}");
            assert!(note.contains("not crowded out"), "{note}");
        }
        other => panic!("expected a measured Crowded note after the real revise, got {other:?}"),
    }
}

/// The promise archiving makes: the words survive, the claim to fire does
/// not. If this ever stops holding, archiving has quietly become a
/// retraction with extra steps.
#[test]
fn archiving_keeps_the_words_and_drops_only_the_claim_to_fire() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample_with("measured-thing", "that reranker failed both gates");
    item.project = Some("some-project".to_string());
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    archive(&mut store, "s1", "l1", "test", "measured-thing", "the script it measured is gone", None).unwrap();

    let after = show(&store, "measured-thing").unwrap();
    assert_eq!(after.kind, Kind::Report, "it must stop being a kind that claims to fire");
    assert!(!after.kind.can_fire());
    assert_eq!(after.text, "that reranker failed both gates", "the words must survive untouched");
    assert_eq!(after.project.as_deref(), Some("some-project"), "the scope must survive");
    assert!(after.bindings.is_empty(), "a Report may carry no bindings");
    assert!(
        after.tags.iter().any(|t| t == "archived:the script it measured is gone"),
        "the reason must survive as a tag, or nobody can tell this from an accident: {:?}",
        after.tags
    );
}

/// An archived item stays in the live set. That is the whole difference
/// from retracting: `lookup` must still find it.
#[test]
fn an_archived_item_is_still_live_and_findable() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("measured-thing", "that reranker failed both gates");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    archive(&mut store, "s1", "l1", "test", "measured-thing", "anchor gone", None).unwrap();

    assert!(
        show(&store, "measured-thing").is_ok(),
        "archiving must not remove the item - that is what retract is for"
    );
}

#[test]
fn archiving_refuses_without_a_reason() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("thing", "some fact");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    assert!(matches!(
        archive(&mut store, "s1", "l1", "test", "thing", "   ", None),
        Err(WriteError::Refused(_))
    ));
    assert_eq!(show(&store, "thing").unwrap().kind, Kind::Orientation, "a refused archive changes nothing");
}

/// The defect this guards against: archiving a rule that can prove itself
/// would throw away the only enforcement this memory actually has. A rule
/// with a runnable check is the one kind that can block a wrong write.
#[test]
fn archiving_refuses_a_rule_that_can_still_prove_itself() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample_with("provable", "the config lives in config/app.toml");
    item.check = Some(Check::PathExists { path: "config/app.toml".to_string() });
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let err = archive(&mut store, "s1", "l1", "test", "provable", "anchor gone", None)
        .expect_err("a provable rule must not be archivable in one step");
    assert!(format!("{err:?}").contains("check"), "the refusal must name why: {err:?}");
    assert_eq!(show(&store, "provable").unwrap().kind, Kind::Orientation);
}

/// The other half, and the reason `root` exists at all
/// A check whose own file was deleted protects nothing, so
/// refusing to archive it only kept 67 items alive that fire nowhere. With
/// a root to judge against, a live check still refuses and a dead one gives
/// way.
#[test]
fn archiving_allows_a_check_whose_file_is_gone_but_not_one_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("here.toml"), b"real").unwrap();

    let mut store = EventStore::in_memory().unwrap();
    let mut live = sample_with("still-there", "the config lives in here.toml");
    live.check = Some(Check::PathExists { path: "here.toml".to_string() });
    legacy(&mut store, &live);
    let mut dead = sample_with("file-gone", "the tree this one watched was deleted");
    dead.check = Some(Check::Contains {
        path: "gone/src/lib.rs".to_string(),
        literal: "fn main".to_string(),
    });
    legacy(&mut store, &dead);

    assert!(
        archive(&mut store, "s1", "l1", "test", "still-there", "tidying up", Some(dir.path()))
            .is_err(),
        "a check that can still inspect a real file is live protection"
    );
    archive(&mut store, "s1", "l1", "test", "file-gone", "the tree it watched is gone", Some(dir.path()))
        .expect("a check pointing at nothing cannot block, so it must not block its own archive");
    assert_eq!(show(&store, "file-gone").unwrap().kind, Kind::Report);
}

#[test]
fn archiving_something_already_archived_is_refused_rather_than_repeated() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("thing", "some fact");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    archive(&mut store, "s1", "l1", "test", "thing", "anchor gone", None).unwrap();

    assert!(matches!(
        archive(&mut store, "s1", "l1", "test", "thing", "anchor gone", None),
        Err(WriteError::Refused(_))
    ));
    let after = show(&store, "thing").unwrap();
    assert_eq!(
        after.tags.iter().filter(|t| t.starts_with("archived:")).count(),
        1,
        "a second archive must not stack a second reason tag"
    );
}

/// The defect this guards against, and it is the one that actually
/// happened. Six rules anchored at a gitignored secrets file were swept
/// into the archive as "dead anchors". They were not dead: the anchor was
/// there so they fire the moment anybody touches that file. One of them
/// said so in its own text and the sweep read paths, not sentences.
#[test]
fn archiving_refuses_an_anchor_that_is_absent_on_purpose() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample_with("guards-secrets", "this file is gitignored and must never be committed");
    // Overwrites sample's tags wholesale, so its no-literal answer to
    // ground 11 has to come back too - this fixture is Costly with no
    // check, same as sample itself.
    item.tags = vec![
        DELIBERATE_ANCHOR_TAG.to_string(),
        format!("{}a fixture about app.toml being absent on purpose", crate::store::NO_LITERAL_REASON_PREFIX),
    ];
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let err = archive(&mut store, "s1", "l1", "test", "guards-secrets", "anchor resolves to nothing", None)
        .expect_err("an anchor marked deliberate must survive any sweep");
    assert!(format!("{err:?}").contains("deliberately absent"), "the refusal must say why: {err:?}");
    assert!(show(&store, "guards-secrets").unwrap().kind.can_fire(), "it must still fire");
}

#[test]
fn restoring_brings_back_the_kind_and_the_anchor_and_marks_it_deliberate() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("guards-secrets", "this file is gitignored and must never be committed");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    archive(&mut store, "s1", "l1", "test", "guards-secrets", "swept by mistake", None).unwrap();

    restore_deliberate_anchor(
        &mut store,
        "s1",
        "l1",
        "test",
        "guards-secrets",
        Kind::Rule,
        "firmware/src/secrets.h",
    )
    .unwrap();

    let after = show(&store, "guards-secrets").unwrap();
    assert_eq!(after.kind, Kind::Rule);
    assert_eq!(
        after.bindings,
        vec![Binding::Target { kind: TargetKind::Path, value: "firmware/src/secrets.h".to_string() }]
    );
    assert!(after.tags.iter().any(|t| t == DELIBERATE_ANCHOR_TAG), "it must be marked: {:?}", after.tags);
    assert!(!after.tags.iter().any(|t| t.starts_with("archived:")), "the archive reason must go: {:?}", after.tags);

    // And now it is immune to the same mistake.
    assert!(matches!(
        archive(&mut store, "s1", "l1", "test", "guards-secrets", "anchor resolves to nothing", None),
        Err(WriteError::Refused(_))
    ));
}

#[test]
fn restoring_something_that_was_never_archived_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("thing", "some fact");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();
    assert!(matches!(
        restore_deliberate_anchor(&mut store, "s1", "l1", "test", "thing", Kind::Rule, "a/b.rs"),
        Err(WriteError::Refused(_))
    ));
}

#[test]
fn archiving_refuses_a_reason_that_would_pollute_search() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample_with("thing", "some fact");
    declare(&mut store, "s1", "l1", "test", &item).unwrap();

    let long = "x".repeat(ARCHIVE_REASON_LIMIT + 1);
    assert!(matches!(archive(&mut store, "s1", "l1", "test", "thing", &long, None), Err(WriteError::Refused(_))));
    assert!(matches!(
        archive(&mut store, "s1", "l1", "test", "thing", "two, reasons", None),
        Err(WriteError::Refused(_))
    ));
}

/// Why:
/// one subject lived at three addresses at once, and nothing at write time
/// ever said so. A register is reached ONLY by its key, and `by_key`
/// answers with the first match - so a second register whose key differs
/// by a capital or a hyphen is a whole collection that exists and can
/// never be asked for.
///
/// The text check cannot catch this: two registers about one subject hold
/// completely different rows, which is exactly what the texts below are.
#[test]
fn a_second_register_on_the_same_key_is_refused_however_it_is_spelled() {
    let mut store = EventStore::in_memory().unwrap();

    let mut first = sample_with("reg-boeken", "2026-08-11 Dune\n2026-08-16 Piranesi");
    first.kind = Kind::Lookup;
    first.key = Some("boeken".to_string());
    first.bindings = vec![];
    first.falsifier = None;
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("reg-boeken-2", "2025-01-02 Anna Karenina");
    second.kind = Kind::Lookup;
    second.key = Some("Boeken".to_string());
    second.bindings = vec![];
    second.falsifier = None;

    match declare(&mut store, "s1", "l1", "test", &second) {
        Err(WriteError::Refused(r)) => {
            assert!(r.problem.contains("key"), "the refusal must name the real reason: {}", r.problem);
            assert!(r.problem.contains("reg-boeken"), "and name the item holding it: {}", r.problem);
        }
        other => panic!("a second register on the same key must be refused, got {other:?}"),
    }
}

/// A key that is genuinely different is not a collision. The guard exists
/// to stop a second SPELLING, never a second collection - a monthly log is
/// meant to have one register per month.
#[test]
fn two_registers_with_genuinely_different_keys_both_stand() {
    let mut store = EventStore::in_memory().unwrap();

    let mut july = sample_with("reg-uitgaven-07", "2026-07-04 filament 42 euro");
    july.kind = Kind::Lookup;
    july.key = Some("uitgaven 2026-07".to_string());
    july.bindings = vec![];
    july.falsifier = None;
    declare(&mut store, "s1", "l1", "test", &july).unwrap();

    let mut august = sample_with("reg-uitgaven-08", "2026-08-16 tandarts 85 euro");
    august.kind = Kind::Lookup;
    august.key = Some("uitgaven 2026-08".to_string());
    august.bindings = vec![];
    august.falsifier = None;
    declare(&mut store, "s1", "l1", "test", &august)
        .expect("one register per month is the shape this lane is built on");
}

#[test]
fn revise_is_never_refused_by_the_near_duplicate_check() {
    let mut store = EventStore::in_memory().unwrap();
    let a = sample_with("item-a", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &a).unwrap();

    let b = sample_with("item-b", "never force-push to the main branch");
    declare(&mut store, "s1", "l1", "test", &b).unwrap();

    // Revise b so its text becomes IDENTICAL to a's live text. If revise
    // ran through the same check declare does, this would be refused as
    // a near-duplicate of a - it must not be: a revise corrects an item
    // that is already allowed to exist, and is never blocked by this
    // check.
    let mut updated_b = b.clone();
    updated_b.text = a.text.clone();
    let result = revise(&mut store, "s1", "l1", "test", &b, &updated_b);
    assert!(result.is_ok(), "a revise must never be refused by the near-duplicate check, got {result:?}");

    let back = show(&store, &b.id).unwrap();
    assert_eq!(back.text, a.text, "the revise must have gone through with the now-duplicate text");
}

/// Why: `find_near_duplicate` now reads the
/// `head_state` projection (`live_items_from_projection`) instead of
/// folding the whole log (`live_items_from_fold`) on every `declare`
/// call. This pins that the fast path names exactly the same live
/// candidates the fold would, across the cases that decide liveness: a
/// plain live item, one whose head moved under a revise, a tombstoned
/// one (must be absent from both), and a diverged one (must be absent
/// from both) - so swapping the read strategy could never quietly
/// change which items a new declaration is compared against.
#[test]
fn near_duplicate_projection_path_matches_the_fold_over_a_mixed_store() {
    let mut store = EventStore::in_memory().unwrap();

    // p1: a plain live item.
    let p1 = sample_with("p1", "back up the database nightly");
    declare(&mut store, "s1", "l1", "test", &p1).unwrap();

    // p2: revised - its head must have moved off the original create.
    // revise is never subject to the near-duplicate gate, so the
    // revised text is free to be anything.
    let original = sample_with("p2", "rotate the api keys quarterly");
    declare(&mut store, "s1", "l1", "test", &original).unwrap();
    let mut updated = original.clone();
    updated.text = "do the other thing entirely".to_string();
    revise(&mut store, "s1", "l1", "test", &original, &updated).unwrap();

    // p3: retracted - a tombstone, must be absent from both paths.
    let p3 = sample_with("p3", "run linting before every commit");
    declare(&mut store, "s1", "l1", "test", &p3).unwrap();
    retract(&mut store, "s1", "l1", "test", &p3.id, "app.toml was superseded by the new layout", None).unwrap();

    // p4: diverged (hand-crafted, same shape as
    // `serve::live`'s own equivalence test) - must be absent too.
    store.append_event("s1", "l1", "test", EventKind::FactCreated, "p4", None, "not json").unwrap();
    store
        .append_event("s1", "l1", "test", EventKind::FactRevised, "p4", Some("stale"), "also not json")
        .unwrap();

    assert!(store.heads_projection_current(), "no bypass writes here: projection must be current");

    let fast = live_items_from_projection(&store).unwrap();
    let slow = live_items_from_fold(&store).unwrap();

    let fast_ids: Vec<&str> = fast.iter().map(|(id, _)| id.as_str()).collect();
    let slow_ids: Vec<&str> = slow.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        fast_ids, slow_ids,
        "the projection path must name exactly the same live items as the fold, in the same order"
    );
    assert_eq!(fast_ids, vec!["p1", "p2"], "p3 (retracted) and p4 (diverged) must both be absent");

    let fast_texts: Vec<&str> = fast.iter().map(|(_, item)| item.text.as_str()).collect();
    let slow_texts: Vec<&str> = slow.iter().map(|(_, item)| item.text.as_str()).collect();
    assert_eq!(fast_texts, slow_texts, "both paths must carry the identical body for each id");
    assert_eq!(fast[1].1.text, "do the other thing entirely", "p2 must carry the REVISED body, not the original");
}

// ---------------------------------------------- setup note retract ground

fn owner_setup_answers() -> Item {
    Item {
        id: OWNER_SETUP_ANSWERS_ID.to_string(),
        kind: Kind::Report,
        text: "reply length: short. language: Dutch. lanes: work only. rules: kept as seeded. \
               project scoping: yes, per checkout."
            .to_string(),
        bindings: vec![], // ground 6: archive material may carry none
        severity: None,
        project: Some("test-project".to_string()), // ground 21: archive material needs a scope
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None, // ground 10 does not reach a Report
        check: None,
    }
}

fn setup_note() -> Item {
    Item {
        id: SETUP_NOTE_ID.to_string(),
        kind: Kind::Rule,
        text: "walk the owner through setup once, then retract this note".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec!["working-contract".to_string()],
        expires: None,
        key: None,
        falsifier: Some("this note is still served after the owner already answered".to_string()),
        check: None,
    }
}

/// Why: retracting the seeded note must not cost
/// nothing but the words in the reason field - see `gate::retract`'s own
/// doc comment. Nothing is written when the gate refuses it.
#[test]
fn retracting_the_setup_note_with_no_answers_on_record_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

    let err = retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "done", None).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)), "{err}");
    assert!(show(&store, SETUP_NOTE_ID).is_ok(), "a refused retract must leave the note live");
}

/// Storing the answers first is exactly what the refusal above asks for
/// - once they exist as a live item, the same retract goes through.
#[test]
fn retracting_the_setup_note_once_answers_are_on_record_succeeds() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
    declare(&mut store, "s", "l", "a", &owner_setup_answers()).unwrap();

    retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "owner walked through setup", None).unwrap();
    assert!(matches!(show(&store, SETUP_NOTE_ID).unwrap_err(), ReadError::Retracted(_)));
}

/// A reluctant owner is not trapped: recording "no" is still recording an
/// answer, and this is the same code path either way - `retract` never
/// inspects the CONTENT of `OWNER_SETUP_ANSWERS_ID`, only that it exists.
#[test]
fn a_flat_no_recorded_as_the_answer_still_clears_the_note() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
    let mut declines = owner_setup_answers();
    declines.text = "he does not want any of this - no rules, no lanes, nothing kept".to_string();
    declare(&mut store, "s", "l", "a", &declines).unwrap();

    retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "owner declined setup", None).unwrap();
}

/// THE NARROW SCOPE THIS GROUND MUST KEEP: an ordinary retract, on an
/// ordinary id, must never even notice this ground exists.
#[test]
fn retracting_an_unrelated_id_never_needs_the_answers_item() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s", "l", "a", &item).unwrap();

    retract(&mut store, "s", "l", "a", &item.id, "config/app.toml is no longer true", None).unwrap();
}

/// A store that never had the seeded note at all (an old install, or one
/// that predates this feature) must retract normally - `show` on an
/// unknown id already refuses with `NotFound` before this ground is ever
/// reached, so there is nothing new here to trip over.
#[test]
fn a_store_with_no_seeded_note_is_unaffected() {
    let mut store = EventStore::in_memory().unwrap();
    let err = retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "cleanup", None).unwrap_err();
    assert!(matches!(err, WriteError::Store(_)), "an id that was never declared is NotFound, not Refused: {err}");
}

fn mark_useful(store: &mut EventStore, id: &str) {
    store.append_event("s", "l", "a", EventKind::ItemMarkedUseful, id, None, "{}").unwrap();
}

/// `serve_in` with a place recorded on each serving, so another session's
/// firing can be judged from the list.
fn serve_in_at_a_place(store: &mut EventStore, session: &str, id: &str, n: usize) {
    for i in 0..n {
        let this = if i == 0 { session.to_string() } else { format!("{session}-{i}") };
        let body = r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#;
        store.append_event(&this, session, ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, body).unwrap();
    }
}

#[test]
fn a_write_that_is_not_an_evaluation_report_is_never_touched_by_this_gate() {
    let mut store = EventStore::in_memory().unwrap();
    // Real, outstanding judgement debt for "p" - would refuse an
    // evaluation report, must never so much as be consulted for an
    // ordinary Rule or for a Report that carries no evaluation-report
    // tag at all.
    let heavy = heavy_command_rule("heavy-1", "p");
    declare(&mut store, "s", "l", "a", &heavy).unwrap();
    serve_n(&mut store, "heavy-1", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    declare(&mut store, "s", "l", "a", &heavy_command_rule("heavy-2", "p")).expect("an ordinary Rule must never consult this gate");

    let mut untagged_report = eval_report("plain-report-not-tagged", "p");
    untagged_report.tags = vec![];
    declare(&mut store, "s", "l", "a", &untagged_report)
        .expect("a Report with no evaluation-report tag must never be touched by this gate");
}

/// THE OTHER DOOR. `declare` is not the only way an item could end up
/// carrying `EVALUATION_REPORT_TAG` - a `revise` that adds the tag to
/// an item that did not have it is filing exactly as much as a fresh
/// `declare` is, and must be held to the identical conditions.
#[test]
fn revising_an_ordinary_report_onto_the_evaluation_report_tag_is_also_gated() {
    let mut store = EventStore::in_memory().unwrap();
    // This door carries no filing context at all (`FilingContext`), so
    // a revise that files through it is refused outright.
    let mut plain = eval_report("not-yet-an-eval-report", "z");
    plain.tags = vec!["some-other-tag".to_string()];
    declare(&mut store, "s", "l", "a", &plain).expect("an ordinary, untagged Report may be declared freely");

    let mut now_tagged = plain.clone();
    now_tagged.tags.push(EVALUATION_REPORT_TAG.to_string());
    let err = revise(&mut store, "s", "l", "a", &plain, &now_tagged).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("not coming through a THOR tool call"), "{}", refusal.problem);
    assert_eq!(show(&store, "not-yet-an-eval-report").unwrap().tags, vec!["some-other-tag".to_string()], "nothing written");
}

/// THE CONCESSION THIS MUST NOT COST: a report that has ALREADY been
/// filed (it already carries the tag) must stay freely correctable
/// afterwards - conditions that were only ever about the FILING moment
/// must never re-hold a plain typo fix hostage, the same distinction
/// `declare` draws between "may this be created" and "the finished
/// item's own later life".
#[test]
fn revising_an_already_filed_report_that_keeps_the_tag_is_never_gated() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-4", "y");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-4", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);

    // A filed report exists (bypassing declare's own gate on purpose -
    // this fixture is about proving `revise`'s own SEPARATE gate stays
    // out of the way once the tag is already there, not about how it
    // got there).
    let filed = eval_report("already-filed", "y");
    let body = serde_json::to_string(&filed).unwrap();
    store.append_event("legacy", "already-filed", "migration", EventKind::FactCreated, "already-filed", None, &body).unwrap();

    let mut typo_fixed = filed.clone();
    typo_fixed.text = format!("{} (typo fixed)", filed.text);
    revise(&mut store, "s", "l", "a", &filed, &typo_fixed)
        .expect("a report that already carried the tag must stay correctable regardless of live debt");
}

#[test]
fn evaluation_report_filing_is_refused_while_judgement_debt_is_outstanding() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-1", "p");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-1", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);

    let start = record_start(&mut store, "s", "p");
    let err = file_in(&mut store, &eval_report("eval-p-1", "p"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("owe a judgement"), "{}", refusal.problem);
    assert!(show(&store, "eval-p-1").is_err(), "a refused report must not be live");
}

#[test]
fn evaluation_report_filing_succeeds_once_judgement_debt_is_paid_down() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-2", "p");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-2", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    // Attested: only such a verdict clears anything (D9).
    mark_verified(&mut store, "owed-2", "s", true);

    let start = record_start(&mut store, "s", "p");
    file_in(&mut store, &eval_report("eval-p-2", "p"), &start).expect("debt is settled, filing must succeed");
}

#[test]
fn evaluation_report_filing_is_refused_when_a_fired_heavy_rule_has_neither_a_real_tooth_nor_a_real_reason() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-q-old", "q")).unwrap();
    legacy_thinly_answered(&mut store, "unboxed-heavy", Some("q"));
    serve_n(&mut store, "unboxed-heavy", "hook", 1);

    let err = file_now(&mut store, &eval_report("eval-q-new", "q")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("unboxed-heavy"), "{}", refusal.problem);
    assert!(refusal.problem.contains("no current verdict from THOR's trial"), "{}", refusal.problem);
}

/// C: the refusal must not point at a maintenance pass that
/// labels in bulk as the way out. It must send a fresh agent to the real
/// work instead - THOR's trial, by the retest command that
/// decides the rule - and never to relabelling.
#[test]
fn the_filing_refusal_names_the_real_work_and_never_the_bulk_relabel() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-c-old", "c")).unwrap();
    legacy_thinly_answered(&mut store, "needs-work", Some("c"));
    serve_n(&mut store, "needs-work", "hook", 1);
    let err = file_now(&mut store, &eval_report("eval-c-new", "c")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    let text = format!("{} {}", refusal.problem, refusal.fix);
    assert!(!text.contains("backfill_teeth"), "a bulk relabel is never the way out: {text}");
    assert!(text.contains("retest --id 'needs-work'"), "the command that decides it: {text}");
    assert!(text.contains("mcp__thor__revise with only the rule's id"), "{text}");
    assert!(text.contains("A tag, a reason, an open point, a refusal on record or a probe settles nothing"), "{text}");
}

/// C: the judgement half names the owed items, so a writer
/// does not have to go and find them - and says what a verdict must rest
/// on.
#[test]
fn the_filing_refusal_names_every_item_that_owes_a_judgement() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-a", "o"));
    declare_noted(&mut store, &light_command_rule("owed-b", "o"));
    serve_n(&mut store, "owed-a", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    serve_n(&mut store, "owed-b", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "s", "o");
    let err = file_in(&mut store, &eval_report("eval-o-1", "o"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'owed-a'") && refusal.problem.contains("'owed-b'"), "{}", refusal.problem);
    assert!(refusal.problem.contains("not-judgeable:<id>:<reason>"), "the refusal names the honest skip: {}", refusal.problem);
}

// ------------------------------------------ the scoped, frozen judgement
//
// in a fresh evaluation: eight filing attempts, eight
// refusals, on a list that kept growing (14, 6, 13, 4, 4, 1, 5, 4) - the
// evaluation's own writes fired the remember-bound rules, and parallel
// sessions fired items this session never saw. It ended up stamping sixty
// items useful. These pin the fix (see `evaluation_judgement_owed`).

/// An owed item that fired only in another session of the project is on
/// this evaluation's list and holds its report, with the place and the
/// date of those firings kept beside it; the honest exit is the
/// not-judgeable tag.
#[test]
fn an_item_that_fired_only_in_another_session_of_the_project_is_listed_and_holds_the_report() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("elsewhere", "w"));
    for i in 0..JUDGEMENT_DEBT_AFTER {
        let session = format!("other-{i}");
        let body = r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#;
        store.append_event(&session, &session, ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, "elsewhere", None, body).unwrap();
    }
    let start = record_start(&mut store, "this-session", "w");
    assert_eq!(start.frozen.judgement, ["elsewhere"], "it is on the list although this session never saw it fire");
    let fired = &start.frozen.fired["elsewhere"];
    assert!(fired.elsewhere, "{fired:?}");
    assert_eq!(fired.count, JUDGEMENT_DEBT_AFTER);
    assert_eq!(fired.last_date.as_deref(), Some("2026-11-17"));
    assert_eq!(fired.sessions.len(), fired.triggers.len(), "each place keeps the session it was served in: {fired:?}");
    assert!(fired.sessions.iter().all(|s| s.starts_with("other-")), "{fired:?}");
    assert_eq!(fired.triggers, ["git push origin main"]);

    let err = file_in(&mut store, &eval_report("eval-w-1", "w"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'elsewhere'"), "{}", refusal.problem);

    let mut skipped = eval_report("eval-w-2", "w");
    skipped.tags.push("not-judgeable:elsewhere:the firing context is not enough to judge it".to_string());
    file_in(&mut store, &skipped, &start).expect("a not-judgeable tag with a reason settles it for this filing");
    assert_eq!(judgement_debt_in_project(&store, Some("w")), vec!["elsewhere".to_string()], "it stays owed store-wide");
}

/// An item that fired only in sessions that worked in ANOTHER project is
/// not on this project's list, and holds nothing.
#[test]
fn an_item_that_fired_only_in_another_project_is_not_listed() {
    let mut store = EventStore::in_memory().unwrap();
    let mut global = light_command_rule("everywhere", "w");
    global.project = None;
    declare_noted(&mut store, &global);
    declare_noted(&mut store, &light_command_rule("only-q", "q"));
    serve_in(&mut store, "q-session", "only-q", 1);
    serve_in_at_a_place(&mut store, "q-session", "everywhere", JUDGEMENT_DEBT_AFTER);
    assert_eq!(evaluation_judgement_list(&store, Some("w"), "this-session", i64::MAX), Vec::<String>::new());
    let start = record_start(&mut store, "this-session", "w");
    file_in(&mut store, &eval_report("eval-w-1", "w"), &start).expect("nothing of project w is owed");
    // The same global item, once a session that worked in w was served it too, is.
    declare_noted(&mut store, &light_command_rule("own-w", "w"));
    serve_in(&mut store, "q-session", "own-w", 1);
    assert_eq!(evaluation_judgement_list(&store, Some("w"), "this-session", i64::MAX), ["everywhere"]);
}

/// What this session saw fire comes first, then the most-served; five at
/// most, whichever session fired them.
#[test]
fn the_list_keeps_this_sessions_items_first_and_stops_at_five() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..3 {
        declare_noted(&mut store, &light_command_rule(&format!("mine-{n}"), "pr"));
        serve_in(&mut store, "s", &format!("mine-{n}"), JUDGEMENT_DEBT_AFTER);
    }
    for n in 0..4 {
        declare_noted(&mut store, &light_command_rule(&format!("theirs-{n}"), "pr"));
        serve_in_at_a_place(&mut store, "t", &format!("theirs-{n}"), JUDGEMENT_DEBT_AFTER + 5 + n);
    }
    let list = evaluation_judgement_list(&store, Some("pr"), "s", i64::MAX);
    assert_eq!(list, ["mine-0", "mine-1", "mine-2", "theirs-3", "theirs-2"], "{list:?}");
    assert_eq!(judgement_debt_in_project(&store, Some("pr")).len(), 7, "the rest stays owed store-wide");
}

/// A fact counts ONCE PER SESSION toward the 40 that make a verdict
/// owed - in the store-wide debt and in an evaluation's frozen list alike.
/// Eighty showings in one session are one session; forty sessions that saw
/// it once each are forty.
#[test]
fn a_fact_counts_once_per_session_toward_the_debt_and_the_frozen_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("one-session", "o"));
    declare_noted(&mut store, &light_command_rule("many-sessions", "o"));
    for _ in 0..JUDGEMENT_DEBT_AFTER * 2 {
        store.append_event("busy", "busy", ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, "one-session", None, "{}").unwrap();
    }
    serve_in(&mut store, "busy", "many-sessions", JUDGEMENT_DEBT_AFTER);
    assert_eq!(served_since_last_verdict_local(&store).get("one-session"), Some(&1));
    assert_eq!(served_since_last_verdict_local(&store).get("many-sessions"), Some(&JUDGEMENT_DEBT_AFTER));
    assert_eq!(judgement_debt_in_project(&store, Some("o")), vec!["many-sessions".to_string()]);
    assert_eq!(evaluation_judgement_list(&store, Some("o"), "busy", i64::MAX), vec!["many-sessions".to_string()]);
}

/// The list is fixed when the evaluation starts: an item pushed over the
/// threshold afterwards - by the evaluation's own writes firing the
/// remember-bound rules, or by anything else - never joins it.
#[test]
fn nothing_that_fires_after_the_evaluation_started_can_add_to_its_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-before", "f"));
    declare_noted(&mut store, &light_command_rule("remember-bound", "f"));
    serve_in(&mut store, "eval-session", "owed-before", JUDGEMENT_DEBT_AFTER);
    serve_in(&mut store, "eval-session", "remember-bound", JUDGEMENT_DEBT_AFTER - 1);
    let start = record_start(&mut store, "eval-session", "f");
    // The evaluation's own writes fire it again, well past the threshold.
    serve_in(&mut store, "late-session", "remember-bound", 10);

    let err = file_in(&mut store, &eval_report("eval-f-1", "f"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'owed-before'"), "{}", refusal.problem);
    assert!(!refusal.problem.contains("remember-bound"), "the list cannot grow: {}", refusal.problem);

    mark_useful(&mut store, "owed-before");
    assert!(file_in(&mut store, &eval_report("eval-f-1", "f"), &start).is_err(), "a verdict with no recorded attestation settles nothing");
    mark_verified(&mut store, "owed-before", "eval-session", true);
    file_in(&mut store, &eval_report("eval-f-1", "f"), &start).expect("the fixed list is settled, so the report files");
}

/// "When in doubt, skip" and "the list must be settled" no longer
/// collide: an explicit skip with a reason settles an item for this
/// filing, and the item stays owed store-wide. A skip without a real
/// reason settles nothing.
#[test]
fn a_skip_with_a_reason_settles_an_item_for_this_filing_only() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("unsure", "n"));
    serve_in(&mut store, "eval-session", "unsure", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "eval-session", "n");

    let mut thin = eval_report("eval-n-1", "n");
    thin.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}unsure:no"));
    assert!(file_in(&mut store, &thin, &start).is_err(), "a skip with no real reason settles nothing");

    let mut honest = eval_report("eval-n-1", "n");
    honest.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}unsure:it fired on a grep of a log I never opened"));
    file_in(&mut store, &honest, &start).expect("an honest skip settles it for this filing");
    assert!(judgement_debt_in_project(&store, Some("n")).contains(&"unsure".to_string()), "and it stays owed store-wide");
}

/// R15.1/R15.2 at the store: a write that files an evaluation report
/// with NO filing context - the model CLI, a replica's drain, a one-off
/// binary, the tool server on a side door - is REFUSED, never waived.
/// Without the gate it would be stored, and its receipt would say "no
/// verdict was required here". Nothing is written, through any door.
#[test]
fn filing_without_context_is_refused_not_waived() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-x", "x"));
    serve_n(&mut store, "owed-x", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    let report = eval_report("eval-x-1", "x");
    let before = store.get_next_seq().unwrap();

    let refused = |err: WriteError| {
        let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
        assert!(
            refusal.problem.contains("not coming through a THOR tool call that both Claude Code and THOR's hook saw"),
            "{}",
            refusal.problem
        );
        assert!(refusal.problem.contains("Nothing was written"), "{}", refusal.problem);
        assert!(refusal.fix.contains("File it with the THOR tool itself") && refusal.fix.contains("ToolSearch"), "{}", refusal.fix);
    };
    refused(declare(&mut store, "s", "l", "a", &report).unwrap_err());
    refused(declare_in(&mut store, "s", "l", "a", &report, None).unwrap_err());
    refused(declare_scoped(&mut store, "s", "l", "mcp", &report, None, None).unwrap_err());
    // An open evaluation changes nothing about it: the context is what
    // the write brings, and this one brings none.
    let start = record_start(&mut store, "s", "x");
    refused(declare_scoped(&mut store, "s", "l", "mcp", &report, None, None).unwrap_err());
    // A side door gives no context at all.
    assert_eq!(FilingContext::new(INFLIGHT_SIDE_DOOR, start.clone()), None);
    // The revise doors: tagging an existing report files it.
    let mut plain = report.clone();
    plain.id = "notes-x".to_string();
    plain.tags = vec!["notes".to_string()];
    declare(&mut store, "s", "l", "a", &plain).unwrap();
    let mut tagged = plain.clone();
    tagged.tags.push(EVALUATION_REPORT_TAG.to_string());
    refused(revise(&mut store, "s", "l", "a", &plain, &tagged).unwrap_err());
    refused(revise_because(&mut store, "s", "l", "a", &plain, &tagged, &plain, None).unwrap_err());

    assert!(show(&store, "eval-x-1").is_err(), "nothing stored");
    let written: Vec<String> =
        store.events_since(before - 1).unwrap().into_iter().map(|e| e.entity_id).filter(|id| id.starts_with("eval-")).collect();
    assert!(written.is_empty(), "no event on the report at all: {written:?}");
    // And the one sentence every door prints.
    let sentence = refusal_sentence(&unattested_filing_refusal("no toolUseId in the call's _meta"));
    assert!(
        sentence.starts_with(
            "REFUSED: this evaluation report is not coming through a THOR tool call that both Claude Code and THOR's hook \
             saw (no toolUseId in the call's _meta), so it could never count - the Stop hook only accepts a report whose \
             filing call is in this session's own transcript. Nothing was written. File it with the THOR tool itself, not \
             a script, a second client, the model CLI or an older binary: if mcp__thor__remember is not loaded yet, load \
             it with ToolSearch, query \"select:mcp__thor__remember,mcp__thor__revise,mcp__thor__mark\", then call it with \
             the same arguments."
        ),
        "{sentence}"
    );
}
