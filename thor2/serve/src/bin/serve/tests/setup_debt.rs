use super::*;
use model::item::{Binding, Item, Kind};

/// The same shape `ops::install::working_contract` seeds the real note
/// as - not imported from there (`serve` sits under `ops` in the
/// workspace graph, never the other way round), so this is written out
/// by hand, but it has to be the identical text: it is what proves this
/// specific text passes the gate with no literal for ground 11 to catch.
fn setup_note() -> Item {
    Item {
        id: model::store::SETUP_NOTE_ID.to_string(),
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

/// No project on purpose, not just a leftover default: a real first
/// session writes this on a store that has never named one yet, and
/// `model::gate::declare`'s own ground 21 carries an exemption for this
/// exact id so that write still lands - see that ground's doc comment.
/// A `Some("test-project")` here would prove nothing about the defect
/// this fixture exists to close.
fn owner_setup_answers() -> Item {
    Item {
        id: model::store::OWNER_SETUP_ANSWERS_ID.to_string(),
        kind: Kind::Report,
        text: "reply length: short. language: Dutch. lanes: work only.".to_string(),
        bindings: vec![],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

/// Why: until now the only thing asking a first
/// session to walk the owner through setup was the note's own prose.
#[test]
fn the_debt_appears_while_the_note_is_live() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

    let reason = setup_debt(&store).expect("the note is live, so this must hold the turn");
    assert!(reason.contains("First session with a new owner"), "{reason}");
    assert!(reason.contains(model::store::OWNER_SETUP_ANSWERS_ID), "{reason}");
    assert!(reason.contains(model::store::SETUP_NOTE_ID), "{reason}");
    assert!(reason.to_lowercase().contains("does not want"), "{reason}");
}

/// Why: (zero-touch install): the session
/// that holds this debt is the first one AFTER the restart, and it is
/// usually a fresh agent that never read AGENTS.md. A message that only
/// points at a page it cannot open leaves that agent asking the person
/// questions they never signed up for, or stuck. The reminder itself must
/// carry the defaults and say they apply without waiting.
#[test]
fn the_debt_carries_the_defaults_so_a_session_without_the_page_can_finish() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

    let reason = setup_debt(&store).expect("the note is live, so this must hold the turn");
    let lowered = reason.to_lowercase();
    for part in ["defaults", "first-session-questions", "replies", "language", "starting notes", "without waiting", "by number"] {
        assert!(lowered.contains(part), "the setup reminder never mentions '{part}': {reason}");
    }
}

/// Once the answers are on record and the note is retracted through the
/// real gate (`model::store::retract`, refused otherwise - see
/// `model::gate::retract`), this falls silent on its own: it only ever
/// asks whether the note is still live.
#[test]
fn the_debt_is_silent_once_the_note_is_retracted() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
    model::store::declare(&mut store, "s", "l", "a", &owner_setup_answers()).unwrap();
    model::store::retract(&mut store, "s", "l", "a", model::store::SETUP_NOTE_ID, "owner walked through setup", None)
        .expect("the gate must accept this retract once the answers are on record");

    assert!(setup_debt(&store).is_none(), "a retracted note must never hold the turn again");
}

/// An old store, or one where setup was long ago finished and the note
/// was never even seeded into this particular install: nothing to ask.
#[test]
fn a_store_that_never_had_the_note_is_unaffected() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let store = EventStore::new(&db).unwrap();

    assert!(setup_debt(&store).is_none());
}
