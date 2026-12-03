#![cfg(test)]

use super::*;
use model::item::{Binding, Item, Kind};

fn declare(store: &mut EventStore, id: &str, project: Option<&str>) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("something worth knowing about {id}"),
        bindings: vec![Binding::Moment(intent::Action::Commit)],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
}

/// Served under `ASSISTANT_DELIVERY_ACTOR`: `served_since_
/// last_verdict` now counts only that actor's own firings toward the
/// judgement debt (see that constant's own doc comment), so a fixture
/// meant to actually cross the threshold has to serve under it - the
/// literal placeholder "t" this helper used before would now be silently
/// invisible to every count this whole module asserts on.
fn serve_n(store: &mut EventStore, id: &str, times: usize) {
    for i in 0..times {
        crate::deliver::record_delivery(store, &crate::deliver::nth_session("s", i), "s", ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &[id.to_string()]);
    }
}

/// The owner's numbers: ten sessions before a verdict is owed, at least five notes per list.
#[test]
fn the_judgement_numbers_are_the_owners() {
    assert_eq!((JUDGEMENT_DEBT_AFTER, model::store::EVALUATION_JUDGEMENT_LIST_MIN), (10, 5));
}

#[test]
fn an_empty_store_owes_nothing_anywhere() {
    let store = EventStore::in_memory().unwrap();
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (0, 0));
    assert_eq!(judgement_debt_counts(&store, Some("thor")).unwrap(), (0, 0));
}

#[test]
fn firing_under_the_threshold_owes_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "rarely", None);
    serve_n(&mut store, "rarely", JUDGEMENT_DEBT_AFTER - 1);
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (0, 0));
}

#[test]
fn a_global_item_counts_toward_every_project() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "global-owed", None);
    serve_n(&mut store, "global-owed", JUDGEMENT_DEBT_AFTER);
    assert_eq!(judgement_debt_counts(&store, Some("thor")).unwrap(), (1, 1));
    assert_eq!(judgement_debt_counts(&store, Some("acme")).unwrap(), (1, 1));
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (1, 1));
}

#[test]
fn a_project_scoped_item_counts_only_for_its_own_checkout() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "acme-owed", Some("acme"));
    serve_n(&mut store, "acme-owed", JUDGEMENT_DEBT_AFTER);
    assert_eq!(
        judgement_debt_counts(&store, Some("thor")).unwrap(),
        (1, 0),
        "store-wide sees it, a different checkout's project does not"
    );
    assert_eq!(judgement_debt_counts(&store, Some("acme")).unwrap(), (1, 1));
}

#[test]
fn a_retracted_item_never_inflates_either_count() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "gone", None);
    serve_n(&mut store, "gone", JUDGEMENT_DEBT_AFTER);
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (1, 1), "fixture sanity: owed while live");
    model::store::retract(&mut store, "t", "t", "t", "gone", "no longer needed", None).unwrap();
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (0, 0), "a dead item is not a debt");
}

#[test]
fn a_verdict_pays_down_the_store_wide_count() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "settled", None);
    serve_n(&mut store, "settled", JUDGEMENT_DEBT_AFTER);
    assert_eq!(judgement_debt_counts(&store, None).unwrap().0, 1);
    // A verdict from the command line pays nothing...
    crate::mark::record_useful(&mut store, "s", "s", "t", "2026-09-08T00:00:00Z", "settled", None).unwrap();
    assert_eq!(judgement_debt_counts(&store, None).unwrap().0, 1);
    // ... one made through an attested THOR call does.
    let root = tempfile::tempdir().unwrap();
    crate::attest::fixture::attested_mark(&mut store, root.path(), crate::attest::fixture::SESSION, "settled", false, "toolu_S");
    assert_eq!(judgement_debt_counts(&store, None).unwrap().0, 0);
}

// ------------------------------------------------- judgement_debt_named

/// Exactly the items over the threshold that apply to this checkout (its
/// own project, plus global), and nothing under the threshold - sorted by
/// count descending so the busiest debt leads.
#[test]
fn named_list_contains_exactly_the_items_over_threshold_for_this_checkout_sorted_by_count_descending() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "rarely", None);
    serve_n(&mut store, "rarely", JUDGEMENT_DEBT_AFTER - 1);
    declare(&mut store, "quiet-debt", None);
    serve_n(&mut store, "quiet-debt", JUDGEMENT_DEBT_AFTER);
    declare(&mut store, "loud-debt", Some("thor"));
    serve_n(&mut store, "loud-debt", JUDGEMENT_DEBT_AFTER + 5);

    let named = judgement_debt_named(&store, Some("thor")).unwrap();
    let ids: Vec<&str> = named.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["loud-debt", "quiet-debt"], "under-threshold item must be absent: {ids:?}");
    assert_eq!(named[0].count, JUDGEMENT_DEBT_AFTER + 5);
    assert_eq!(named[1].count, JUDGEMENT_DEBT_AFTER);
}

