//! The start note's crowded-place count and `serve why` count one thing: the
//! facts that really compete in the block of a call. A fact bound to a PATH
//! that the command names is in that block too (`ServeInput::add_command`),
//! so both must count it (field 2026-10: the start note listed 5 facts at a
//! place, `serve why` 6).

use model::item::{Binding, Item, Kind, TargetKind};
use serve::input::ServeInput;
use thor_core::event_store::EventStore;

fn note(id: &str, words: &str, binding: Binding) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("{id}: {words}"),
        bindings: vec![binding],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    }
}

#[test]
fn a_path_bound_fact_counts_in_the_crowded_place_and_in_serve_why_alike() {
    let command = "git add docs/board.md";
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..3 {
        let binding = Binding::Target { kind: TargetKind::Command, value: command.to_string() };
        model::store::declare(&mut store, "s", "s", "owner", &note(&format!("on-command-{i}"), ["ribbon cable seating", "bed leveling probe", "firmware flash order"][i], binding)).unwrap();
    }
    for i in 0..3 {
        let binding = Binding::Target { kind: TargetKind::Path, value: "docs/board.md".to_string() };
        model::store::declare(&mut store, "s", "s", "owner", &note(&format!("on-path-{i}"), ["thermistor wiring colours", "stepper driver current", "enclosure fan curve"][i], binding)).unwrap();
    }

    let mut input = ServeInput::default();
    input.add_command(command);
    let served = serve::serve(&store, &input).unwrap();
    let why = served.all.len();

    let places = model::store::outranked_places(&store, "p").unwrap();
    let place = places.iter().find(|p| p.kind == TargetKind::Command).expect("the command place is crowded");
    assert_eq!(why, 6, "serve why counts the path-bound facts too");
    assert_eq!(place.occupants.len(), why, "the start note's place holds the same facts: {:?}", place.occupants);
}

/// A fact bound to a relative path is read against the project's working copy where it is served
/// (`scoped_target_matches`): "README.md" is the file at the root, not also "docs/README.md". The
/// start note's count of a crowded place and doctor's own count read it the same way (they used
/// the plain suffix rule, which also counted the facts of "docs/README.md").
#[test]
fn a_readme_in_two_folders_is_two_places_in_the_count_as_in_serve_why() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("checkout");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    let mut store = EventStore::in_memory().unwrap();
    // The installer's registration of the working copy of project "p".
    let record = Item {
        id: model::store::project_opened_id("p"),
        kind: Kind::Report,
        text: "Project p: a fixture record.".to_string(),
        bindings: Vec::new(),
        severity: None,
        project: Some("p".to_string()),
        tags: vec!["project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&record).unwrap();
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-09-29T00:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(root.to_str().unwrap()).unwrap()
    );
    store.append_event("install", "install", model::store::INSTALLER_ACTOR, thor_core::event_store::EventKind::FactCreated, &record.id, None, &body).unwrap();
    // Seven live facts the gate would have refused one by one are written straight to the log:
    // five on the README at the root, two on the README in docs.
    let words = ["ribbon cable seating", "bed leveling probe", "firmware flash order", "thermistor wiring colours", "stepper driver current", "enclosure fan curve", "hotend fan duct"];
    for (i, word) in words.iter().enumerate() {
        let value = if i < 5 { "README.md" } else { "docs/README.md" };
        let mut item = note(&format!("readme-{i}"), word, Binding::Target { kind: TargetKind::Path, value: value.to_string() });
        item.project = Some("p".to_string());
        let body = model::store::canonical_body(&item).unwrap();
        store.append_event("s", "s", "owner", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body).unwrap();
    }

    let mut input = ServeInput { root: Some(root.clone()), project: Some("p".to_string()), ..Default::default() };
    input.add_file(&root.join("README.md").to_string_lossy());
    let why = serve::serve(&store, &input).unwrap().all.len();
    assert_eq!(why, 5, "touching the README at the root serves the five facts bound to it, not the two of docs");

    let places = model::store::outranked_places(&store, "p").unwrap();
    let place = places.iter().find(|p| p.value == "README.md").expect("the root README is a crowded place");
    assert_eq!(place.occupants.len(), why, "the count of the place is what serve why serves: {:?}", place.occupants);
    assert!(places.iter().all(|p| p.value != "docs/README.md"), "two facts are no crowd: {places:?}");
}
