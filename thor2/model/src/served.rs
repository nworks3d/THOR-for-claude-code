//! The shape of an `item_served` event, defined here so a serve path only
//! has to call `EventStore::append_event` with it, never redesign what it
//! carries.
//!
//! Wired by crate `serve` (`serve::deliver::record_delivery`), from the
//! `hook` channel only - the real production delivery boundary; `check`/
//! `why` preview the same block without counting as a firing. This module
//! stays the single definition of the body shape; `serve::serving` is the
//! query side (per-item count and last-fired time) that folds these events
//! back out of the log.
//!
//! It is also the read side `model::store::capacity_for_revise` needs: a
//! recent-servings COUNT, windowed against a real clock. `serve::usefulness`
//! already folds this same event kind, but only as (kind, entity_id) pairs -
//! no timestamp, so no window. Reading `served_at` back out belongs here
//! instead of growing that fold, because `model` may never depend on `serve`
//! (`serve` already depends on `model` - see each crate's own Cargo.toml -
//! so the reverse edge would be a cycle) and this is exactly the file that
//! already owns the body shape being read.

use serde::{Deserialize, Serialize};
use thor_core::event_store::{EventKind, EventStore};

/// The event kind name this body is meant for
/// (`thor_core::event_store::EventKind::ItemServed::as_str()`).
pub const ITEM_SERVED_KIND: &str = "item_served";

/// The body of an `item_served` event. `served_at` alone answers "when was
/// this item last fired": the log's own `entity_id` column already says
/// WHICH item, so it is not repeated here, and "how often" is answered by
/// counting events of this kind for that entity_id - no counter field is
/// needed in the body for that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemServed {
    /// ISO-8601 timestamp of the moment this item was handed to a gate.
    pub served_at: String,
    /// WHERE it fired: the command line as typed (truncated - see
    /// `serve::deliver::TRIGGER_LIMIT`) for a command-triggered serve, the
    /// file path for a file-triggered serve, the literal `"session start"`
    /// for the Always block at `SessionStart`, or `None` for every other
    /// surface (a prompt-triggered serve, or a body this crate did not write
    /// itself). - `#[serde(default)]` so an event written
    /// before this field existed still deserializes, as `None` rather than a
    /// parse failure (see `served_round_trips_without_a_trigger` below).
    ///
    /// Why: `serve::usefulness::judgement_debt_named`
    /// named an item's binding, but never WHERE among the places that
    /// binding reaches it had actually been firing - and an evaluation's own
    /// question is "did it belong where it fired".
    /// acme-shop eval 1 skipped two owed items outright because it could
    /// not see where they fired; eval 2 skipped three more from the same
    /// gap in a different session of the same project.
    #[serde(default)]
    pub trigger: Option<String>,
}

/// How many days back `served_count` looks by default - see its own doc
/// comment, and `model::store::capacity_for_revise`'s, for why a revise that
/// kept its bindings can trust a count over this window as a measurement
/// rather than a prediction.
pub const SERVED_WINDOW_DAYS: i64 = 30;

/// How many `item_served` events `item_id` has on record in the
/// `window_days` days up to and including `now` (an ISO-8601 UTC timestamp,
/// `served_at`'s own shape - e.g. "2026-09-12T00:00:00Z").
///
/// Fails open to 0 on anything that does not parse the way this crate's own
/// writer produces it - a broken log, a hand-edited body, a `now` that is not
/// this exact shape. Safe to fail open here: the only thing this number ever
/// feeds is the WORDING of an advisory note, never a refusal, and 0 is the
/// same answer this note already gives for "never served" - see
/// `serve::usefulness`'s own folds for the identical fail-open reasoning
/// against the same log.
pub fn served_count(store: &EventStore, item_id: &str, now: &str, window_days: i64) -> usize {
    let Some(now_secs) = unix_from_iso8601(now) else { return 0 };
    let threshold = now_secs - window_days * 86_400;
    let Ok(events) = store.get_events_by_entity(item_id) else { return 0 };
    events
        .iter()
        .filter(|e| e.kind == EventKind::ItemServed)
        .filter_map(|e| serde_json::from_str::<ItemServed>(&e.body).ok())
        .filter_map(|body| unix_from_iso8601(&body.served_at))
        .filter(|&secs| secs >= threshold)
        .count()
}

