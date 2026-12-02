#![cfg(test)]

use super::*;

/// An item that fired only in another session at a tool call with no command
/// and no file shows the tool's name and the date, not just the skip exit.
#[test]
fn a_firing_at_a_tool_call_without_a_command_shows_the_tool_name_and_the_date() {
    let fired = model::store::Firings {
        count: 3,
        triggers: vec!["Agent".to_string()],
        excerpts: Vec::new(),
        sessions: vec!["5e1f0c3a".to_string()],
        elsewhere: true,
        last_date: Some("2026-11-02".to_string()),
    };
    let line = fired_line(Some(&fired), 3);
    assert!(line.contains("last on 2026-11-02") && line.contains("'Agent'"), "{line}");
    assert!(line.contains("a call of the tool 'Agent' that carried no command and no file"), "{line}");
    assert!(line.contains("no excerpt of the call"), "the record holds none: {line}");
    assert!(line.contains("not-judgeable"), "the exit stays: {line}");

    // With an excerpt: cut to 120 characters, secrets blanked.
    let token = format!("{}{}", "ghp_", "a".repeat(30));
    let with = model::store::Firings { excerpts: vec![Some(format!("use {token} {}", "long ".repeat(60)))], ..fired.clone() };
    let line = fired_line(Some(&with), 3);
    assert!(line.contains("an excerpt of the call: \"use [secret removed] long"), "{line}");
    assert!(!line.contains(&token));
    let excerpt = line.split("excerpt of the call: \"").nth(1).unwrap().split('"').next().unwrap();
    assert!(excerpt.chars().count() <= 123, "{}", excerpt.chars().count());

    // A bare command word is not a tool name, and a record with no place says what it lacks.
    let command = model::store::Firings { triggers: vec!["ls".to_string()], ..fired.clone() };
    assert!(!fired_line(Some(&command), 3).contains("a call of the tool"));
    let none = model::store::Firings { triggers: vec![model::store::FIRED_WITHOUT_TRIGGER.to_string()], ..fired };
    assert!(fired_line(Some(&none), 3).contains("neither a command, a file nor the tool's name"));
}

// ------------------------------------------------ pinned notes to re-read

/// The start note carries the re-read section only when the evaluation listed
/// pinned notes; it names both calls, refuses the unpin, and a list with only
/// a pinned note on it is not "nothing to do".
#[test]
fn the_start_note_lists_the_pinned_notes_to_re_read_and_never_offers_an_unpin() {
    let mut frozen = busy_frozen(0, 0, 0, 0, 0, 0);
    let plain = render_start_note("evaluation-start-demo-500", &frozen);
    assert!(!plain.contains("PINNED NOTES TO RE-READ"), "no section without a listed note");

    frozen.reread = vec!["pinned-one".to_string(), "pinned-two".to_string()];
    let note = render_start_note("evaluation-start-demo-500", &frozen);
    assert!(note.contains("1b. PINNED NOTES TO RE-READ - 2 pinned note(s)"), "{note}");
    assert!(note.contains("'pinned-one', 'pinned-two'") || note.contains("pinned-one"), "{note}");
    assert!(note.contains("mcp__thor__mark(id: \"pinned-one\")") && note.contains("mcp__thor__revise(id: \"pinned-two\""), "{note}");
    assert!(note.contains("do not unpin it, and do not mark it noise"), "{note}");
    assert!(!note.contains("unpin it if"), "the note never suggests an unpin: {note}");
    assert!(!nothing_to_do(&frozen), "a pinned note to re-read is something to do");
}

// ------------------------------------------------ the list says it once

/// A realistic busy evaluation: 15 items to judge with places that fired (three
/// long places each, some in another session), 3 pinned notes to re-read, 8
/// refusal outcomes and item f.
pub(crate) fn realistic_busy_frozen() -> Frozen {
    let mut frozen = busy_frozen(0, 0, 0, 8, 25, 15);
    if let Some(signals) = frozen.machine.as_mut().and_then(|m| m.signals.as_mut()) {
        signals.hook_failures = 0;
        signals.health = "THOR health since the previous report: 0 hook launch failure(s), 0 version-skew event(s).".to_string();
    }
    frozen.reread = (0..3).map(|n| format!("pinned-note-{n}")).collect();
    frozen.said = Some(model::store::SaidFrozen {
        since_ms: 1_789_000_000_000,
        until_ms: 1_790_000_000_000,
        total: 40,
        shown: 40,
        through_ms: 1_789_900_000_000,
        unreadable: 0,
        command: "serve --db \"C:/store/thor.db\" said --project \"demo\"".to_string(),
    });
    for (n, id) in frozen.judgement.clone().into_iter().enumerate() {
        frozen.fired.insert(
            id,
            model::store::Firings {
                count: 3 + n,
                triggers: (0..3)
                    .map(|k| format!("C:/Users/someone/dev/a-long-project-name/src/some/deeply/nested/module-{n}/file-{k}.rs and more words to fill it up"))
                    .collect(),
                excerpts: vec![None, None, None],
                sessions: Vec::new(),
                elsewhere: n % 3 == 0,
                last_date: (n % 3 == 0).then(|| "2026-11-19".to_string()),
            },
        );
    }
    frozen
}

