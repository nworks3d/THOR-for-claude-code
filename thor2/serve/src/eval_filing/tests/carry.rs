#![cfg(test)]

use super::*;

/// Three evaluations of a project with no registered working copy, filed by
/// S1, S2 and S3: the carry of the subject is counted from the validator's
/// records - 0 before the first, 1 before the second - per subject, and a
/// subject another point holds is counted apart.
#[test]
fn carry_is_counted_from_validator_events_per_subject() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    unregistered_file_rule(&mut fx, "beta-file", "beta");
    let first = fx.start(S1, "fxp");
    assert_eq!(first.frozen.machine.as_ref().unwrap().points.len(), 1, "{:?}", first.frozen.machine);
    let one = valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    assert_eq!(one.carry.iter().map(|c| (c.subject.as_str(), c.carried, c.session.as_str())).collect::<Vec<_>>(), vec![("fxp", 0, S1)]);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 1);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "beta", i64::MAX), 0, "per subject");
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "beta", "fxp", i64::MAX), 0, "per project");

    fx.start(S2, "fxp");
    let two = valid_filing(&mut fx.store, &root, S2, &report("eval-fxp-2", "fxp", "TLDR two."), "toolu_f2");
    assert_eq!(two.carry.iter().map(|c| (c.subject.as_str(), c.carried, c.session.as_str())).collect::<Vec<_>>(), vec![("fxp", 1, S2)]);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 2);

    // An invalid filing carries nothing.
    let third = fx.start(S3, "fxp");
    filing_without_the_start_note(&mut fx.store, &root, S3, &report("eval-fxp-3", "fxp", "TLDR three."), "toolu_f3").unwrap();
    crate::attest::record_write_verifications_in(&mut fx.store, S3, Some(&root));
    validate_new_reports(&mut fx.store, Some(&root), S3);
    assert!(!current_validation(&fx.store, "eval-fxp-3").unwrap().valid);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 2, "{third:?}");
}

/// R16.4 (spec intent): THOR's own point closed and written again for the
/// same subject - the next start re-creates it - keeps its carry, because
/// the carry is counted per subject from the validator's records. A retract
/// of the point from outside THOR is refused at the store's fence (the only
/// actor that may write it is `eval-machine`).
#[test]
fn retract_and_refile_does_not_reset_the_carry() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");

    let side_door = model::store::retract(&mut fx.store, "cli", "cli", "cli", "open-no-working-copy-fxp", "done", None);
    assert!(matches!(side_door, Err(model::store::WriteError::Refused(_))), "{side_door:?}");

    super::fixture::close_point(&mut fx.store, S1, "open-no-working-copy-fxp");
    assert!(model::store::open_points(&fx.store, Some("fxp")).unwrap().is_empty(), "closed");
    let next = fx.start(S2, "fxp");
    let point = &next.frozen.machine.as_ref().unwrap().points[0];
    assert_eq!(point.id, "open-no-working-copy-fxp", "the next start re-creates the point for the same subject");
    assert_eq!(point.carried_by.len(), 1, "carried 1, not 0: {point:?}");
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 1);
}

/// B5: the third start of a project whose subject two valid evaluations
/// carried puts the point in the OWNER QUEUE - its text and the start note
/// say the owner decides and name every carrying session with its date -
/// and the third filing is not refused for it.
#[test]
fn owner_queue_names_every_carrying_session() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    let one = valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    fx.start(S2, "fxp");
    let two = valid_filing(&mut fx.store, &root, S2, &report("eval-fxp-2", "fxp", "TLDR two."), "toolu_f2");
    let third = fx.start(S3, "fxp");
    let date = |v: &EvaluationValidation| v.filed_at.clone().unwrap()[..10].to_string();
    let named = format!(
        "owner decides - carried by 2 valid evaluation(s), the last 2: session {} on {}, {} on {}",
        &S1[..8],
        date(&one),
        &S2[..8],
        date(&two)
    );
    let note = crate::eval_session::start_note(&third);
    assert!(note.contains(&named), "the start note: {note}");
    let point = model::store::open_points(&fx.store, Some("fxp")).unwrap().pop().unwrap();
    assert!(point.text.contains("the owner decides - carried by session") && point.text.contains(S2), "{}", point.text);
    let queue = model::store::owner_queue(&fx.store, "fxp").unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].1.iter().map(|c| c.session.as_str()).collect::<Vec<_>>(), vec![S1, S2]);

    let filed = valid_filing(&mut fx.store, &root, S3, &report("eval-fxp-3", "fxp", "TLDR three."), "toolu_f3");
    let text = model::store::show(&fx.store, "eval-fxp-3").unwrap().text;
    assert!(text.contains(&format!("in the owner queue: the owner decides - the last 2: session {} on", &S1[..8])), "{text}");
    assert_eq!(filed.carry[0].carried, 2);
}

