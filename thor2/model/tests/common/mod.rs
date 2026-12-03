//! Fixtures the integration tests of the `model` crate share.

use model::item::{Binding, Item, Kind};

/// An item with the fields every test sets and the rest empty: no severity, project, tags,
/// expiry, key or check. A test overrides what it cares about with struct update syntax.
pub fn item(id: &str, kind: Kind, text: &str, bindings: Vec<Binding>, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind,
        text: text.to_string(),
        bindings,
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: None,
    }
}