/// The note that was cut on a real machine (15 items, 3 re-reads, 8 refusal
/// outcomes, item f) now fits whole: the instruction is said once for the list,
/// each item is one short line, and every id is there.
#[test]
fn a_realistic_busy_note_fits_the_budget_with_every_id_and_no_cut() {
    let frozen = realistic_busy_frozen();
    let whole = render_start_note(BUSY_ID, &frozen);
    assert!(whole.len() > START_NOTE_BUDGET, "the long form does not fit, so the compact form is what is tested: {}", whole.len());
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert!(note.len() <= START_NOTE_BUDGET, "{} bytes: {note}", note.len());
    assert!(!note.contains("NOT shown here"), "nothing is cut: {note}");
    for n in 0..15 {
        assert!(note.contains(&format!("\n   - 'judged-rule-{n}'")), "judged-rule-{n}: {note}");
    }
    for n in 0..3 {
        assert!(note.contains(&format!("'pinned-note-{n}'")), "pinned-note-{n}");
    }
    for n in 0..8 {
        assert!(note.contains(&format!("refused-rule-{n}")), "refused-rule-{n}");
    }
    assert!(note.contains("mcp__thor__mark(id: \"<id>\", noise: true)"), "the instruction is said once: {note}");
    assert_eq!(note.matches("first check it is still TRUE").count(), 1, "said once, not per item");
    assert!(lists_cut(BUSY_ID, &frozen, START_NOTE_BUDGET).is_empty());
    assert!(note.is_ascii(), "plain ASCII");
}

/// A light note keeps the full per-item text: the short form is only the first
/// thing given up when the note would not fit.
#[test]
fn a_note_that_fits_keeps_the_full_text_per_item() {
    let frozen = busy_frozen(1, 0, 1, 1, 1, 3);
    let note = render_start_note_within(BUSY_ID, &frozen, START_NOTE_BUDGET);
    assert_eq!(note.matches("first check it is still TRUE").count(), 3, "{note}");
}

/// A cut the note makes on purpose, with the whole note on the record and a
/// pointer to it, is not a bug in THOR: no candidate. One with no pointer, or
/// with an id missing from the whole note, is.
#[test]
fn a_deliberate_cut_with_a_way_to_the_whole_note_raises_no_bug_candidate() {
    let frozen = busy_frozen(8, 16, 8, 8, 25, 0);
    assert!(!lists_cut(BUSY_ID, &frozen, START_NOTE_BUDGET).is_empty(), "the fixture is cut");
    assert!(lists_cut_without_a_way_to_the_rest(BUSY_ID, &frozen, START_NOTE_BUDGET).is_empty());
    let start = model::store::EvaluationStart { id: BUSY_ID.to_string(), seq: 500, frozen, batch_seq: Some(501) };
    let found = crate::thor_bugs::start_findings(&start);
    assert!(found.iter().all(|f| f.signal != crate::thor_bugs::Signal::StartNoteCut), "{found:?}");

    let whole = "'a' 'b'";
    let pointer = format!("mcp__thor__get(id: \"{BUSY_ID}\")");
    assert!(!way_to_the_rest_is_missing(&pointer, whole, BUSY_ID, ["a", "b"].into_iter()));
    assert!(way_to_the_rest_is_missing("cut, and no word of where the rest is", whole, BUSY_ID, ["a"].into_iter()), "no pointer");
    assert!(way_to_the_rest_is_missing(&pointer, whole, BUSY_ID, ["a", "missing"].into_iter()), "an id the whole note lacks");
}

