//! An item written the way the migration wrote items, as a raw event.
//! Every test program that declares this file uses it.
#![allow(dead_code)]

use model::item::Item;
use thor_core::event_store::{EventKind, EventStore};

/// Append `item` as a `FactCreated` event of the `migration` actor, with no write gate in between.
pub fn legacy(store: &mut EventStore, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap();
}
