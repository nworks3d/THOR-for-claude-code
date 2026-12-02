use super::*;

// -------------------------------------------------------- ground 25
//
// THE SILENCE THIS CLOSES: `intent::from_draft` is the only producer of
// `Action::Answer`/`Action::ClaimDone`, and nothing in `serve` calls it
// outside its own tests (confirmed by reading the whole workspace for
// `from_draft`) - so a Moment binding to either one is schema-valid,
// stores cleanly, and never fires. The owner believes the rule is live;
// it is not.

#[test]
fn declaring_a_new_moment_binding_to_answer_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Moment(intent::Action::Answer)];
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("Answer"), "names the dead moment: {}", err.problem);
    assert!(err.fix.contains("bind it to Always, a command or a file instead"), "{}", err.fix);
}

#[test]
fn declaring_a_new_moment_binding_to_claim_done_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Moment(intent::Action::ClaimDone)];
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("ClaimDone"), "{}", err.problem);
}

/// The sanity check the other two tests need: an ordinary, LIVE moment
/// (produced by `intent::from_command`, a real caller in `serve`) is
/// never touched by this ground.
#[test]
fn a_moment_binding_to_a_live_action_is_unaffected() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Moment(intent::Action::Push)];
    assert!(declare(&item).is_ok());
}

/// THE GRANDFATHER: an item that ALREADY carried a dead-moment binding
/// before this call stays correctable - only a NEWLY added one is
/// refused, the same concession ground 20 already gives an existing
/// symbol-only anchor. Built directly rather than through `declare`
/// (which would refuse creating this shape in the first place): a real
/// store can still hold one from before this ground existed, and
/// `revise` has to let it be fixed for something ELSE without first
/// solving a problem the writer may not even be trying to fix.
#[test]
fn a_dead_moment_binding_already_carried_by_the_existing_item_is_not_refused_on_revise() {
    let mut existing = base(Kind::Rule);
    existing.bindings = vec![Binding::Moment(intent::Action::Answer)];
    let mut updated = existing.clone();
    updated.text = "a slightly corrected version of the same fact".to_string();
    assert!(
        revise(&existing, &updated).is_ok(),
        "correcting something else must not require solving the dead binding first"
    );
}

/// The other half: ADDING a dead-moment binding during a revise (even
/// alongside one that was already there) is refused exactly like a
/// fresh declare - the grandfather covers what was already true of the
/// item, never a fresh mistake introduced by this very call.
#[test]
fn adding_a_dead_moment_binding_during_a_revise_is_still_refused() {
    let existing = base(Kind::Rule);
    let mut updated = existing.clone();
    updated.bindings = vec![Binding::Moment(intent::Action::ClaimDone)];
    let err = revise(&existing, &updated).unwrap_err();
    assert!(err.problem.contains("ClaimDone"), "{}", err.problem);
}

// ------------------------------------------------------ cleared_fields
//
// Why: ground 9 above is
// unconditional by design - and see the six tests just above for each of
// check/tags/falsifier being refused with no exception - but the MCP/CLI
// layer documents an "omit keeps, empty string clears" convention for
// severity/project/expires/key/falsifier/check that ground 9 had no way
// to honour: a deliberate clear and an accidental drop looked identical
// by the time they reached `revise`. `ClearedFields::baseline` closes
// that gap WITHOUT touching `revise` itself - every test above this
// section still exercises the exact same unconditional function, byte
// for byte unchanged. These tests instead prove `baseline` from the
// caller's side: build the comparison item it hands to the untouched
// `revise`, and check both halves of the property - a named clear goes
// through, and an unnamed one is still caught.