/// The same exclusion `a_project_scoped_item_counts_only_for_its_own_checkout`
/// proves for the count - here proved for the named list: an item owed
/// only to a DIFFERENT project must not be named for this checkout, even
/// though it is still real store-wide debt.
#[test]
fn named_list_excludes_an_item_owed_only_to_another_project() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "acme-owed", Some("acme"));
    serve_n(&mut store, "acme-owed", JUDGEMENT_DEBT_AFTER);

    let for_thor = judgement_debt_named(&store, Some("thor")).unwrap();
    assert!(for_thor.is_empty(), "a different checkout's project must not see it named: {for_thor:?}");

    let for_acme = judgement_debt_named(&store, Some("acme")).unwrap();
    assert_eq!(for_acme.len(), 1);
    assert_eq!(for_acme[0].id, "acme-owed");
}

// ------------------------------------------------- pinned exclusion

fn declare_pinned(store: &mut EventStore, id: &str, project: Option<&str>) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("something worth knowing about {id}"),
        bindings: vec![Binding::Always],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
}

/// Why: An Always-bound item's own verdicts are
/// already inert - `decay::DecayContext::is_stale` never reads them for
/// a pinned item ("an Always-bound item is NEVER stale... it is what
/// Always means") - so asking for one, and spending a whole evaluation
/// judging one, is pure waste. an evaluation was
/// spent judging more than thirty of these for nothing, two of them
/// pinned by the owner on purpose.
#[test]
fn an_always_bound_item_served_past_the_threshold_is_never_owed() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned(&mut store, "pinned-owed", None);
    serve_n(&mut store, "pinned-owed", JUDGEMENT_DEBT_AFTER);
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (0, 0));
}

/// The control: change only the binding, keep everything else about the
/// fixture identical, and the same shape of item becomes owed - proving
/// the exclusion above is about the binding, not some other accident of
/// the fixture.
#[test]
fn the_identical_item_without_always_is_owed() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "not-pinned-owed", None);
    serve_n(&mut store, "not-pinned-owed", JUDGEMENT_DEBT_AFTER);
    assert_eq!(judgement_debt_counts(&store, None).unwrap(), (1, 1));
}

#[test]
fn the_named_list_never_contains_an_always_bound_item() {
    let mut store = EventStore::in_memory().unwrap();
    declare_pinned(&mut store, "pinned-named", None);
    serve_n(&mut store, "pinned-named", JUDGEMENT_DEBT_AFTER + 5);
    declare(&mut store, "trigger-named", None);
    serve_n(&mut store, "trigger-named", JUDGEMENT_DEBT_AFTER);

    let named = judgement_debt_named(&store, None).unwrap();
    let ids: Vec<&str> = named.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["trigger-named"], "an Always-bound item must never be named: {ids:?}");
}

/// The evaluation debt's own "items currently owe a verdict" context
/// count (`bin/serve/eval_ask.rs`'s `evaluation_debt` message) is `judgement_
/// debt_counts`'s `in_project` half - an all-pinned backlog, however
/// large, must still read as zero, the same exclusion `an_always_
/// bound_item_served_past_the_threshold_is_never_owed` above already
/// proves for a single item.
#[test]
fn a_large_all_pinned_backlog_still_reads_as_zero_owed() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..15 {
        let id = format!("pinned-eval-{i}");
        declare_pinned(&mut store, &id, None);
        serve_n(&mut store, &id, JUDGEMENT_DEBT_AFTER);
    }
    let owed_in_project = judgement_debt_counts(&store, None).unwrap().1;
    assert_eq!(owed_in_project, 0, "an all-pinned backlog must never feed the evaluation debt's own context count");
}

// ------------------------------------------------- an unreadable log

/// A store whose event table is gone: every read of the log fails.
fn unreadable() -> EventStore {
    let mut store = EventStore::in_memory().unwrap();
    store.conn_mut().execute_batch("DROP TABLE event").expect("the fixture breaks the log");
    store
}

#[test]
fn every_judgement_debt_read_reports_an_unreadable_log_instead_of_an_empty_answer() {
    let store = unreadable();
    assert!(served_since_last_verdict(&store).is_err());
    assert!(unattested_verdicts(&store).is_err());
    assert!(served_to_other_actors(&store).is_err());
    assert!(judgement_debt_counts(&store, None).is_err());
    assert!(judgement_debt_named(&store, Some("thor")).is_err());
}
