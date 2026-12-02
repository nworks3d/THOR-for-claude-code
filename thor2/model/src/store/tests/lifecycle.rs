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

/// Why: one subject can live at several addresses at once, and nothing at
/// write time says so. A register is reached ONLY by its key, and `by_key`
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

/// Why: `find_near_duplicate` reads the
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
