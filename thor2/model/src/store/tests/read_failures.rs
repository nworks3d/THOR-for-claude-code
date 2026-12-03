//! An unreadable log is an error at every gate, never "nothing there": a pin, a crowded-place
//! list or an evaluation report must not get through because the log could not be read.

use super::*;

/// A store whose event table is gone: every read of the log fails.
fn unreadable(mut store: EventStore) -> EventStore {
    store.conn_mut().execute_batch("DROP TABLE event").expect("the fixture breaks the log");
    store
}

fn pinned(id: &str) -> Item {
    let mut item = sample_with(id, "answers stay short and plain in every conversation");
    item.bindings = vec![Binding::Always];
    item
}

/// The control for every test below: the same calls, with the same arguments, succeed on a
/// readable store, so an error from an unreadable one comes from the log and not from the
/// arguments.
#[test]
fn the_reads_below_succeed_on_a_readable_store() {
    let store = EventStore::in_memory().unwrap();
    pin_block(&store, &pinned("p1")).unwrap();
    pin_exceptions(&store).unwrap();
    standing_block_use(&store, &["thor2".to_string()], true, 3).unwrap();
    outranked_places(&store, "thor2").unwrap();
    evaluation_teeth_batch(&store, Some("thor2")).unwrap();
    evaluation_judgement_list(&store, Some("rf"), "rf-session", 1).unwrap();
    evaluation_judgement_candidates(&store, Some("rf"), "rf-session", 1).unwrap();
    evaluation_reread_list(&store, Some("rf"), 0, 1).unwrap();
    newest_evaluation_report_seq(&store, Some("rf")).unwrap();
    tool_unpins(&store, 0, i64::MAX).unwrap();
    attested_write_seqs(&store).unwrap();
    judgement_debt_in_project(&store, Some("rf")).unwrap();
    open_points(&store, Some("rf")).unwrap();
    owner_queue(&store, "rf").unwrap();
    store_wide_owner_queue(&store).unwrap();
}

#[test]
fn the_pin_rules_report_an_unreadable_log_instead_of_letting_the_pin_through() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(pin_block(&store, &pinned("p1")).is_err());
}

#[test]
fn the_pin_overviews_report_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(pin_exceptions(&store).is_err());
    assert!(standing_block_use(&store, &["thor2".to_string()], true, 3).is_err());
}

#[test]
fn the_crowded_places_report_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(outranked_places(&store, "thor2").is_err());
}

#[test]
fn the_teeth_batch_reports_an_unreadable_log() {
    let store = unreadable(EventStore::in_memory().unwrap());
    assert!(evaluation_teeth_batch(&store, Some("thor2")).is_err());
}

#[test]
fn an_evaluation_report_is_refused_while_the_log_cannot_be_read() {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "rf-session", "rf");
    let store = unreadable(store);
    let ctx = FilingContext::new(INFLIGHT_SEEN, start).unwrap();
    let refusal = check_evaluation_report_filing(&store, &eval_report("eval-rf-1", "rf"), Some(&ctx)).expect("refused");
    assert!(refusal.problem.contains("cannot be read"), "{}", refusal.problem);
}

/// A store with an evaluation start recorded, then an unreadable log, and the start kept.
fn unreadable_with_start() -> (EventStore, EvaluationStart) {
    let mut store = EventStore::in_memory().unwrap();
    let start = record_start(&mut store, "rf-session", "rf");
    (unreadable(store), start)
}

#[test]
fn the_judgement_lists_report_an_unreadable_log() {
    let (store, start) = unreadable_with_start();
    assert!(evaluation_judgement_list(&store, Some("rf"), "rf-session", 1).is_err());
    assert!(evaluation_judgement_candidates(&store, Some("rf"), "rf-session", 1).is_err());
    assert!(evaluation_judgement_owed(&store, &start, &[]).is_err());
    assert!(evaluation_reread_list(&store, Some("rf"), 0, 1).is_err());
    assert!(evaluation_reread_owed(&store, &start).is_err());
    assert!(newest_evaluation_report_seq(&store, Some("rf")).is_err());
    assert!(tool_unpins(&store, 0, i64::MAX).is_err());
}

#[test]
fn the_judgement_debt_and_attestation_reads_report_an_unreadable_log() {
    let (store, _) = unreadable_with_start();
    assert!(attested_write_seqs(&store).is_err());
    assert!(judgement_debt_in_project(&store, Some("rf")).is_err());
    let servings: Vec<(i64, String)> = (0..JUDGEMENT_DEBT_AFTER as i64).map(|n| (n, format!("s{n}"))).collect();
    assert!(counted_sessions(&store, "any-id", &servings).is_err());
    assert!(served_since_last_verdict_local(&store).is_err());
}

#[test]
fn the_firing_reads_report_an_unreadable_log() {
    let (store, _) = unreadable_with_start();
    let ids = vec!["any-id".to_string()];
    assert!(session_firings(&store, "rf-session", &ids, i64::MAX).is_err());
    assert!(other_session_firings(&store, "rf-session", "rf", &ids, i64::MAX).is_err());
}

#[test]
fn the_frozen_write_reads_report_an_unreadable_log() {
    let (store, start) = unreadable_with_start();
    assert!(frozen_writes_in_window(&store, &start, None).is_err());
    assert!(frozen_writes_judged(&store, &start, None, None).is_err());
    assert!(credited_to_other_session(&store, &start, "any-id").is_err());
}

#[test]
fn the_dispute_reads_report_an_unreadable_log() {
    let (store, mut start) = unreadable_with_start();
    let dispute = DisputeItem { id: "any-id".to_string(), seq: 1, arguments: Vec::new(), because: None, files: Vec::new() };
    start.frozen.machine = Some(MachinePass { disputes: vec![dispute], ..MachinePass::default() });
    assert!(unverified_disputes(&store, "rf", 0, &[]).is_err());
    assert!(evaluation_frozen_disputes_owed(&store, &start).is_err());
    assert!(dispute_owed(&store, "any-id", &start).is_err());
}

#[test]
fn the_open_point_reads_report_an_unreadable_log() {
    let (store, mut start) = unreadable_with_start();
    start.frozen.batch = Some(vec!["any-id".to_string()]);
    assert!(open_points(&store, Some("rf")).is_err());
    assert!(is_machine_point(&store, "open-anchor-full-x").is_err());
    assert!(evaluation_frozen_batch_owed(&store, &start).is_err());
    assert!(owner_queue(&store, "rf").is_err());
    assert!(store_wide_owner_queue(&store).is_err());
}

#[test]
fn the_place_reads_report_an_unreadable_log() {
    let (store, mut start) = unreadable_with_start();
    start.frozen.outranked = vec![OutrankedPlace { kind: crate::item::TargetKind::Path, value: "files/PLAN.md".to_string(), occupants: vec!["a".to_string()], always: false }];
    let binding = Binding::Target { kind: crate::item::TargetKind::Path, value: "files/PLAN.md".to_string() };
    let mut item = sample_with("rf-place", "a rule about the plan file");
    item.bindings = vec![binding.clone()];
    item.project = None;
    assert!(evaluation_outranked_owed(&store, &start).is_err());
    assert!(full_place_occupants(&store, &item, &binding).is_err());
    assert!(full_place_items(&store, &item, &binding).is_err());
    assert!(global_write_crowded_in_projects(&store, &item, None).is_err());
}
