//! The first-session notes a fresh memory holds, declared through the real gate
//! the way the installer declares them.
//! Every test program that declares this file uses a part of it.
#![allow(dead_code)]

use model::item::{Binding, Item, Kind};
use model::store::{ORDER_NOTE_ID, OWNER_SETUP_ANSWERS_ID, SETUP_NOTE_ID};
use thor_core::event_store::EventStore;

/// A note of `kind` with nothing special: served always, one falsifier, no project.
fn fixture_note(id: &str, kind: Kind) -> Item {
    Item {
        id: id.to_string(),
        kind,
        text: "fixture note".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("fixture falsifier".to_string()),
        check: None,
    }
}

/// Declare `item` as the installer's fixture actor. Not "installer": that name
/// is reserved for THOR itself and the store refuses it from anything but the
/// installer's own token.
fn declare_as_installer(store: &mut EventStore, item: &Item) {
    model::store::declare(store, "install", "install", "install-fixture", item).unwrap();
}

/// The live setup note, shaped like the one `ops::install::working_contract`
/// seeds (`serve/tests` has no dependency on `ops`).
pub fn declare_setup_note(store: &mut EventStore) {
    let item = Item {
        text: "walk the owner through setup once, then retract this note".to_string(),
        tags: vec!["working-contract".to_string()],
        falsifier: Some("this note is still served after the owner already answered".to_string()),
        ..fixture_note(SETUP_NOTE_ID, Kind::Rule)
    };
    declare_as_installer(store, &item);
}

/// A memory whose owner answered the welcome: the setup note is retracted, the
/// order-earlier note is live and the setup answers are on record.
pub fn declare_answered_setup(store: &mut EventStore) {
    declare_as_installer(store, &fixture_note(SETUP_NOTE_ID, Kind::Rule));
    declare_as_installer(store, &fixture_note(ORDER_NOTE_ID, Kind::Orientation));
    let answers = Item { bindings: vec![], ..fixture_note(OWNER_SETUP_ANSWERS_ID, Kind::Report) };
    declare_as_installer(store, &answers);
    model::store::retract(store, "s", "l", "fixture", SETUP_NOTE_ID, "answered", None).unwrap();
}
