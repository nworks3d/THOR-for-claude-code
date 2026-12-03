//! Rule fixtures the integration tests share.
//! Every test program that declares this file uses a part of it.
#![allow(dead_code)]

use model::item::{Check, Item, Kind};

/// A check that forbids each of `literals`.
pub fn forbidden(literals: &[&str]) -> Check {
    Check::Forbidden { literals: literals.iter().map(|l| l.to_string()).collect() }
}

/// A check that requires one of `required` when `when` is in the call.
pub fn requires(when: &str, required: &[&str]) -> Check {
    Check::Requires { when: when.to_string(), required: required.iter().map(|r| r.to_string()).collect(), exempt: Vec::new() }
}

/// A rule with nothing bound, no severity, no project and no check; a test sets what it needs with `..`.
pub fn rule_item(id: &str, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: Vec::new(),
        severity: None,
        project: None,
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some(format!("{id} turns out to be wrong")),
        check: None,
    }
}
