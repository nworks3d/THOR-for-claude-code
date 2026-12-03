#![cfg(test)]

use super::*;

pub(crate) const OWED: [&str; 6] = ["owed-0", "owed-1", "owed-2", "owed-3", "owed-4", "owed-5"];

/// Six owed rules of `fxp`: `owed-i` was served in `16 - i` sessions, so the
/// most-served come first and the cap (5) leaves `owed-5` out.
pub(crate) fn six_owed_rules(fx: &mut Fx) {
    for (i, id) in OWED.iter().enumerate() {
        let target = Binding::Target { kind: TargetKind::Command, value: format!("tool{i}") };
        let item = rule(id, &format!("fixture rule {id} of fxp"), vec![target], None, "fxp");
        model::store::declare(&mut fx.store, "fixture", "fixture", "fixture", &item).unwrap();
        serve_in_sessions(fx, id, "old", 16 - i);
    }
}

pub(crate) fn serve_in_sessions(fx: &mut Fx, id: &str, prefix: &str, n: usize) {
    for k in 0..n {
        let session = format!("{prefix}-{k}");
        fx.store.append_event(&session, &session, model::store::ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#).unwrap();
    }
}

pub(crate) fn list_for(fx: &Fx, session: &str) -> Vec<String> {
    let tip = fx.store.get_next_seq().unwrap() - 1;
    model::store::evaluation_judgement_list(&fx.store, Some("fxp"), session, tip).unwrap()
}

pub(crate) fn counting_report_skipping_the_list(fx: &mut Fx, session: &str, id: &str) {
    let root = fx.root();
    valid_filing(&mut fx.store, &root, session, &report(id, "fxp", "TLDR: skipped what it could not judge."), &format!("toolu_{id}"));
}

/// a not-judgeable skip settled an item for one filing
/// only, so the same five most-served items came back at every evaluation and
/// the rest were never reached. FIELD TEST an item whose firings
/// carry no place was skipped by every evaluation of every project and came
/// back each time. An item a counting report skipped since its last verdict
/// now waits until it fires again: only then is there something new to judge.
#[test]
fn an_item_skipped_in_a_counting_report_waits_until_it_fires_again() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    assert_eq!(list_for(&fx, S2), OWED[..5], "fixture sanity: the cap leaves owed-5 out");
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    assert_eq!(list_for(&fx, S2), [OWED[5]], "owed-5 has its turn; the skipped ones did not fire since");
    serve_in_sessions(&mut fx, OWED[2], "later", 1);
    assert_eq!(list_for(&fx, S2), [OWED[5], OWED[2]], "owed-2 fired again after the skip: it is back");
}

#[test]
fn a_later_verdict_clears_the_skip() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    let root = fx.root();
    crate::attest::fixture::attested_mark(&mut fx.store, &root, S3, OWED[0], false, "toolu_mark0");
    serve_in_sessions(&mut fx, OWED[0], "new", 17);
    assert_eq!(list_for(&fx, S2)[..2], [OWED[0], OWED[5]], "owed again after the verdict, and not skipped since: most-served first");
}

#[test]
fn an_item_the_evaluating_session_saw_fire_is_still_listed_first_even_if_skipped() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    // S2 itself is served owed-4 (skipped earlier): it has its own context now.
    fx.store.append_event(S2, S2, model::store::ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, OWED[4], None, "{}").unwrap();
    assert_eq!(list_for(&fx, S2), [OWED[4], OWED[5]], "owed-4 fired here after its skip; the other skipped ones did not fire since");
}

#[test]
fn with_every_owed_item_skipped_and_none_fired_since_the_list_is_empty_until_one_fires() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1"); // skips 0..=4
    counting_report_skipping_the_list(&mut fx, S2, "eval-fxp-2"); // skips 5
    assert!(list_for(&fx, S3).is_empty(), "nothing fired since its skip: nothing new to judge");
    serve_in_sessions(&mut fx, OWED[3], "later", 1);
    serve_in_sessions(&mut fx, OWED[1], "later", 1);
    assert_eq!(list_for(&fx, S3), [OWED[1], OWED[3]], "the ones that fired again, most-served first");
}

