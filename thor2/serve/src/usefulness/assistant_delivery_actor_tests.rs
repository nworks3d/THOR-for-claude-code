#![cfg(test)]

use super::*;

/// Why: a program that is not an
/// assistant now drives this memory's moment boundary too, and its own
/// firings are recorded under a DIFFERENT actor - they must never count
/// toward the judgement debt, since no assistant session was ever there
/// to answer "did this belong where it fired" for them. An assistant's
/// own firing (the default actor the hook stamps) must still count.
#[test]
fn a_firing_under_another_actor_never_raises_the_count_while_an_assistant_firing_does() {
    let mut store = EventStore::in_memory().unwrap();
    crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:00Z", &["x1".to_string()]);
    assert_eq!(
        served_since_last_verdict(&store).unwrap().get("x1"),
        None,
        "another actor's firing must not even create an entry"
    );

    crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:01Z", &["x1".to_string()]);
    assert_eq!(served_since_last_verdict(&store).unwrap().get("x1"), Some(&1), "an assistant firing must count");
}

/// A verdict is about the ITEM, not the audience: it must reset the
/// count to zero even when every firing before it came from another
/// actor, and a firing from another actor after the reset must still
/// never raise it again.
#[test]
fn a_verdict_resets_the_count_even_when_the_firings_came_from_another_actor() {
    let mut store = EventStore::in_memory().unwrap();
    let root = tempfile::tempdir().unwrap();
    crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:00Z", &["x1".to_string()]);
    assert_eq!(served_since_last_verdict(&store).unwrap().get("x1"), Some(&1), "fixture sanity: one assistant firing counted");

    crate::attest::fixture::attested_mark(&mut store, root.path(), crate::attest::fixture::SESSION, "x1", false, "toolu_x1");
    assert_eq!(served_since_last_verdict(&store).unwrap().get("x1"), Some(&0), "an attested verdict resets the count");

    crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:02Z", &["x1".to_string()]);
    assert_eq!(
        served_since_last_verdict(&store).unwrap().get("x1"),
        Some(&0),
        "another actor's firing after the reset must still never raise it"
    );
}

/// Per-actor counts, all items folded together, and the assistant's own
/// actor never appears - that traffic belongs to `served_since_last_
/// verdict` alone, never counted twice in two different shapes.
#[test]
fn served_to_other_actors_counts_per_actor_and_excludes_the_assistant() {
    let mut store = EventStore::in_memory().unwrap();
    crate::deliver::record_delivery(
        &mut store, "s", "l", "probe", "2026-09-19T00:00:00Z",
        &["x1".to_string(), "x2".to_string()],
    );
    crate::deliver::record_delivery(&mut store, "s", "l", "probe", "2026-09-19T00:00:01Z", &["x1".to_string()]);
    crate::deliver::record_delivery(&mut store, "s", "l", "other-actor", "2026-09-19T00:00:02Z", &["x1".to_string()]);
    crate::deliver::record_delivery(&mut store, "s", "l", ASSISTANT_DELIVERY_ACTOR, "2026-09-19T00:00:03Z", &["x1".to_string()]);

    let counts = served_to_other_actors(&store).unwrap();
    assert_eq!(counts.get("probe"), Some(&3), "two ids in one call plus one more call = three firings");
    assert_eq!(counts.get("other-actor"), Some(&1));
    assert_eq!(counts.get(ASSISTANT_DELIVERY_ACTOR), None, "the assistant's own actor must never appear here");
    assert_eq!(counts.len(), 2);
}
