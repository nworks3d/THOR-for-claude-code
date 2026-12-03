//! The query side of delivery: fold every `ItemServed` event in the log into, per item id, how
//! many times it fired and when it last fired. This is what
//! makes "declared but never delivered" answerable (see `audit.rs`), and it
//! is a plain fold over already-hashed fields - no sidecar, nothing to fall
//! out of sync with the log it reads.

use model::served::ItemServed;
use std::collections::HashMap;
use thor_core::event_store::{EventKind, EventStore};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServingStats {
    pub times_served: usize,
    /// ISO-8601; comparable lexically because that is also chronological
    /// order for this format.
    pub last_served_at: Option<String>,
}

/// Fold every `ItemServed` event into per-entity counts and last-fired time. Fails open: a
/// broken log yields an empty map, since this backs diagnostic surfaces, not a write path. A
/// caller that must not read "nothing was ever served" off a broken log uses `try_serving_stats`.
pub fn serving_stats(store: &EventStore) -> HashMap<String, ServingStats> {
    try_serving_stats(store).unwrap_or_default()
}

/// `serving_stats`, with a log that cannot be read as an error.
pub fn try_serving_stats(store: &EventStore) -> anyhow::Result<HashMap<String, ServingStats>> {
    let events = store.get_all_events()?;
    let mut out: HashMap<String, ServingStats> = HashMap::new();
    for event in events {
        if event.kind != EventKind::ItemServed {
            continue;
        }
        let served_at: Option<String> =
            serde_json::from_str::<ItemServed>(&event.body).ok().map(|b| b.served_at);
        let entry = out.entry(event.entity_id.clone()).or_default();
        entry.times_served += 1;
        if let Some(at) = served_at {
            if entry.last_served_at.as_deref().is_none_or(|prev| at.as_str() > prev) {
                entry.last_served_at = Some(at);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_multiple_deliveries_of_the_same_item() {
        let mut store = EventStore::in_memory().unwrap();
        for ts in ["2026-08-01T00:00:00Z", "2026-08-02T00:00:00Z"] {
            crate::deliver::record_delivery(&mut store, "s", "l", "serve", ts, &["x1".to_string()]);
        }
        let stats = serving_stats(&store);
        assert_eq!(stats["x1"].times_served, 2);
        assert_eq!(stats["x1"].last_served_at.as_deref(), Some("2026-08-02T00:00:00Z"));
    }

    #[test]
    fn last_served_at_is_the_maximum_not_the_last_written() {
        // Events could in principle be folded out of chronological order
        // (e.g. a replayed/shipped log); "last fired" must mean the maximum
        // timestamp, not "whichever event happened to be seen last".
        let mut store = EventStore::in_memory().unwrap();
        crate::deliver::record_delivery(&mut store, "s", "l", "serve", "2026-08-02T00:00:00Z", &["x1".to_string()]);
        crate::deliver::record_delivery(&mut store, "s", "l", "serve", "2026-08-01T00:00:00Z", &["x1".to_string()]);
        let stats = serving_stats(&store);
        assert_eq!(stats["x1"].last_served_at.as_deref(), Some("2026-08-02T00:00:00Z"));
    }

    /// A served event whose body cannot be read still counts as a firing, but has no time.
    #[test]
    fn a_delivery_with_an_unreadable_body_counts_without_a_time() {
        let mut store = EventStore::in_memory().unwrap();
        crate::deliver::record_delivery(&mut store, "s", "l", "serve", "2026-08-01T00:00:00Z", &["x1".to_string()]);
        store.append_event("s", "l", "serve", EventKind::ItemServed, "x2", None, "not json").unwrap();
        store.append_event("s", "l", "serve", EventKind::ItemServed, "x1", None, "{\"served_at\": 5}").unwrap();
        let stats = serving_stats(&store);
        assert_eq!(stats["x2"], ServingStats { times_served: 1, last_served_at: None });
        assert_eq!(stats["x1"].times_served, 2, "the unreadable one is counted");
        assert_eq!(stats["x1"].last_served_at.as_deref(), Some("2026-08-01T00:00:00Z"), "and never replaces a real time");
        assert_eq!(try_serving_stats(&store).unwrap().len(), 2);
    }

    #[test]
    fn an_item_never_served_has_no_entry() {
        let store = EventStore::in_memory().unwrap();
        assert!(serving_stats(&store).is_empty());
    }
}
