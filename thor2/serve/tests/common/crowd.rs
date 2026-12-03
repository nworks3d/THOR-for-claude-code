//! A crowded pool to write into, shared by the integration tests and the unit
//! tests of the `serve` program (which declare this file with a `#[path]`).
#![allow(dead_code)]

use model::item::{Binding, Item, Kind};
use thor_core::event_store::EventStore;

/// Texts that share no words with each other or with a path, so closeness separates none of
/// the items that carry them.
pub const DISTINCT: [&str; 5] = [
    "a webhook retry backs off before it gives up entirely",
    "the estimator rounds a quote up to whole cents",
    "a spool label carries the batch it came from",
    "the scheduler skips a printer that is on hold",
    "an invoice number never restarts inside a year",
];

/// `MAX_ITEMS` rules of equal weight already claiming one moment (all in `project`), so the
/// next arrival gets the crowding note rather than an outright refusal (a refusal needs
/// HEAVIER rivals - see `model::store::capacity`).
pub fn crowd_a_moment(store: &mut EventStore, project: Option<&str>) {
    for i in 0..model::item::MAX_ITEMS {
        let item = Item {
            id: format!("holder-{i}"),
            kind: Kind::Rule,
            text: DISTINCT[i % DISTINCT.len()].to_string(),
            bindings: vec![Binding::Moment(intent::Action::Deploy)],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("holder {i} turns out not to matter")),
            check: None,
        };
        model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
    }
}

/// A rule for the same moment as [`crowd_a_moment`]'s, which arrives at a full pool.
pub fn crowded_newcomer(id: &str, project: Option<&str>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "a shipment label is printed once and never reprinted silently".to_string(),
        bindings: vec![Binding::Moment(intent::Action::Deploy)],
        severity: None,
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a label is reprinted without anyone noticing".to_string()),
        check: None,
    }
}
