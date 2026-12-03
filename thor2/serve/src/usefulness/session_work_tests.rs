#![cfg(test)]

use super::*;

// The identical fixed noon-UTC instant `eval_debt_predicate_tests` uses,
// for the identical reason: anything within 12 hours either side stays
// on the same UTC calendar day by eye.
const NOW: i64 = 1_800_014_400;
const MIN: i64 = 60;

// --------------------------------------------- accrue_session_work: gaps

/// Case named in the build brief: gaps under 30 minutes accrue.
#[test]
fn a_gap_under_the_pause_threshold_accrues_in_full() {
    let session = SessionWorkState { anchor_unix: Some(NOW - 10 * MIN), accrued_secs: 5 * MIN, last_event_unix: Some(NOW - 10 * MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, None);
    assert_eq!(after.accrued_secs, 5 * MIN + 10 * MIN, "the whole 10-minute gap must be added");
    assert_eq!(after.anchor_unix, session.anchor_unix, "no reset: the anchor must not move");
    assert_eq!(after.last_event_unix, Some(NOW));
}

/// Case named in the build brief: a 30-minute gap adds nothing.
#[test]
fn a_gap_at_the_pause_threshold_adds_nothing() {
    let session = SessionWorkState {
        anchor_unix: Some(NOW - 40 * MIN),
        accrued_secs: 5 * MIN,
        last_event_unix: Some(NOW - EVAL_PAUSE_MINUTES * MIN),
        ..Default::default()
    };
    let after = accrue_session_work(&session, NOW, None);
    assert_eq!(after.accrued_secs, 5 * MIN, "exactly 30 minutes is already a pause, not work");
    assert_eq!(after.last_event_unix, Some(NOW), "the clock still moves forward, even though nothing accrued");
}

#[test]
fn a_gap_just_under_the_pause_threshold_still_accrues_in_full() {
    let session = SessionWorkState {
        anchor_unix: Some(NOW - 40 * MIN),
        accrued_secs: 0,
        last_event_unix: Some(NOW - (EVAL_PAUSE_MINUTES * 60 - 1)),
        ..Default::default()
    };
    let after = accrue_session_work(&session, NOW, None);
    assert_eq!(after.accrued_secs, EVAL_PAUSE_MINUTES * 60 - 1, "one second under the threshold must still count in full");
}

#[test]
fn a_negative_gap_from_clock_skew_never_subtracts() {
    let session = SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 100, last_event_unix: Some(NOW + MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, None);
    assert_eq!(after.accrued_secs, 100, "a clock that appears to have gone backwards must add zero, never go negative");
}

// ---------------------------------------- session_work_reset_needed / resets

#[test]
fn the_very_first_event_ever_is_a_reset_to_zero() {
    let after = accrue_session_work(&SessionWorkState::default(), NOW, None);
    assert_eq!(after, SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 0, last_event_unix: Some(NOW), ..Default::default() });
}

/// INVERTED (seventh rewrite, this file's own "evaluation
/// debt" section) from `a_new_utc_day_resets_the_anchor_and_the_work`,
/// which asserts the opposite of what this proves:
/// `session_work_reset_needed` dropped its own UTC-day clause the same
/// day `eval_report_covers` replaced the calendar day with a rolling
/// window, so a session working right through midnight now keeps its
/// accrued total exactly as it would at any other minute - only "no
/// anchor yet" or "a newer report was seen" reset it any more.
#[test]
fn crossing_a_utc_midnight_no_longer_resets_the_accrual_on_its_own() {
    // One second before today's midnight and one second after it - a
    // real UTC-day crossing, the exact shape the retired clause would
    // reset on.
    let midnight = NOW - NOW.rem_euclid(86400);
    let session = SessionWorkState { anchor_unix: Some(midnight - 1), accrued_secs: 9_000, last_event_unix: Some(midnight - 1), ..Default::default() };
    let after = accrue_session_work(&session, midnight + 1, None);
    assert_eq!(after.accrued_secs, 9_000 + 2, "crossing midnight must not drop what was already accrued");
    assert_eq!(after.anchor_unix, session.anchor_unix, "and must not restart the anchor either");
}