thread_local! {
    /// How many workers the fake spawner was asked to start in this test.
    pub(crate) static SPAWNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn count_the_spawn(_db: &Path, _session: &str, _project: &str) -> bool {
    SPAWNED.with(|n| n.set(n.get() + 1));
    true
}

/// A pass that costs more than one Stop's box is not started over at every Stop: the Stop that
/// gives up hands it to a worker, the Stops meanwhile do not repeat it, and the first Stop after
/// the worker finished shows the start note with its lists.
#[test]
fn a_pass_longer_than_one_box_is_finished_by_a_worker_and_the_next_stop_shows_the_lists() {
    let mut fx = Fx::new();
    fx.legacy(&rule("slow-rule", "Keep the changelog under 80 lines.", vec![Binding::Moment(intent::Action::Commit)], None, Some("delta")));
    fx.quiet_others(S4, "delta");
    let cut = begin(&fx.db, &mut fx.store, S4, "delta", "stop-ask").unwrap().start;
    assert!(!cut.frozen.decided());
    crate::eval_worker::SPAWNER.with(|s| s.set(Some(count_the_spawn)));
    SPAWNED.with(|n| n.set(0));

    // Stop 1: the pass does not answer within the box (its thread is held until the caller gave up).
    let (release, hold) = std::sync::mpsc::channel();
    let (finished, done) = std::sync::mpsc::channel();
    let late = decide_by_gated(&mut fx.store, cut.clone(), Instant::now(), Some((hold, finished)));
    assert!(!late.frozen.decided());
    release.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(60)).expect("the late pass finished");
    assert_eq!(SPAWNED.with(|n| n.get()), 1, "the pass was handed to a worker");
    assert!(crate::eval_worker::alive(&fx.db, S4, "delta"));
    assert!(!open_evaluation(&fx.store, S4, "delta").unwrap().frozen.decided(), "the abandoned pass wrote nothing");

    // Stop 2, while the worker runs: the pass is not repeated (its thread is never started).
    let (release, hold) = std::sync::mpsc::channel();
    let (finished, _done) = std::sync::mpsc::channel();
    let waiting = decide_by_gated(&mut fx.store, cut.clone(), Instant::now() + Duration::from_secs(30), Some((hold, finished)));
    assert!(!waiting.frozen.decided());
    assert!(release.send(()).is_err(), "no second pass thread was started");
    assert_eq!(SPAWNED.with(|n| n.get()), 1, "and no second worker");

    // The worker finishes the pass and takes its marker away.
    assert!(crate::eval_worker::run(&fx.db, S4, "delta"));
    assert!(!crate::eval_worker::alive(&fx.db, S4, "delta"));

    // Stop 3: the evaluation is decided and the note carries its lists.
    let shown = try_start(&fx.db, &mut fx.store, S4, "delta", "stop-ask").unwrap();
    assert!(!shown.fresh && shown.start.frozen.decided());
    let note = start_note(&shown.start);
    assert!(!note.contains(model::store::STILL_DECIDING), "{note}");
    assert_eq!(outcome_of(&shown.start, "slow-rule"), MachineOutcome::Note);
    crate::eval_worker::SPAWNER.with(|s| s.set(None));
}

/// A marker left by a worker that died holds nothing for ever: the next Stop runs the pass again.
#[test]
fn a_dead_workers_marker_goes_stale() {
    let fx = Fx::new();
    let old = crate::time::now_unix() - crate::eval_worker::MARKER_STALE_SECS - 1;
    let text = format!("{{\"session\":\"{S5}\",\"project\":\"p\",\"started_unix\":{old}}}");
    std::fs::write(thor_core::sidecar::beside(&fx.db, crate::eval_worker::MARKER_FILE), text).unwrap();
    assert!(!crate::eval_worker::alive(&fx.db, S5, "p"));
}

// ---------------------------------------------------------------- the start is the worker's

pub(crate) fn spawn_count() -> usize {
    SPAWNED.with(|n| n.get())
}

pub(crate) fn with_counting_spawner() {
    crate::eval_worker::SPAWNER.with(|s| s.set(Some(count_the_spawn)));
    SPAWNED.with(|n| n.set(0));
}

pub(crate) fn marker_file(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, crate::eval_worker::MARKER_FILE)
}

/// A due evaluation is not started by the Stop that finds it: that Stop hands the whole start to a
/// worker and holds the turn with one line, the Stops meanwhile start nothing and start no second
/// worker, and the first Stop after the worker finished finds the evaluation open and decided,
/// with the ask's readings kept for it and the project's lease taken.
#[test]
fn a_due_evaluation_is_started_by_a_worker_and_the_next_stop_shows_its_note() {
    use crate::eval_worker::{prepare_for_ask, Handover};
    let mut fx = Fx::new();
    fx.legacy(&rule("slow-rule", "Keep the changelog under 80 lines.", vec![Binding::Moment(intent::Action::Commit)], None, Some("delta")));
    fx.quiet_others(S4, "delta");
    with_counting_spawner();

    // Stop 1: the worker is started and the turn is held; the Stop wrote no start record.
    let Handover::Preparing(line) = prepare_for_ask(&fx.db, S4, "delta") else { panic!("the first Stop hands the start over") };
    assert!(line.contains("preparing it in a background program"), "{line}");
    assert_eq!(spawn_count(), 1);
    assert!(open_evaluation(&fx.store, S4, "delta").is_none(), "the Stop started nothing itself");
    assert!(crate::eval_worker::alive(&fx.db, S4, "delta"));

    // Stop 2, while the worker runs: the same line, no second worker. Another session of the
    // project is told it is being prepared for someone else.
    assert!(matches!(prepare_for_ask(&fx.db, S4, "delta"), Handover::Preparing(_)));
    assert!(matches!(prepare_for_ask(&fx.db, S5, "delta"), Handover::Elsewhere(_)));
    assert_eq!(spawn_count(), 1, "and no second worker");

    // The worker starts the evaluation, decides it and takes its marker away.
    assert!(crate::eval_worker::run(&fx.db, S4, "delta"));
    assert!(!marker_file(&fx.db).exists());

    // Stop 3: the evaluation is open and decided, the ask finds its readings kept, and the
    // project's lease is the session's.
    let shown = try_start(&fx.db, &mut fx.store, S4, "delta", "stop-ask").unwrap();
    assert!(!shown.fresh && shown.start.frozen.decided());
    assert_eq!(outcome_of(&shown.start, "slow-rule"), MachineOutcome::Note);
    let now = crate::time::now_unix();
    let kept = crate::ask_cache::readings(&fx.db, &fx.store, "delta", S4, now, Some(&shown.start.id), false, || panic!("worked out again"), || None);
    assert!(kept.0.contains("verdict list"), "{kept:?}");
    assert_eq!(crate::holder::leases(&fx.db)["delta"].session, S4);
    crate::eval_worker::SPAWNER.with(|s| s.set(None));
}