#[test]
fn cleared_fields_default_is_a_no_op_baseline() {
    // All-false must return `existing` completely unchanged - the exact
    // same behaviour `revise` already has today for every caller that
    // never heard of `ClearedFields` at all.
    let mut existing = base(Kind::Orientation);
    existing.severity = Some(Severity::Costly);
    existing.project = Some("thor2".to_string());
    existing.key = Some("some-key".to_string());
    existing.check = Some(Check::PathExists { path: "README.md".to_string() });

    assert_eq!(ClearedFields::default().baseline(&existing), existing);
}

#[test]
fn a_severity_named_cleared_lets_revise_accept_dropping_it() {
    let mut existing = base(Kind::Orientation);
    existing.severity = Some(Severity::Costly);

    let mut updated = existing.clone();
    updated.severity = None;

    let cleared = ClearedFields { severity: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

#[test]
fn a_project_named_cleared_lets_revise_accept_dropping_it() {
    let mut existing = base(Kind::Orientation);
    existing.project = Some("thor2".to_string());

    let mut updated = existing.clone();
    updated.project = None;

    let cleared = ClearedFields { project: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

#[test]
fn an_expires_named_cleared_lets_revise_accept_dropping_it() {
    let mut existing = base(Kind::Report);
    existing.falsifier = None;
    existing.expires = Some("2027-01-01".to_string());

    let mut updated = existing.clone();
    updated.expires = None;

    let cleared = ClearedFields { expires: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

#[test]
fn a_key_named_cleared_lets_revise_accept_dropping_it() {
    let mut existing = base(Kind::Orientation);
    existing.key = Some("some-key".to_string());

    let mut updated = existing.clone();
    updated.key = None;

    let cleared = ClearedFields { key: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

#[test]
fn a_falsifier_named_cleared_lets_revise_accept_dropping_it() {
    // A Report on purpose: a Rule/Orientation REQUIRES a falsifier
    // (ground 10) regardless of ground 9, so clearing it there is
    // refused by declare(updated) either way - this isolates ground 9.
    let mut existing = base(Kind::Report);
    existing.falsifier = Some("this incident happens again within a week".to_string());
    existing.expires = Some("2027-01-01".to_string());

    let mut updated = existing.clone();
    updated.falsifier = None;

    let cleared = ClearedFields { falsifier: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

#[test]
fn a_check_named_cleared_lets_revise_accept_dropping_it() {
    let mut existing = base(Kind::Orientation);
    existing.check = Some(Check::PathExists { path: "README.md".to_string() });

    let mut updated = existing.clone();
    updated.check = None;

    let cleared = ClearedFields { check: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}

/// THE OTHER HALF OF THE PROPERTY: naming one field cleared must never
/// widen the door for any OTHER field. A field that vanishes without
/// being named in `ClearedFields` is still a silent loss, and ground 9
/// must still catch it - proving `baseline` narrows to exactly the
/// fields named `true`, not to "anything in `updated` that is now None".
#[test]
fn clearing_one_field_does_not_excuse_an_unnamed_field_from_also_vanishing() {
    let mut existing = base(Kind::Orientation);
    existing.severity = Some(Severity::Costly);
    existing.project = Some("thor2".to_string());

    let mut updated = existing.clone();
    updated.severity = None; // named as cleared, below - fine
    updated.project = None; // NOT named - must still be refused

    let cleared = ClearedFields { severity: true, ..Default::default() };
    let err = revise(&cleared.baseline(&existing), &updated).unwrap_err();
    assert!(err.problem.contains("project"), "names the field that was never granted a clear: {}", err.problem);
}

/// A caller may clear more than one field in the same revise; `baseline`
/// must honour all of them together, not just the first.
#[test]
fn two_fields_named_cleared_in_the_same_revise_both_go_through() {
    let mut existing = base(Kind::Orientation);
    existing.severity = Some(Severity::Costly);
    existing.key = Some("some-key".to_string());

    let mut updated = existing.clone();
    updated.severity = None;
    updated.key = None;

    let cleared = ClearedFields { severity: true, key: true, ..Default::default() };
    assert!(revise(&cleared.baseline(&existing), &updated).is_ok());
}
