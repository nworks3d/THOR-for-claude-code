use super::*;

// ----------------------------------------- a weighted rule bound to a project only

fn project_binding() -> Binding {
    Binding::Target { kind: TargetKind::Project, value: "test-project".to_string() }
}

/// THE SECOND WAY TO STORE A RULE THAT NEVER FIRES. A project binding
/// reaches a prompt where the owner types the project's name and nothing
/// else: no tool call, no command, no file. A costly or irreversible rule
/// bound only to it looks protective and never reaches the call it guards.
#[test]
fn a_costly_rule_bound_only_to_a_project_is_refused() {
    for severity in [Severity::Costly, Severity::Irreversible] {
        for kind in [Kind::Rule, Kind::Orientation] {
            let mut item = base(kind);
            item.severity = Some(severity);
            item.bindings = vec![project_binding()];
            let refusal = declare(&item).expect_err("a weighted project-only item never reaches a tool call");
            assert!(refusal.problem.contains("project"), "{}", refusal.problem);
            assert!(
                refusal.fix.contains("file") && refusal.fix.contains("command") && refusal.fix.contains("moment"),
                "the refusal names where to bind it instead: {}",
                refusal.fix
            );
        }
    }
}

#[test]
fn a_project_binding_is_fine_when_it_can_be_the_only_one() {
    // Light: house_style or no severity fires only on the typed word, and says so.
    for severity in [None, Some(Severity::HouseStyle)] {
        let mut item = base(Kind::Rule);
        item.severity = severity;
        item.bindings = vec![project_binding()];
        declare(&item).expect("a light project-only note is allowed");
    }
    // Weighted, but with a real way to fire beside the project.
    for beside in [
        Binding::Always,
        Binding::Moment(Action::Push),
        Binding::Target { kind: TargetKind::Path, value: "src/courier.rs".to_string() },
        Binding::Target { kind: TargetKind::Command, value: "cargo".to_string() },
    ] {
        let mut item = base(Kind::Rule);
        item.severity = Some(Severity::Costly);
        item.bindings = vec![project_binding(), beside];
        declare(&item).expect("a weighted item with a real way to fire is allowed");
    }
}

/// Existing items are never demoted: a weighted project-only rule that is
/// already stored stays correctable, and only a binding NEW in this write
/// is judged.
#[test]
fn a_weighted_project_only_rule_already_stored_stays_correctable() {
    let mut existing = base(Kind::Rule);
    existing.severity = Some(Severity::Costly);
    existing.bindings = vec![project_binding()];
    let mut updated = existing.clone();
    updated.text = "do the thing, but now say why".to_string();
    revise(&existing, &updated).expect("an old project-only rule must stay correctable");

    // ... but a rule that fires at a file may not be traded for a project-only one.
    let mut fires = base(Kind::Rule);
    fires.severity = Some(Severity::Costly);
    fires.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/courier.rs".to_string() }];
    let mut narrowed = fires.clone();
    narrowed.bindings = vec![project_binding()];
    revise(&fires, &narrowed).expect_err("a real anchor may not be traded for a project-only one");
}

// --------------------------------------------------------- ground 2

#[test]
fn a_rule_that_expires_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_err());
}

#[test]
fn an_orientation_that_expires_is_refused() {
    let mut item = base(Kind::Orientation);
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_err());
}

#[test]
fn a_lookup_that_expires_is_refused() {
    let mut item = base(Kind::Lookup);
    item.key = Some("ko-fi".to_string());
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_err());
}

#[test]
fn a_report_that_expires_is_accepted() {
    let mut item = base(Kind::Report);
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_ok());
}

#[test]
fn a_chunk_that_expires_is_refused() {
    // A Chunk is archive like a Report, but it does not share a Report's
    // short operational life - it lives until revised, exactly like an
    // Orientation or a Lookup. Only a Report may carry `expires`.
    let mut item = base(Kind::Chunk);
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_err());
}

// --------------------------------------------------------- ground 3

#[test]
fn a_report_bound_to_a_moment_is_refused() {
    let mut item = base(Kind::Report);
    item.bindings = vec![Binding::Moment(Action::Push)];
    assert!(declare(&item).is_err());
}

#[test]
fn a_report_bound_to_a_target_is_refused() {
    let mut item = base(Kind::Report);
    item.text = "see src/main.rs".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/main.rs".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_report_bound_to_always_is_refused() {
    let mut item = base(Kind::Report);
    item.bindings = vec![Binding::Always];
    assert!(declare(&item).is_err());
}

#[test]
fn a_chunk_bound_to_a_moment_is_refused() {
    // A Chunk is archive exactly like a Report, at write time too: this
    // is the write-gate half of the guarantee (`serve::rank::select` is
    // the other, independent half - see
    // `a_chunk_can_never_reach_a_gate_even_bypassing_the_write_gate`).
    let mut item = base(Kind::Chunk);
    item.bindings = vec![Binding::Moment(Action::Push)];
    assert!(declare(&item).is_err());
}

#[test]
fn a_chunk_with_no_binding_is_accepted() {
    // Unlike a Rule (ground 1), a Chunk needs no binding at all - it is
    // never served at a gate, so there is nothing for a binding to do.
    let item = base(Kind::Chunk);
    assert!(declare(&item).is_ok());
}