/// A worker that is busy with another evaluation holds nothing here: this Stop starts its own,
/// and a marker left by a worker that died goes stale and is replaced.
#[test]
fn a_busy_or_dead_worker_does_not_stand_in_the_way() {
    use crate::eval_worker::{prepare_for_ask, Handover};
    let fx = Fx::new();
    with_counting_spawner();
    let now = crate::time::now_unix();
    let marker = |session: &str, project: &str, started: i64| format!("{{\"session\":\"{session}\",\"project\":\"{project}\",\"started_unix\":{started}}}");

    // Another project's worker is running: no second worker, the Stop works inline.
    std::fs::write(marker_file(&fx.db), marker(S5, "other", now)).unwrap();
    assert_eq!(prepare_for_ask(&fx.db, S4, "delta"), Handover::Inline);
    assert_eq!(spawn_count(), 0);

    // A worker that died long ago: its marker is replaced and a new worker starts.
    std::fs::write(marker_file(&fx.db), marker(S4, "delta", now - crate::eval_worker::MARKER_STALE_SECS - 1)).unwrap();
    assert!(matches!(prepare_for_ask(&fx.db, S4, "delta"), Handover::Preparing(_)));
    assert_eq!(spawn_count(), 1);
    assert!(crate::eval_worker::alive(&fx.db, S4, "delta"));

    // No program can be started: no marker is left behind and the Stop works inline.
    crate::eval_worker::SPAWNER.with(|s| s.set(None));
    std::fs::remove_file(marker_file(&fx.db)).unwrap();
    assert_eq!(prepare_for_ask(&fx.db, S4, "delta"), Handover::Inline);
    assert!(!marker_file(&fx.db).exists());
}

/// A worker that ended with no evaluation to show says so in its marker: the Stops do the work
/// themselves instead of holding the turn on a worker that is gone, and another evaluation's
/// worker is not blocked by it.
#[test]
fn a_worker_that_failed_sends_the_stops_back_to_their_own_work() {
    use crate::eval_worker::{prepare_for_ask, Handover};
    let fx = Fx::new();
    with_counting_spawner();
    // A store the worker cannot open.
    let db = fx.dir.path().join("missing.db");
    assert!(matches!(prepare_for_ask(&db, S4, "delta"), Handover::Preparing(_)));
    assert!(!crate::eval_worker::run(&db, S4, "delta"));
    assert!(marker_file(&db).exists(), "the marker stays, marked failed");
    assert!(!crate::eval_worker::alive(&db, S4, "delta"));
    assert_eq!(prepare_for_ask(&db, S4, "delta"), Handover::Inline);
    assert_eq!(spawn_count(), 1, "no second worker for the evaluation it failed on");
    assert!(matches!(prepare_for_ask(&db, S5, "other"), Handover::Preparing(_)), "another evaluation is not held back");
    assert_eq!(spawn_count(), 2);
    crate::eval_worker::SPAWNER.with(|s| s.set(None));
}

/// A store held read-only (a probe, a copy) never gets a worker.
#[test]
fn a_held_store_gets_no_worker() {
    use crate::eval_worker::{prepare_for_ask, Handover};
    let fx = Fx::new();
    with_counting_spawner();
    let _hold = crate::store_dir::hold_for(&fx.db, true);
    assert_eq!(prepare_for_ask(&fx.db, S4, "delta"), Handover::Inline);
    assert_eq!(spawn_count(), 0);
    assert!(!marker_file(&fx.db).exists());
    crate::eval_worker::SPAWNER.with(|s| s.set(None));
}