#[test]
fn an_ordinary_short_gap_never_resets_the_accrual() {
    let session = SessionWorkState { anchor_unix: Some(NOW - 5 * MIN), accrued_secs: 100, last_event_unix: Some(NOW - MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, None);
    assert_eq!(after.anchor_unix, session.anchor_unix, "a short gap with no newer report must never reset on its own");
}

/// Case named in the build brief: a new report resets the anchor and the
/// work.
#[test]
fn a_report_seen_after_the_anchor_resets_the_anchor_and_the_work() {
    let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 3_000, last_event_unix: Some(NOW - MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, Some(NOW - 30 * MIN));
    assert_eq!(after.accrued_secs, 0, "a report seen since this accrual period began must drop the total");
    assert_eq!(after.anchor_unix, Some(NOW));
}

#[test]
fn a_report_seen_before_the_anchor_never_resets_it_again() {
    // Already accounted for by an earlier reset - a report seen BEFORE
    // this accrual period began must not keep re-triggering one forever.
    let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 100, last_event_unix: Some(NOW - MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, Some(NOW - 90 * MIN));
    assert_eq!(after.anchor_unix, session.anchor_unix, "a report older than the anchor is old news, not a new reset");
    assert_eq!(after.accrued_secs, 100 + MIN, "the ordinary one-minute gap must still accrue normally");
}

#[test]
fn a_report_seen_at_exactly_the_anchor_instant_never_resets_it_again() {
    // Strictly later, per `session_work_reset_needed`'s own doc comment:
    // a report seen at the exact instant the anchor was set is the
    // report that CAUSED this reset, not a new one on top of it.
    let session = SessionWorkState { anchor_unix: Some(NOW - 60 * MIN), accrued_secs: 0, last_event_unix: Some(NOW - 60 * MIN), ..Default::default() };
    let after = accrue_session_work(&session, NOW, Some(NOW - 60 * MIN));
    assert_eq!(after.anchor_unix, session.anchor_unix);
}

// ----------------------------------------------------- record_hook_event

fn read_sidecar_session(db: &Path, project: Option<&str>, session_id: &str) -> SessionWorkState {
    project_eval_state(db, project).sessions.get(session_id).cloned().unwrap_or_default()
}

#[test]
fn a_no_project_checkout_is_never_recorded_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    assert_eq!(record_hook_event(&db, None, "s1", false, NOW), None);
    assert!(!eval_debt_state_path(&db).exists(), "a no-project event must never even create the sidecar");
}

#[test]
fn the_very_first_event_is_always_written_even_though_it_adds_no_accrued_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let result = record_hook_event(&db, Some("thor"), "s1", false, NOW).expect("a real project must record");
    assert_eq!(result, SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 0, last_event_unix: Some(NOW), ..Default::default() });
    assert_eq!(read_sidecar_session(&db, Some("thor"), "s1"), result, "must be durable on disk immediately");
}

/// Case named in the build brief: the write throttle holds (no write on
/// a PreToolUse that adds under 60 seconds).
#[test]
fn a_small_gap_on_a_non_stop_event_is_computed_but_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("thor"), "s1", false, NOW).unwrap();
    let sidecar = eval_debt_state_path(&db);
    let before = std::fs::read_to_string(&sidecar).unwrap();

    let result = record_hook_event(&db, Some("thor"), "s1", false, NOW + 5).expect("still a real project");
    assert_eq!(result.accrued_secs, 5, "the small gap must still be reflected in the value handed back");

    let after = std::fs::read_to_string(&sidecar).unwrap();
    assert_eq!(before, after, "a 5-second gap on a non-Stop event must never be written to disk");
}

#[test]
fn a_gap_reaching_the_write_throttle_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("thor"), "s1", false, NOW).unwrap();
    record_hook_event(&db, Some("thor"), "s1", false, NOW + EVAL_WORK_WRITE_THROTTLE_SECS).unwrap();
    assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").accrued_secs, EVAL_WORK_WRITE_THROTTLE_SECS);
}

#[test]
fn a_stop_event_always_writes_even_for_a_tiny_gap() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("thor"), "s1", false, NOW).unwrap();
    let result = record_hook_event(&db, Some("thor"), "s1", true, NOW + 2).unwrap();
    assert_eq!(read_sidecar_session(&db, Some("thor"), "s1"), result, "a Stop must always be durable immediately");
}

/// The hard guards fall back to the session's last project in a folder of
/// none (`project::session_project`), so a switch back must be on disk at
/// once: alpha, beta ten seconds later, alpha again ten seconds after
/// that - all inside the write throttle - and the session's last project
/// is alpha, not beta.
#[test]
fn a_switch_back_to_a_project_is_written_inside_the_throttle() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("alpha"), "s1", false, NOW).unwrap();
    record_hook_event(&db, Some("beta"), "s1", false, NOW + 10).unwrap();
    assert_eq!(last_project_of_session(&db, "s1").as_deref(), Some("beta"));
    let back = record_hook_event(&db, Some("alpha"), "s1", false, NOW + 20).unwrap();
    assert_eq!(last_project_of_session(&db, "s1").as_deref(), Some("alpha"), "the switch back must be on disk");
    assert_eq!(read_sidecar_session(&db, Some("alpha"), "s1"), back);

    // Staying put inside the throttle is still not written.
    let sidecar = std::fs::read_to_string(eval_debt_state_path(&db)).unwrap();
    record_hook_event(&db, Some("alpha"), "s1", false, NOW + 25).unwrap();
    assert_eq!(std::fs::read_to_string(eval_debt_state_path(&db)).unwrap(), sidecar, "no switch, no write");
}