/// The `trigger` of the newest `item_served` event on record for `item_id` -
/// the place an evaluation must judge "did it belong there" against (see
/// `ItemServed::trigger`'s own doc comment for the defect this closes).
/// `None` when the item has never fired, when its newest serving predates
/// this field (an old body still parses, per `#[serde(default)]`, just with
/// `trigger: None`), or when that serving simply carried no trigger of its
/// own (a prompt-triggered serve).
///
/// `get_events_by_entity` returns events oldest first (`seq` ascending - see
/// its own doc comment in `thor_core`), so the newest is the last one that
/// parses as an `ItemServed`, found by walking from the end rather than
/// sorting a whole copy of the list.
///
/// Fails open to `None` on a broken log, the same reasoning `served_count`
/// above already gives: the only thing this ever feeds is the wording of an
/// advisory line, never a refusal.
pub fn last_trigger(store: &EventStore, item_id: &str) -> Option<String> {
    let events = store.get_events_by_entity(item_id).ok()?;
    events
        .iter()
        .rev()
        .filter(|e| e.kind == EventKind::ItemServed)
        .find_map(|e| serde_json::from_str::<ItemServed>(&e.body).ok())
        .and_then(|body| body.trigger)
}

// The one shared parser and clock live in `thor_core::time`; `served_at`
// is written and read in that exact `YYYY-MM-DDTHH:MM:SSZ` shape.
pub(crate) use thor_core::time::unix_from_iso8601;
pub use thor_core::time::now_iso8601;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_iso8601_reads_back_as_now() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let read = unix_from_iso8601(&now_iso8601()).expect("parses");
        assert!((read - now).abs() <= 2, "{read} vs {now}");
    }

    #[test]
    fn item_served_round_trips() {
        let body = ItemServed { served_at: "2026-08-02T12:00:00Z".to_string(), trigger: Some("git push".to_string()) };
        let json = serde_json::to_string(&body).unwrap();
        let back: ItemServed = serde_json::from_str(&json).unwrap();
        assert_eq!(body, back);
    }

    /// Why: a body written before `trigger` existed - no
    /// such key in its JSON at all, not merely a `null` - must still
    /// deserialize, as `None`, rather than fail to parse. Every reader on
    /// this boundary (`served_count`, `last_trigger`) fails open to a
    /// default on a body that does not parse, so a body that FAILS to parse
    /// here would silently read as "never served" instead of "served, no
    /// trigger recorded" - two different facts.
    #[test]
    fn served_round_trips_without_a_trigger() {
        let back: ItemServed = serde_json::from_str(r#"{"served_at":"2026-08-02T12:00:00Z"}"#).unwrap();
        assert_eq!(back, ItemServed { served_at: "2026-08-02T12:00:00Z".to_string(), trigger: None });
    }

    /// Known instants, the same fixture `thor_core::time` formats from.
    #[test]
    fn unix_from_iso8601_matches_known_timestamps() {
        assert_eq!(unix_from_iso8601("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_from_iso8601("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(unix_from_iso8601("2030-01-01T00:00:00Z"), Some(1_893_456_000));
        assert_eq!(unix_from_iso8601("2025-08-02T13:20:00Z"), Some(1_754_140_800));
        assert_eq!(unix_from_iso8601("1974-12-31T00:00:00Z"), Some(157_680_000));
    }

    #[test]
    fn unix_from_iso8601_rejects_a_malformed_stamp() {
        assert_eq!(unix_from_iso8601(""), None);
        assert_eq!(unix_from_iso8601("not-a-date"), None);
        assert_eq!(unix_from_iso8601("2026-13-01T00:00:00Z"), None, "month 13 does not exist");
        assert_eq!(unix_from_iso8601("2026-09-12 00:00:00Z"), None, "a space is not a 'T'");
    }

    fn record_served(store: &mut EventStore, id: &str, served_at: &str) {
        record_served_with_trigger(store, id, served_at, None);
    }

    fn record_served_with_trigger(store: &mut EventStore, id: &str, served_at: &str, trigger: Option<&str>) {
        let body = serde_json::to_string(&ItemServed {
            served_at: served_at.to_string(),
            trigger: trigger.map(str::to_string),
        })
        .unwrap();
        store.append_event("s", "l", "t", EventKind::ItemServed, id, None, &body).unwrap();
    }

    #[test]
    fn served_count_is_zero_for_an_item_never_served() {
        let store = EventStore::in_memory().unwrap();
        assert_eq!(served_count(&store, "never-served", "2026-09-12T00:00:00Z", SERVED_WINDOW_DAYS), 0);
    }

    #[test]
    fn served_count_ignores_a_different_items_servings() {
        let mut store = EventStore::in_memory().unwrap();
        record_served(&mut store, "other", "2026-09-10T00:00:00Z");
        assert_eq!(served_count(&store, "mine", "2026-09-12T00:00:00Z", SERVED_WINDOW_DAYS), 0);
    }

    #[test]
    fn served_count_counts_only_servings_inside_the_window() {
        let mut store = EventStore::in_memory().unwrap();
        let now = "2026-09-12T00:00:00Z";
        record_served(&mut store, "i1", "2026-08-01T00:00:00Z"); // 42 days back: outside
        record_served(&mut store, "i1", "2026-08-20T00:00:00Z"); // 23 days back: inside
        record_served(&mut store, "i1", "2026-09-10T00:00:00Z"); // 2 days back: inside
        assert_eq!(served_count(&store, "i1", now, SERVED_WINDOW_DAYS), 2);
    }

    #[test]
    fn last_trigger_is_none_for_an_item_never_served() {
        let store = EventStore::in_memory().unwrap();
        assert_eq!(last_trigger(&store, "never-served"), None);
    }

    #[test]
    fn last_trigger_reads_the_newest_serving_not_the_first() {
        let mut store = EventStore::in_memory().unwrap();
        record_served_with_trigger(&mut store, "i1", "2026-09-10T00:00:00Z", Some("git push"));
        record_served_with_trigger(&mut store, "i1", "2026-09-11T00:00:00Z", Some("src/main.rs"));
        assert_eq!(last_trigger(&store, "i1").as_deref(), Some("src/main.rs"));
    }

    /// A serving with no trigger of its own (a prompt-triggered serve) is
    /// still the NEWEST one, and must read as `None` rather than falling
    /// back to an older serving's trigger - "no trigger on the newest
    /// firing" and "no newest firing at all" both answer `None`, on purpose,
    /// since the caller (`ops::health::judgement_debt_line`) only ever
    /// prints something when this is `Some`.
    #[test]
    fn last_trigger_is_none_when_the_newest_serving_carried_none() {
        let mut store = EventStore::in_memory().unwrap();
        record_served_with_trigger(&mut store, "i1", "2026-09-10T00:00:00Z", Some("git push"));
        record_served(&mut store, "i1", "2026-09-11T00:00:00Z");
        assert_eq!(last_trigger(&store, "i1"), None);
    }

    /// A body written before `trigger` existed still deserializes (as
    /// `trigger: None`, per `#[serde(default)]`) rather than failing to
    /// parse, so it reads as a real, triggerless serving - not as "skip this
    /// one, it does not exist". A GENUINELY unreadable newest body (missing
    /// even `served_at`, which has no default) is the one shape `last_
    /// trigger` actually walks past, falling through to an older serving
    /// that does parse.
    #[test]
    fn last_trigger_walks_past_a_newest_body_that_fails_to_parse_at_all() {
        let mut store = EventStore::in_memory().unwrap();
        record_served_with_trigger(&mut store, "i1", "2026-09-09T00:00:00Z", Some("git push"));
        store.append_event("s", "l", "t", EventKind::ItemServed, "i1", None, "{}").unwrap();
        assert_eq!(
            last_trigger(&store, "i1").as_deref(),
            Some("git push"),
            "a newest body with no served_at at all fails to parse and must not hide an older, readable trigger"
        );
    }
}