// ------------------------------------------- the empty evaluation, settled by THOR

#[test]
fn an_empty_evaluation_is_settled_by_thor_and_counts() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let record = settle_empty_evaluation(&mut fx.store, &start).expect("nothing on any list: settled");
    assert!(record.valid, "{record:?}");
    let counted = model::store::newest_valid_evaluation(&fx.store, Some("fxp")).expect("it counts");
    assert_eq!(counted.report, record.report);
    assert!(model::store::open_evaluation_start(&fx.store, S1, "fxp").is_none(), "its evaluation is closed");
    let (event, item) = model::store::filing_event(&fx.store, &record.report).unwrap();
    assert_eq!(event.actor, model::store::EVAL_MACHINE_ACTOR);
    assert!(item.text.contains(MACHINE_FILED_LINE), "{}", item.text);
    assert_eq!(project_rot(&fx.store, "fxp"), None, "a clean project: the weekly rhythm");
}

/// One unanswered THOR bug candidate that was offered its last time kept EVERY project on the
/// daily rhythm until the next install.
#[test]
fn an_exhausted_bug_candidate_is_no_rot_but_a_waiting_one_is() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    settle_empty_evaluation(&mut fx.store, &start).expect("a counting evaluation");
    assert_eq!(project_rot(&fx.store, "fxp"), None, "a clean project");
    crate::thor_bugs::write_mode(&fx.db, crate::bug_report::Mode::Release).unwrap();
    crate::thor_bugs::add(&fx.db, crate::thor_bugs::hook_launch_finding("Stop", 126));
    assert!(project_rot(&fx.store, "fxp").is_some_and(|why| why.contains("THOR bug candidate")), "a waiting candidate is rot");
    let now = crate::time::now_unix();
    assert!(crate::thor_bugs::nudge_for_session(&fx.db, "s1", now).is_some());
    assert!(crate::thor_bugs::nudge_for_session(&fx.db, "s2", now + crate::thor_bugs::RENUDGE_AFTER_SECONDS + 1).is_some());
    assert_eq!(project_rot(&fx.store, "fxp"), None, "offered its last time: no rot");
}

#[test]
fn an_item_on_any_list_keeps_the_ask_and_nothing_is_filed() {
    let mut fx = Fx::new();
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    start.frozen.open_points.push("some-point".to_string());
    assert!(settle_empty_evaluation(&mut fx.store, &start).is_none());
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    start.frozen.judgement.push("some-rule".to_string());
    assert!(settle_empty_evaluation(&mut fx.store, &start).is_none());
    assert!(model::store::newest_valid_evaluation(&fx.store, Some("fxp")).is_none());
    assert!(fx.store.events_of_kinds_by_actor(&[EventKind::FactCreated], model::store::EVAL_MACHINE_ACTOR).unwrap().iter().all(|e| e.entity_id.starts_with("evaluation-start-")));
}

#[test]
fn a_thor_filed_report_cannot_be_forged_through_the_tool() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut forged = report("eval-fxp-forged", "fxp", "x");
    forged.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\n", model::gate::AGENT_SECTION_BEGIN);
    // The tool's own actors may not write as THOR itself.
    assert!(model::store::declare(&mut fx.store, S1, S1, model::store::EVAL_MACHINE_ACTOR, &forged).is_err());
    // A write by any other actor, with THOR's text, is no THOR call and does not count.
    fx.raw(S1, EventKind::FactCreated, &forged, None);
    let checked = check(&fx.store, "eval-fxp-forged", None);
    assert!(!checked.record.expect("a record").valid);
    assert!(model::store::newest_valid_evaluation(&fx.store, Some("fxp")).is_none());
}

