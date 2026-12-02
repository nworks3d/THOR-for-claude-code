#![cfg(test)]

use super::*;

// A fixed reference instant. Unlike the retired UTC-calendar-day rule,
// `eval_report_covers`'s rolling window does not care what time of day
// NOW is - there is no midnight to sit near or cross - so this no longer
// has to be pinned at noon for the tests below to be obviously correct
// by eye; any fixed instant does.
const NOW: i64 = 1_800_014_400;
const HOUR: i64 = 3600;
const DAY: i64 = 86400;

// ---------------------------------------------------- eval_report_covers
//
// How long a filed report covers depends on the rhythm (`covers_hours`):
// a week, or a day while a Max project shows rot.

#[test]
fn no_report_ever_seen_never_covers() {
    assert!(!eval_report_covers(None, NOW, 24));
}

#[test]
fn a_report_inside_the_window_covers_and_one_at_the_edge_does_not() {
    assert!(eval_report_covers(Some(NOW - HOUR), NOW, 24), "an hour ago");
    assert!(eval_report_covers(Some(NOW), NOW, 24), "this very instant");
    assert!(eval_report_covers(Some(NOW - 24 * HOUR + 1), NOW, 24), "one second under the edge");
    assert!(!eval_report_covers(Some(NOW - 24 * HOUR), NOW, 24), "exactly the window is already too old");
}

#[test]
fn a_report_seen_at_a_future_instant_does_not_cover() {
    // Clock skew or a hand-edited sidecar must not silence anything early.
    assert!(!eval_report_covers(Some(NOW + HOUR), NOW, 24));
    assert!(!eval_report_covers(Some(NOW + DAY), NOW, 7 * 24));
}

#[test]
fn the_window_is_a_week_unless_a_max_project_shows_rot() {
    assert_eq!(covers_hours(EvalCadence::Weekly, true), EVAL_WEEKLY_DAYS * 24, "a small plan has no daily mode");
    assert_eq!(covers_hours(EvalCadence::WeeklyUnlessRot, false), EVAL_WEEKLY_DAYS * 24);
    assert_eq!(covers_hours(EvalCadence::WeeklyUnlessRot, true), EVAL_ROT_RECHECK_HOURS);
}

// --------------------------------------------------------- eval_debt_owed
//
// THE RHYTHM (part G): ONE evaluation per week per project. A small plan
// is strictly weekly (`EvalCadence::Weekly`); Max is weekly too but goes
// daily while rot is found (`EvalCadence::WeeklyUnlessRot`) and falls back
// to weekly the moment a counting evaluation finds none.

const WEEK: i64 = 7 * DAY;

#[test]
fn fifty_nine_minutes_worked_is_silent_sixty_one_fires_on_both_plans() {
    for cadence in [EvalCadence::Weekly, EvalCadence::WeeklyUnlessRot] {
        assert!(!eval_debt_owed(cadence, 59, None, NOW, false), "59 minutes must not yet be enough ({cadence:?})");
        assert!(eval_debt_owed(cadence, 61, None, NOW, false), "61 minutes must be enough ({cadence:?})");
        assert!(eval_debt_owed(cadence, EVAL_FIRST_WORK_MINUTES, None, NOW, false), "'at least', not 'more than' ({cadence:?})");
    }
}

#[test]
fn a_small_plan_asks_strictly_once_a_week() {
    let work = 600;
    assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - HOUR), NOW, false), "an hour after a report");
    assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - 3 * HOUR), NOW, false), "no three-hour re-ask");
    assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - 2 * DAY), NOW, false), "two days after");
    assert!(!eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - WEEK + 1), NOW, false), "one second short of a week");
    assert!(eval_debt_owed(EvalCadence::Weekly, work, Some(NOW - WEEK), NOW, false), "exactly a week is due");
    assert!(eval_debt_owed(EvalCadence::Weekly, work, None, NOW, false), "never evaluated is due");
}

#[test]
fn a_small_plan_never_switches_to_daily_whatever_rot_is_found() {
    for age in [HOUR, 17 * HOUR, DAY, 25 * HOUR, 3 * DAY, WEEK - 1] {
        assert!(!eval_debt_owed(EvalCadence::Weekly, 600, Some(NOW - age), NOW, true), "rot at {age}s must not shorten a small plan's week");
    }
}

#[test]
fn max_is_weekly_while_the_project_is_clean() {
    assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 2 * DAY), NOW, false));
    assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - WEEK + 1), NOW, false));
    assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - WEEK), NOW, false));
}

