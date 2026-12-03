//! "May an item owned by project X be served to a session in project Y" is
//! decided in exactly one place: `serve::project::applies_to`. Two tests hold
//! it: the comparison is not written out a second time anywhere in the crate,
//! and the surfaces really apply it - a note owned by another project is not
//! selected for a session in this one, by the moment-of-action ranking or by
//! the session start.
//!
//! Two implementations of one rule may disagree; one implementation and one
//! omission is the same class and harder to see, because the surface that has
//! it looks correct. The property "there is no second way of doing this" is not
//! one an ordinary unit test observes, so the first test reads the source (its
//! comments removed); the second runs the selections themselves.
//!
//! Same instrument, same reason, as `single_project_resolution.rs`,
//! `single_normalization.rs` and `model/tests/single_can_fire_definition.rs`.

#[path = "common/source_walk.rs"]
mod source_walk;
use source_walk::rs_files;
#[path = "common/uncommented.rs"]
mod uncommented;
use uncommented::without_comments;

use intent::Action;
use model::item::{Binding, Item, Kind, Severity};
use serve::input::ServeInput;
use std::path::Path;
use thor_core::event_store::{EventKind, EventStore};

/// The spellings of the project-scope comparison written out by hand, found in
/// `code` (comments removed) with its white space dropped: an `is_none()` test or
/// an `== None` test joined with `||` to an equality, and the `match` form that
/// answers `true` for `None` and compares the owner for `Some`, all within a few
/// characters of the word project or owner.
fn hand_written_scope_comparisons(code: &str) -> Vec<String> {
    let squeezed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut found = Vec::new();
    for opener in [".is_none()||", "==None||", "None=>true,Some("] {
        for (at, _) in squeezed.match_indices(opener) {
            let mut from = at.saturating_sub(40);
            while !squeezed.is_char_boundary(from) {
                from -= 1;
            }
            let window: String = squeezed[from..].chars().take(40 + opener.len() + 80).collect();
            let after_opener = &window[window.find(opener).unwrap() + opener.len()..];
            if after_opener.contains("==") && (window.contains("project") || window.contains("owner")) {
                found.push(window);
            }
        }
    }
    found
}

#[test]
fn the_detector_sees_the_spellings_of_the_comparison() {
    let spellings = [
        "item.project.is_none() || item.project.as_deref() == session_project",
        "project.is_none() ||\n    project == Some(owner)",
        "owner == None || owner == Some(project)",
        "match item_project {\n None => true,\n Some(owner) => session_project == Some(owner),\n}",
    ];
    for spelling in spellings {
        let found = hand_written_scope_comparisons(spelling);
        assert!(!found.is_empty(), "the detector must see this spelling: {spelling}");
    }
    assert!(hand_written_scope_comparisons("let a = project.is_none();").is_empty());
}

/// The comparison itself, spelled out by hand, is what must not reappear.
#[test]
fn the_project_scope_comparison_is_written_out_exactly_once() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = rs_files(&root.join("src"));
    assert!(!files.is_empty(), "expected to find serve's source files");

    let mut offenders = Vec::new();
    for path in files.iter().filter(|p| !p.ends_with("project.rs")) {
        let code = without_comments(&std::fs::read_to_string(path).unwrap());
        for spelling in hand_written_scope_comparisons(&code) {
            offenders.push(format!("{}: {spelling}", path.display()));
        }
    }

    assert!(
        offenders.is_empty(),
        "the project-scope comparison must live only in project::applies_to, found a second hand-written copy at: {offenders:?}"
    );
}

fn note_of(id: &str, project: &str, binding: Binding) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("{id} belongs to project {project}"),
        bindings: vec![binding],
        severity: Some(Severity::HouseStyle),
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture note turns out to matter".to_string()),
        check: None,
    }
}

/// A note owned by `alpha`, bound to the push moment, and one bound to every session: served to
/// a session in `alpha`, and to none in another project or in no project.
#[test]
fn a_note_of_another_project_is_not_selected_for_this_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
    for item in [note_of("alpha-push-note", "alpha", Binding::Moment(Action::Push)), note_of("alpha-standing-note", "alpha", Binding::Always)] {
        let body = model::store::canonical_body(&item).unwrap();
        store.append_event("fixture", &item.id, "fixture", EventKind::FactCreated, &item.id, None, &body).unwrap();
    }
    let candidates = serve::live::live_items(&store).unwrap();

    let ranked_for = |project: Option<&str>| -> Vec<String> {
        let mut input = ServeInput::default();
        input.add_moment(Action::Push);
        input.project = project.map(str::to_string);
        serve::rank::select(&candidates, &input).into_iter().map(|r| r.id).collect()
    };
    let started_in = |project: Option<&str>| -> Vec<String> {
        serve::session_start::select(&serve::live::always_candidates(&store).unwrap(), project).into_iter().map(|r| r.id).collect()
    };

    // The control: the owner's own project is served, so an empty answer below is the scoping's.
    assert_eq!(ranked_for(Some("alpha")), ["alpha-push-note"], "the ranking must serve the note to its own project");
    assert_eq!(started_in(Some("alpha")), ["alpha-standing-note"], "the session start must serve the note to its own project");

    for other in [Some("beta"), None] {
        assert!(ranked_for(other).is_empty(), "the ranking served another project's note to {other:?}");
        assert!(started_in(other).is_empty(), "the session start served another project's note to {other:?}");
    }
}