/// Proves the correctness argument in `record_hook_event`'s own doc
/// comment on the write throttle: a pause must be written immediately
/// even though it adds no accrued work, or the NEXT short gap would be
/// measured against a stale pre-pause instant and wrongly read as
/// another pause.
#[test]
fn a_pause_boundary_is_always_written_so_the_next_short_gap_is_not_merged_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("thor"), "s1", false, NOW).unwrap();
    let after_pause = NOW + (EVAL_PAUSE_MINUTES + 5) * 60;
    let result = record_hook_event(&db, Some("thor"), "s1", false, after_pause).unwrap();
    assert_eq!(result.accrued_secs, 0, "fixture sanity: the pause itself must add nothing");
    assert_eq!(
        read_sidecar_session(&db, Some("thor"), "s1").last_event_unix,
        Some(after_pause),
        "the pause boundary must be written so a later short gap is measured from here, not from before the pause"
    );

    let resumed = after_pause + 30;
    let result = record_hook_event(&db, Some("thor"), "s1", true, resumed).unwrap();
    assert_eq!(result.accrued_secs, 30, "must be measured from the pause boundary, not telescoped with the pause itself");
}

#[test]
fn two_sessions_in_the_same_project_accrue_independently() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    record_hook_event(&db, Some("thor"), "s1", false, NOW).unwrap();
    record_hook_event(&db, Some("thor"), "s2", false, NOW).unwrap();
    record_hook_event(&db, Some("thor"), "s1", true, NOW + 10 * MIN).unwrap();
    assert_eq!(read_sidecar_session(&db, Some("thor"), "s1").accrued_secs, 10 * MIN);
    assert_eq!(
        read_sidecar_session(&db, Some("thor"), "s2").accrued_secs,
        0,
        "a different session in the same project must never see the other one's accrual"
    );
}

/// Case named in the build brief: old sidecars parse.
#[test]
fn a_sidecar_written_before_sessions_existed_still_parses_and_is_still_usable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let text = r#"{"thor":{"tracking_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null,"asked_count":0,"first_asked_since_report":null}}"#;
    std::fs::write(eval_debt_state_path(&db), text).unwrap();
    let state = project_eval_state(&db, Some("thor"));
    assert_eq!(state.tracking_since, Some(1234), "fixture sanity: the rest of the entry still reads back");
    assert!(state.sessions.is_empty(), "a sessions field that never existed must default to an empty map");

    assert!(
        record_hook_event(&db, Some("thor"), "s1", false, NOW).is_some(),
        "must still be usable, not choke on the old shape"
    );
}

/// An older sidecar still carries two counters that are no longer
/// tracked; they are ignored and the rest of the session entry reads back.
#[test]
fn an_old_sidecar_with_the_removed_counters_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let text = r#"{"thor":{"tracking_since":1234,"known_report_ids":[],"last_evaluation_seen":null,"last_evaluation_report_id":null,"asked_count":0,"first_asked_since_report":null,"sessions":{"s1":{"anchor_unix":1000,"accrued_secs":60,"last_event_unix":1000,"edits_since_test":3,"compacted_since_anchor":true}}}}"#;
    std::fs::write(eval_debt_state_path(&db), text).unwrap();
    let session = read_sidecar_session(&db, Some("thor"), "s1");
    assert_eq!(session.accrued_secs, 60, "the rest of the session entry still reads back");
    assert!(record_hook_event(&db, Some("thor"), "s1", false, NOW).is_some());
}

// ------------------------------------------- most_recently_active_session

#[test]
fn most_recently_active_session_is_none_for_an_empty_project() {
    assert_eq!(most_recently_active_session(&ProjectEvalState::default()), None);
}

#[test]
fn most_recently_active_session_picks_the_latest_last_event() {
    let mut state = ProjectEvalState::default();
    state.sessions.insert(
        "older".to_string(),
        SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 500, last_event_unix: Some(NOW), ..Default::default() },
    );
    state.sessions.insert(
        "newer".to_string(),
        SessionWorkState { anchor_unix: Some(NOW), accrued_secs: 10, last_event_unix: Some(NOW + MIN), ..Default::default() },
    );
    let (id, work) = most_recently_active_session(&state).expect("must find one");
    assert_eq!(id, "newer");
    assert_eq!(work.accrued_secs, 10);
}