#[test]
fn max_goes_daily_while_rot_is_found_and_not_before_a_day_has_passed() {
    assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 23 * HOUR), NOW, true), "23 hours is not yet a day");
    assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - EVAL_ROT_RECHECK_HOURS * HOUR), NOW, true), "a day with rot is due");
    assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, Some(NOW - 3 * DAY), NOW, true));
    assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, EVAL_FIRST_WORK_MINUTES, None, NOW, true));
    assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 59, Some(NOW - 3 * DAY), NOW, true), "rot never skips the work floor");
}

#[test]
fn max_returns_to_weekly_once_the_rot_is_gone() {
    // The same project, the same report two days back: rot says due, clean says wait.
    let two_days_ago = Some(NOW - 2 * DAY);
    assert!(eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, two_days_ago, NOW, true));
    assert!(!eval_debt_owed(EvalCadence::WeeklyUnlessRot, 600, two_days_ago, NOW, false));
}

#[test]
fn the_cadence_follows_the_plan() {
    assert_eq!(cadence_for(crate::plan::Plan::Max), EvalCadence::WeeklyUnlessRot);
    assert_eq!(cadence_for(crate::plan::Plan::Small), EvalCadence::Weekly);
}

#[test]
fn a_switched_off_weekly_check_asks_nothing_and_says_so() {
    assert!(!eval_debt_owed(EvalCadence::Off, 600, None, NOW, true), "off is off, even with rot and no report ever");
    assert!(cadence_clause(EvalCadence::Off).contains("off"));
    assert!(mode_line(EvalCadence::Off, true).contains("switched off"));
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    std::fs::write(&db, b"").unwrap();
    assert_eq!(cadence_in(&db), EvalCadence::Weekly, "no plan on record: the cheap weekly rhythm");
    crate::plan::set_weekly_check(&db, false).unwrap();
    assert_eq!(cadence_in(&db), EvalCadence::Off);
    crate::plan::set_weekly_check(&db, true).unwrap();
    crate::plan::write(&db, crate::plan::Plan::Max, crate::plan::PlanSource::Asked).unwrap();
    assert_eq!(cadence_in(&db), EvalCadence::WeeklyUnlessRot);
}

#[test]
fn the_cadence_clause_names_the_mode_and_the_plan() {
    let small = cadence_clause(EvalCadence::Weekly);
    assert!(small.contains("once a week") && small.contains("never daily"), "{small}");
    let max = cadence_clause(EvalCadence::WeeklyUnlessRot);
    assert!(max.contains("once a week") && max.contains("daily while"), "{max}");
}

#[test]
fn the_ask_says_which_mode_applies_in_one_line() {
    let small = mode_line(EvalCadence::Weekly, false);
    assert!(small.contains("smaller one") && small.contains("once a week"), "{small}");
    let clean = mode_line(EvalCadence::WeeklyUnlessRot, false);
    assert!(clean.contains("Max") && clean.contains("once a week"), "{clean}");
    let rot = mode_line(EvalCadence::WeeklyUnlessRot, true);
    assert!(rot.contains("Max") && rot.contains("daily") && rot.contains("something is wrong"), "{rot}");
    let why = mode_line_why(EvalCadence::WeeklyUnlessRot, Some("3 item(s) owe a verdict"));
    assert!(why.contains("daily until a counting evaluation finds nothing; the reason now: 3 item(s) owe a verdict."), "{why}");
    assert_eq!(mode_line_why(EvalCadence::WeeklyUnlessRot, None), clean);
    assert_eq!(mode_line_why(EvalCadence::Weekly, Some("anything")), small, "a small plan is never daily, so no reason");
    for line in [small, clean, rot, why] {
        assert!(!line.contains('\n'), "one line: {line}");
    }
}


#[test]
fn days_ago_floors_and_never_goes_negative() {
    assert_eq!(days_ago(NOW, NOW - 3 * DAY), 3);
    assert_eq!(days_ago(NOW, NOW - 3 * DAY - 1), 3, "not yet a fourth full day");
    assert_eq!(days_ago(NOW, NOW + HOUR), 0, "a future timestamp reads as 0, never negative");
}

#[test]
fn minutes_ago_floors_and_never_goes_negative() {
    assert_eq!(minutes_ago(NOW, NOW - 3 * 60), 3);
    assert_eq!(minutes_ago(NOW, NOW - 3 * 60 - 1), 3, "not yet a fourth full minute");
    assert_eq!(minutes_ago(NOW, NOW + 60), 0, "a future timestamp reads as 0, never negative");
}