#[test]
fn the_validator_refuses_a_report_by_thor_whose_evaluation_had_something_on_a_list() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S2, "fxp");
    assert!(!start.frozen.judgement.is_empty(), "fixture sanity: an item is on the list");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut item = report("eval-fxp-early", "fxp", "x");
    item.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\n", model::gate::AGENT_SECTION_BEGIN);

    file_as_thor_for_test(&mut fx.store, S2, &item);
    let record = check(&fx.store, "eval-fxp-early", None).record.expect("a record");
    assert!(!record.valid && record.why.contains("something was on a list"), "{record:?}");
}

#[test]
fn a_report_by_thor_with_text_of_its_own_below_the_section_is_not_accepted() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut item = report("eval-fxp-early", "fxp", "x");
    item.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\nmore text of its own\n", model::gate::AGENT_SECTION_BEGIN);

    file_as_thor_for_test(&mut fx.store, S1, &item);
    assert!(!check(&fx.store, "eval-fxp-early", None).record.expect("a record").valid);
}

// ------------------------------------------- the weekly rhythm: what was left open

/// every project stayed on the daily rhythm for ever,
/// because the rot check counted what the last evaluation STARTED with. It now
/// counts what that evaluation LEFT open.
#[test]
fn an_evaluation_that_started_with_items_and_settled_them_leaves_the_project_weekly() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    let counted = model::store::newest_valid_evaluation(&fx.store, Some("fxp")).expect("it counts");
    let start = model::store::evaluation_starts_of_session(&fx.store, S1)
        .into_iter()
        .find(|s| Some(s.frozen.started_seq) == counted.started_seq)
        .expect("its start");
    assert!(!start.frozen.judgement.is_empty(), "fixture sanity: it started with a verdict list");
    // The fixture rules themselves have no verdict of their own (another
    // branch of `project_rot`); this one is about what the evaluation left.
    assert_eq!(left_open(&fx.store, &start, &counted.report), None, "everything on its list was answered");
    let why = project_rot(&fx.store, "fxp").unwrap_or_default();
    assert!(!why.contains("started with"), "the start's list size no longer decides: {why}");
}

#[test]
fn one_item_left_without_a_verdict_keeps_the_project_daily_and_is_named() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    assert!(start.frozen.judgement.len() >= 2, "fixture sanity: {:?}", start.frozen.judgement);
    let mut filed = report("eval-fxp-1", "fxp", "TLDR: skipped most of it.");
    let (left, rest) = start.frozen.judgement.split_first().unwrap();
    for id in rest {
        filed.tags.push(format!("{}{id}:the fixture could not judge it", model::store::NOT_JUDGEABLE_TAG_PREFIX));
    }
    fx.raw(S1, EventKind::FactCreated, &filed, None);
    let why = left_open(&fx.store, &start, "eval-fxp-1").expect("one item has no answer");
    assert!(why.contains("1 item(s) without a verdict") && why.contains(left.as_str()), "{why}");
    let mut all = report("eval-fxp-2", "fxp", "TLDR: skipped all of it.");
    for id in &start.frozen.judgement {
        all.tags.push(format!("{}{id}:the fixture could not judge it", model::store::NOT_JUDGEABLE_TAG_PREFIX));
    }
    fx.raw(S1, EventKind::FactCreated, &all, None);
    assert_eq!(left_open(&fx.store, &start, "eval-fxp-2"), None, "skipped with a reason: answered");
}

#[test]
fn an_owner_queue_open_point_alone_does_not_keep_the_project_daily() {
    let mut fx = Fx::new();
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let mut pass = start.frozen.machine.clone().unwrap_or_default();
    pass.points.push(model::store::MachinePoint {
        id: "fixture-point".to_string(),
        blocker: model::store::MachineBlocker::of(&model::store::Blocker::NoWorkingCopy { project: "fxp".to_string() }),
        rules: Vec::new(),
        carried_by: Vec::new(),
    });
    start.frozen.machine = Some(pass);
    fx.raw(S1, EventKind::FactCreated, &report("eval-fxp-1", "fxp", "TLDR: nothing to do but the owner's point."), None);
    assert_eq!(left_open(&fx.store, &start, "eval-fxp-1"), None);
}
