use super::*;
use crate::input::ServeInput;
use intent::Action;
use model::item::{Binding, Item, Kind, Severity, TargetKind};

mod ranking;
mod projects;
mod moments;
mod targets;
mod read_only;

fn base(id: &str, kind: Kind) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind,
            text: "do the thing".to_string(),
            bindings: vec![Binding::Moment(Action::Configure)],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        },
    }
}

/// An input that matches `base`'s own default binding
/// (`Moment(Configure)`) - the fixture ranking tests below use to get a
/// guaranteed hit without caring about moment/target mechanics
/// themselves. Named for what it does, not "always": `Binding::Always`
/// itself is never matched by `select` (see `binding_matches`'s own doc
/// comment) and deliberately has no representation here any more.
fn input_matching_base() -> ServeInput {
    ServeInput {
        moments: vec![Action::Configure],
        targets: vec![],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    }
}

// ------------------------------------------------------ starter cap

fn owned_by(id: &str, project: Option<&str>) -> LiveItem {
    let mut c = base(id, Kind::Rule);
    c.item.project = project.map(str::to_string);
    c
}

fn in_project(name: Option<&str>) -> ServeInput {
    ServeInput {
        moments: vec![Action::Configure],
        targets: vec![],
        context: String::new(),
        project: name.map(str::to_string),
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    }
}

impl LiveItem {
    fn clone_for_test(&self) -> LiveItem {
        LiveItem { id: self.id.clone(), item: self.item.clone() }
    }
}

fn fact_at(id: &str, kind: Kind, path: &str, text: &str) -> LiveItem {
    let mut c = base(id, kind);
    c.item.text = text.to_string();
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }];
    c
}

fn running(command: &str) -> ServeInput {
    let mut input = ServeInput::default();
    input.add_command(command);
    input
}

fn ids(hits: Vec<RankedItem>) -> Vec<String> {
    hits.into_iter().map(|h| h.id).collect()
}

fn at_git_tag() -> ServeInput {
    ServeInput {
        moments: vec![Action::Commit],
        targets: vec![(TargetKind::Command, "git tag v2.6.14".to_string())],
        ..ServeInput::default()
    }
}

fn moment_note(id: &str, severity: Option<Severity>) -> LiveItem {
    let mut c = base(id, Kind::Rule);
    c.item.bindings = vec![Binding::Moment(Action::Commit)];
    c.item.severity = severity;
    c
}

fn command_note(id: &str, command: &str, severity: Option<Severity>) -> LiveItem {
    let mut c = base(id, Kind::Rule);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: command.to_string() }];
    c.item.severity = severity;
    c
}

fn ids_at(items: &[LiveItem], input: &ServeInput) -> Vec<String> {
    select(items, input).into_iter().map(|h| h.id).collect()
}