/// A filing that is a THOR call is validated at its OWN session's Stop only:
/// another session's Stop may run before the call's lines are all on disk.
/// A report that is no THOR call at all is decided by any main-session Stop.
#[test]
fn another_sessions_stop_leaves_the_filing_to_its_own() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    assert!(validate_new_reports(&mut fx.store, Some(&root), S2).is_empty(), "not S2's to decide");
    let written = validate_new_reports(&mut fx.store, Some(&root), S1);
    assert_eq!(written.len(), 1);
    assert!(written[0].valid, "{:?}", written[0]);

    let old = report("eval-beta-old", "beta", "TLDR: filed by an older binary.");
    fx.raw("mcp", EventKind::FactCreated, &old, None);
    let written = validate_new_reports(&mut fx.store, Some(&root), S2);
    assert_eq!(written.iter().map(|r| r.report.as_str()).collect::<Vec<_>>(), vec!["eval-beta-old"]);
}

// -------------------------------------------------------------

/// An old rule with NO project whose check reads a file, written raw: no
/// working copy anywhere can try it, so THOR's machine pass holds it
/// (`Blocker::global_rules`).
pub(crate) fn global_file_rule(fx: &mut Fx, id: &str) {
    let item = Item {
        project: None,
        ..rule(
            id,
            "Every repo keeps `eol=lf` in .gitattributes.",
            vec![Binding::Target { kind: TargetKind::Command, value: "git add".to_string() }],
            Some(Check::Contains { path: ".gitattributes".to_string(), literal: "eol=lf".to_string() }),
            "unused",
        )
    };
    let body = model::store::canonical_body(&item).unwrap();
    fx.store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
}

/// Rules with no project held for lack of a working
/// copy get ONE store-wide point - not one per evaluated project - that no
/// project's owner budget counts, and whose carry is counted once across
/// every project's valid evaluations. Every project's evaluation still holds
/// those rules as blocked, never on its batch.
#[test]
fn global_rules_hold_one_store_wide_point_counted_once() {
    let mut fx = Fx::new();
    let root = fx.root();
    global_file_rule(&mut fx, "glob-file");
    let point_id = "open-no-working-copy--global-rules";

    let first = fx.start(S1, "fxp");
    let machine = first.frozen.machine.clone().unwrap();
    assert_eq!((machine.blocked, first.frozen.batch().len()), (1, 0), "blocked, never the agent's batch: {machine:?}");
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "{machine:?}");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");

    let second = fx.start(S2, "beta");
    let machine = second.frozen.machine.clone().unwrap();
    assert_eq!((machine.blocked, second.frozen.batch().len()), (1, 0), "{machine:?}");
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "the same one point: {machine:?}");
    valid_filing(&mut fx.store, &root, S2, &report("eval-beta-1", "beta", "TLDR two."), "toolu_f2");

    let store_wide: Vec<_> = model::store::open_points(&fx.store, None).unwrap().into_iter().filter(|p| p.machine).collect();
    assert_eq!(store_wide.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "one point in the whole store");
    for project in ["fxp", "beta"] {
        assert!(model::store::open_points(&fx.store, Some(project)).unwrap().is_empty(), "no point of {project}'s own");
        assert!(model::store::owner_queue(&fx.store, project).unwrap().is_empty(), "{project}'s budget of 8 does not count it");
    }
    let carriers = model::store::carriers_of(&fx.store, "fxp", model::store::GLOBAL_RULES_SUBJECT, i64::MAX);
    assert_eq!(carriers.iter().map(|c| c.session.as_str()).collect::<Vec<_>>(), vec![S1, S2], "carried by both projects' evaluations");
    assert_eq!(model::store::GLOBAL_RULES_POINT_ID, point_id, "the id stays stable");
    let queue = model::store::store_wide_owner_queue(&fx.store).unwrap();
    assert_eq!(queue.iter().map(|(p, c)| (p.id.as_str(), c.len())).collect::<Vec<_>>(), vec![(point_id, 2)], "counted once in the owner queue");

    let third = fx.start(S3, "fxp");
    assert!(third.frozen.batch().is_empty());
    let point = model::store::open_points(&fx.store, None).unwrap().into_iter().find(|p| p.id == point_id).unwrap();
    assert!(point.text.starts_with("IN THE OWNER QUEUE") && point.text.contains(S2), "{}", point.text);
}

/// The owner-queue opening of THOR's point reads as one sentence: no run of
/// spaces left by a lost line break.
#[test]
fn the_owner_queue_point_text_has_no_lost_line_break() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    fx.start(S2, "fxp");
    let point = model::store::open_points(&fx.store, Some("fxp")).unwrap().pop().unwrap();
    assert!(point.text.contains("valid evaluation(s) were filed while this still held, and no agent can lift it."), "{}", point.text);
    assert!(!point.text.contains("  "), "{}", point.text);
}

// ------------------------------------------------------- version skew, before and after
