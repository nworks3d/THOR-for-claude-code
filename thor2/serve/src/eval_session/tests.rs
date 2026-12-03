#![cfg(test)]

use super::*;

/// `super::try_start` over an empty transcripts folder: no result depends on the Claude Code
/// sessions of whoever runs the tests.
fn try_start(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Result<Started, StartRefused> {
    let transcripts = tempfile::tempdir().unwrap();
    let end = Instant::now() + start_box();
    let began = try_begin_until(db, store, session_id, project, started_by, Some(transcripts.path()), Some(end))?;
    let decided = decide_by(store, began.start, end);
    Ok(Started { start: with_fired(store, decided), fresh: began.fresh })
}

fn start(db: &Path, store: &mut EventStore, session_id: &str, project: &str, started_by: &str) -> Option<Started> {
    try_start(db, store, session_id, project, started_by).ok()
}

fn names() -> Vec<String> {
    vec![EVAL_COMMAND_NAME.to_string(), "t-eval".to_string(), "my-eval".to_string()]
}

/// The list of calls a rule let through on the owner's words says what it means, what to do,
/// when it is done and gives an example; with nothing to list it says nothing at all.
#[test]
fn the_calls_let_through_on_the_owners_words_are_listed_with_what_to_do() {
    let mut signals = model::store::SignalsSoFar::default();
    let mut out = String::new();
    owner_asked_part(&mut out, &signals);
    assert!(out.is_empty(), "silent when nothing was let through: {out}");
    signals.owner_asked =
        vec!["'keep-windows-hidden' let this through on 2026-11-30 (session 0b0b0b0b): 'acme-open report.html' - on the owner's words \"open the report\"".to_string()];
    signals.owner_asked_more = 2;
    owner_asked_part(&mut out, &signals);
    for part in [
        "   c. LET THROUGH ON THE OWNER'S OWN WORDS since the previous report (3 call(s))",
        "- 'keep-windows-hidden' let this through",
        "and 2 older one(s) not listed here",
        "WHAT THIS MEANS:",
        "WHAT TO DO:",
        "DONE WHEN:",
        "EXAMPLE:",
    ] {
        assert!(out.contains(part), "missing {part:?} in {out}");
    }
}

#[test]
fn only_the_first_word_of_a_prompt_starts_an_evaluation() {
    assert!(prompt_starts_evaluation("/thor-eval", &names()));
    assert!(prompt_starts_evaluation("/t-eval", &names()));
    assert!(prompt_starts_evaluation("  /my-eval please", &names()));
    assert!(prompt_starts_evaluation("<command-message>x</command-message>\n<command-name>/thor-eval</command-name>", &names()));
    assert!(!prompt_starts_evaluation("Fix the button. End with /thor-eval.", &names()), "a plan for later is not a start");
    assert!(!prompt_starts_evaluation("/thor-evaluate", &names()));
    assert!(!prompt_starts_evaluation("/my-eval", &[EVAL_COMMAND_NAME.to_string()]), "an unlisted name starts nothing");
}

#[test]
fn the_skill_tool_naming_the_routine_starts_an_evaluation() {
    let skill = serde_json::json!({"skill": "thor-eval"});
    assert!(call_starts_evaluation("Skill", Some(&skill), &names()));
    let short = serde_json::json!({"skill": "t-eval"});
    assert!(call_starts_evaluation("Skill", Some(&short), &names()));
    let namespaced = serde_json::json!({"skill": "user:my-eval"});
    assert!(call_starts_evaluation("Skill", Some(&namespaced), &names()));
    let other = serde_json::json!({"skill": "my-brief"});
    assert!(!call_starts_evaluation("Skill", Some(&other), &names()));
    let slash = serde_json::json!({"command": "/thor-eval"});
    assert!(call_starts_evaluation("SlashCommand", Some(&slash), &names()));
    assert!(!call_starts_evaluation("Read", Some(&skill), &names()));
}

/// Both built-in names, plus the owner's own name listed beside the store.
#[test]
fn both_built_in_names_and_a_listed_one_open_the_routine() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert_eq!(command_names(&db), vec!["thor-eval".to_string(), "t-eval".to_string()], "nothing listed, the two built-in names");
    std::fs::write(extra_names_path(&db), "/my-eval\n\n/t-eval\n").unwrap();
    assert_eq!(command_names(&db), vec!["thor-eval".to_string(), "t-eval".to_string(), "my-eval".to_string()]);
}

fn store_with_events(dir: &Path, n: usize) -> (PathBuf, EventStore) {
    let db = dir.join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    for _ in 0..n {
        store.append_event("x", "x", "hook", EventKind::ItemServed, "some-id", None, "{}").unwrap();
    }
    (db, store)
}

fn start_records(store: &EventStore) -> Vec<thor_core::event_store::Event> {
    store
        .get_all_events()
        .unwrap()
        .into_iter()
        .filter(|e| e.entity_id.starts_with(model::store::EVALUATION_START_PREFIX))
        .collect()
}

/// A fresh start is ONE record on the log, by `eval-machine`, in the
/// evaluating session, at the log's tip - written in two events: the
/// start, then the batch record once THOR's pass has run.
#[test]
fn a_start_is_one_record_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let started = start(&db, &mut store, "sess", "Acme Demo", "skill").unwrap();
    assert!(started.fresh);
    assert_eq!(started.start.frozen.started_seq, 3);
    assert_eq!(started.start.id, "evaluation-start-acme-demo-3");
    assert!(started.start.frozen.decided(), "the batch record is written before `start` returns");
    let records = start_records(&store);
    assert_eq!(records.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![EventKind::FactCreated, EventKind::FactRevised], "{records:?}");
    assert!(records.iter().all(|e| e.entity_id == started.start.id), "both on the one record");
    assert_eq!((records[0].actor.as_str(), records[0].session_id.as_str()), ("eval-machine", "sess"));
    assert_eq!((records[1].actor.as_str(), records[1].session_id.as_str()), ("eval-machine", "sess"));
    let item = model::store::show(&store, "evaluation-start-acme-demo-3").unwrap();
    assert_eq!(item.kind, Kind::Report);
    assert_eq!(item.tags, vec![model::store::EVALUATION_START_TAG.to_string()]);
    assert!(item.text.contains("[THOR] The evaluation of 'Acme Demo' started at log position 3"), "{}", item.text);
}

/// A second start signal - the Stop hook asking again on the next turn,
/// the command typed again - never moves the start and writes nothing.
#[test]
fn a_second_start_keeps_the_first_start() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let first = start(&db, &mut store, "sess", "p", "skill").unwrap();
    store.append_event("x", "x", "hook", EventKind::ItemServed, "some-id", None, "{}").unwrap();
    let again = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    assert!(!again.fresh);
    assert_eq!(again.start, first.start, "the start never moves while the evaluation is open");
    assert_eq!(start_records(&store).len(), 2, "no second record: still the start and its batch record");
    // "sess" is active (its start is a minute old), so another session starts none beside it.
    assert_eq!(start(&db, &mut store, "other-sess", "p", "skill"), None, "another session starts none beside it");
    assert_eq!(start_records(&store).len(), 2, "nothing written for the refused start");
}

/// Work that runs past the end of the start is not waited for,
/// and work that finishes before it is returned as it is.
#[test]
fn a_pass_that_runs_past_the_end_is_not_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let began = try_begin_until(&db, &mut store, "sess", "p", "skill", None, None).unwrap();
    assert!(!began.start.frozen.decided(), "a begun start has no batch yet");

    // The slow pass cannot finish until released: an empty answer proves the caller came back first.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let none = run_bounded(&db, began.start.clone(), Instant::now() + Duration::from_millis(300), move |_, start| {
        let _ = held.recv_timeout(Duration::from_secs(20));
        start
    });
    assert!(none.is_none(), "the limit came first: nothing comes back");
    let _ = release.send(());

    let quick = run_bounded(&db, began.start.clone(), Instant::now() + Duration::from_secs(30), |_, start| start);
    assert_eq!(quick, Some(began.start), "an answer in time comes back");
}

/// The bounded pass writes through a connection of its own and the caller reads the record
/// back: the start is decided, exactly as `decide` leaves it.
#[test]
fn a_pass_inside_its_limit_leaves_the_start_decided() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let began = try_begin_until(&db, &mut store, "sess", "p", "skill", None, Some(Instant::now() + Duration::from_secs(60))).unwrap();
    let decided = decide_by(&mut store, began.start, Instant::now() + Duration::from_secs(60));
    assert!(decided.frozen.decided());
    let read_back = open_evaluation(&store, "sess", "p").unwrap();
    assert!(read_back.frozen.decided(), "the batch record is on the log");
    assert_eq!(start_records(&store).len(), 2, "the start and its batch record, nothing more");
}

/// A project's served item, fired `n` times in `session` at `at` (unix),
/// on `trigger` - assistant deliveries, the ones the judgement list counts.
/// `n` firings in `n` sessions (the debt counts a fact once per session,
/// `session` first, then "<session>-1"...
fn fire(store: &mut EventStore, session: &str, id: &str, n: usize, at: i64, trigger: Option<&str>) {
    let at = crate::time::iso8601_from_unix(at);
    for i in 0..n {
        crate::deliver::record_delivery_with_trigger(
            store,
            &crate::deliver::nth_session(session, i),
            session,
            crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
            &at,
            &[id.to_string()],
            trigger,
        );
    }
}

/// `n` firings, all in `session` itself - for what a session saw fire
/// there - and `PADDING` other sessions that fired it too, so it is owed.
fn fire_here(store: &mut EventStore, session: &str, id: &str, n: usize, at: i64, trigger: Option<&str>) {
    let at = crate::time::iso8601_from_unix(at);
    for _ in 0..n {
        crate::deliver::record_delivery_with_trigger(
            store,
            session,
            session,
            crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
            &at,
            &[id.to_string()],
            trigger,
        );
    }
}

/// 40 other sessions that fired `id` once each: it is owed a verdict.
fn pad(store: &mut EventStore, id: &str, at: i64) {
    fire(store, "pad", id, model::store::JUDGEMENT_DEBT_AFTER, at, None);
}

/// A decided rule of project "p" (a note), so the machine pass leaves it.
fn noted_rule(store: &mut EventStore, id: &str, binding: model::item::Binding) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("fixture rule {id} of project p"),
        bindings: vec![binding],
        severity: None,
        project: Some("p".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture rule turns out to be wrong".to_string()),
        check: None,
    };
    model::store::declare(store, "fixture", "fixture", "fixture", &item).unwrap();
    crate::teeth::fixture::decide(store, id);
}

/// Two sessions never evaluate one project at once: a second session's start is refused
/// while the first one's session is active - whatever the first start's
/// age - and the refusal names that session and how long it has been
/// quiet.
#[test]
fn a_second_session_starts_no_evaluation_beside_an_active_one() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 2);
    let now = crate::time::now_unix();
    noted_rule(&mut store, "fx-rule", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "make".to_string() });
    // A's evaluation started 90 minutes ago, and A worked a minute ago.
    let a = crate::attest::fixture::quiet_start_at(&mut store, "sess-a", "p", now - 90 * 60);
    fire(&mut store, "sess-a", "fx-rule", 1, now - 60, Some("make all"));
    assert_eq!(start(&db, &mut store, "sess-b", "p", "stop-ask"), None, "B starts nothing beside A's evaluation");
    match try_start(&db, &mut store, "sess-b", "p", "stop-ask") {
        Err(StartRefused::RunningElsewhere { start, idle_minutes }) => {
            assert_eq!(start.id, a.id);
            assert!(idle_minutes <= 2, "{idle_minutes}");
            let note = running_elsewhere_note(&start, idle_minutes);
            assert!(note.contains("is running in session sess-a") && note.contains("since its last activity"), "{note}");
        }
        other => panic!("{other:?}"),
    }
    assert!(still_open(&store, &a), "A's evaluation stands");
}

/// Once the running evaluation's session
/// has been quiet for 30 minutes, a new start takes over - the old one is
/// closed as SUPERSEDED, never voided for the work it did.
#[test]
fn a_quiet_sessions_evaluation_is_superseded_never_voided() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 2);
    let now = crate::time::now_unix();
    noted_rule(&mut store, "fx-rule", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "make".to_string() });
    let a = crate::attest::fixture::quiet_start_at(&mut store, "sess-a", "p", now - 3 * 3600);
    fire(&mut store, "sess-a", "fx-rule", 1, now - 45 * 60, Some("make all"));
    let b = start(&db, &mut store, "sess-b", "p", "stop-ask").expect("B takes the evaluation over");
    assert!(b.fresh);
    let a_now = model::store::evaluation_starts_of_session(&store, "sess-a").into_iter().find(|s| s.id == a.id).unwrap();
    assert!(!still_open(&store, &a_now), "A's evaluation is no longer the one running");
    assert_eq!(a_now.frozen.void, None, "superseded, never voided for the work it did");
    assert!(model::store::show(&store, &a.id).unwrap().text.contains("THIS EVALUATION WAS SUPERSEDED"));
}

/// An owed rule written straight into the log (the write gate would ask a
/// heavy rule for a tooth, which is what it lacks), in `project`.
fn owed_rule(store: &mut EventStore, id: &str, project: Option<&str>) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("a heavy fixture rule {id}"),
        bindings: vec![model::item::Binding::Moment(intent::Action::Commit)],
        severity: Some(model::item::Severity::Irreversible),
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("it stops being true".to_string()),
        check: None,
    };
    let body = serde_json::to_string(&item).unwrap();
    store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
}

/// The TEETH sentence says how many of the rules tried have no project instead of counting
/// them as "old rule(s) of this project", and the parts add up to the whole.
#[test]
fn the_teeth_sentence_counts_the_rules_with_no_project_apart() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    owed_rule(&mut store, "own-rule-a", Some("p"));
    owed_rule(&mut store, "own-rule-b", Some("p"));
    owed_rule(&mut store, "global-rule", None);
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    let machine = started.start.frozen.machine.clone().expect("decided");
    assert_eq!((machine.items.len(), machine.projectless), (3, 1), "{machine:?}");
    let note = start_note(&started.start);
    assert!(
        note.contains("THOR tried 2 old rule(s) of this project and 1 with no project (3 in all) itself"),
        "{note}"
    );
}

/// With no projectless rule among them the sentence is as it always was,
/// and a record written before the count existed reads as 0.
#[test]
fn the_teeth_sentence_is_unchanged_when_every_rule_tried_has_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    owed_rule(&mut store, "own-rule-a", Some("p"));
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    assert!(start_note(&started.start).contains("THOR tried 1 old rule(s) of this project itself"));
    let old: model::store::MachinePass = serde_json::from_str("{\"bites\":1}").unwrap();
    assert_eq!(old.projectless, 0);
}

/// Each judgement item carries this session's last distinct places where it fired,
/// the part around its own anchor first.
#[test]
fn the_start_note_shows_where_each_item_fired_in_this_session() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    let now = crate::time::now_unix();
    noted_rule(&mut store, "fx-fired", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() });
    pad(&mut store, "fx-fired", now - 900);
    fire_here(&mut store, "sess", "fx-fired", 30, now - 600, Some("git push origin main"));
    fire_here(&mut store, "sess", "fx-fired", 10, now - 300, Some("git push --tags"));
    fire_here(&mut store, "other", "fx-fired", 5, now - 200, Some("git push elsewhere"));
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    assert_eq!(started.start.frozen.judgement, vec!["fx-fired".to_string()]);
    let note = start_note(&started.start);
    assert!(
        note.contains("fired here 40 time(s); last at: 'git push --tags' | 'git push origin main'"),
        "the places this session saw it fire, newest first: {note}"
    );
    assert!(!note.contains("git push elsewhere"), "another session's firing is not this one's: {note}");
}

/// A firing from a typed prompt was shown as "(prompt) ram" only, which a
/// session after a context summary could not judge. The place now carries
/// a short excerpt of the prompt around the matched word, with secrets
/// blanked the way the real-call record blanks them.
#[test]
fn a_prompt_firing_in_the_start_note_carries_a_short_blanked_excerpt_of_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    let now = crate::time::now_unix();
    noted_rule(&mut store, "fx-prompted", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "ram".to_string() });
    pad(&mut store, "fx-prompted", now - 900);
    fire_here(&mut store, "sess", "fx-prompted", 40, now - 600, Some("(prompt) ram"));
    let prompt = format!(
        "{} how much RAM does the printer board have? password=hunter2hunter2 {}",
        "background words ".repeat(12),
        "and more trailing words ".repeat(12)
    );
    crate::corpus::record_reply(&db, &crate::corpus::reply_row(&crate::corpus::ReplyJudged { t: now - 500, session: "sess", subagent: false, owner_reads: false, cwd: "/work", reply: "a reply", prompt: &prompt, commands: &[], held: false, warn: false, why: "" }));
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    let note = start_note(&started.start);
    let line = note.lines().find(|l| l.contains("(prompt) ram")).expect("the place is listed");
    assert!(line.contains("how much RAM does the printer board have?"), "{line}");
    assert!(!line.contains("hunter2"), "a secret is blanked before it is kept: {line}");
    let quoted = line.split('"').nth(1).expect("the excerpt is quoted");
    assert!(quoted.chars().count() <= super::PROMPT_EXCERPT_CHARS + 6, "short: {quoted}");
    // THE OWNER'S WORDS STAY OUT OF EVERY LOG EVENT: not the start record,
    // not the frozen place, not the stored note.
    for event in store.events_since(0).unwrap() {
        assert!(!event.body.contains("how much RAM does the printer board"), "an event carries the prompt: {}", event.entity_id);
    }
    // Read back later, the excerpt is rendered again from the record.
    let reopened = open_evaluation(&store, "sess", "p").unwrap();
    assert!(start_note(&reopened).contains("how much RAM does the printer board have?"));
    // Once the replies record is pruned, nothing extra is shown.
    std::fs::remove_file(crate::corpus::replies_path(&db)).unwrap();
    let pruned = open_evaluation(&store, "sess", "p").unwrap();
    let note = start_note(&pruned);
    assert!(note.contains("(prompt) ram") && !note.contains("how much RAM"), "{note}");
}

/// An evaluation started by an older build carries no frozen places; the
/// places are computed at read time from the log, the same way the
/// start freezes them.
#[test]
fn a_start_from_an_older_build_shows_where_each_item_fired_at_read_time() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    let now = crate::time::now_unix();
    noted_rule(&mut store, "fx-old", model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() });
    pad(&mut store, "fx-old", now - 900);
    fire_here(&mut store, "sess", "fx-old", 40, now - 600, Some("git push origin main"));
    let mut frozen = model::store::frozen_now(&store, "sess", "p", "stop-ask", now).unwrap();
    assert_eq!(frozen.judgement, vec!["fx-old".to_string()]);
    // What an older build wrote: no places at all.
    frozen.fired.clear();
    let id = model::store::evaluation_start_id("p", frozen.started_seq);
    let item = Item {
        id: id.clone(),
        kind: Kind::Report,
        text: render_start_note(&id, &frozen),
        bindings: vec![],
        severity: None,
        project: Some("p".to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    model::store::record_evaluation_start(&mut store, eval_machine(), &item, &frozen).unwrap();
    let again = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    assert!(!again.fresh, "the open evaluation is kept");
    let note = start_note(&again.start);
    assert!(note.contains("fired here 40 time(s); last at: 'git push origin main'"), "{note}");
    assert!(!note.contains("was not recorded"), "{note}");
}

/// The list stays bounded: however many items owe a verdict, the start
/// freezes and shows a quarter of them, at least `EVALUATION_JUDGEMENT_LIST_MIN`
/// and at most `EVALUATION_JUDGEMENT_LIST_MAX` (the most-served first, here
/// all equal so by id), and says how many still wait.
#[test]
fn a_long_judgement_list_is_cut_to_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    let now = crate::time::now_unix();
    let n = model::store::EVALUATION_JUDGEMENT_LIST_MIN + 4;
    for i in 0..n {
        let id = format!("fx-long-{i:02}");
        noted_rule(&mut store, &id, model::item::Binding::Target { kind: model::item::TargetKind::Command, value: format!("make t{i}") });
        pad(&mut store, &id, now - 900);
        fire_here(&mut store, "sess", &id, 39, now - 600, Some(&format!("make t{i} --old")));
        fire_here(&mut store, "sess", &id, 1, now - 300, Some(&format!("make t{i} --new")));
    }
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    let cap = model::store::judgement_list_cap(n);
    assert_eq!(cap, model::store::EVALUATION_JUDGEMENT_LIST_MIN, "a small backlog is listed at the minimum");
    let expected: Vec<String> = (0..cap).map(|i| format!("fx-long-{i:02}")).collect();
    assert_eq!(started.start.frozen.judgement, expected, "{n} owed, the first {cap} by id are frozen");
    assert_eq!(started.start.frozen.judgement_later, n - cap);
    let note = start_note(&started.start);
    assert!(
        note.contains(&format!(
            "a quarter of what could be listed - at least {} and at most {} per evaluation",
            model::store::EVALUATION_JUDGEMENT_LIST_MIN,
            model::store::EVALUATION_JUDGEMENT_LIST_MAX
        )),
        "{note}"
    );
    assert!(note.contains(&format!("{} more wait for the next evaluation", n - cap)), "the start note says how many still wait: {note}");
    assert!(note.contains("fired here 40 time(s); last at: 'make t0 --new' | 'make t0 --old'"), "{note}");
    assert!(!note.contains(&format!("fx-long-{cap:02}")), "the first owed item past the cap is not on this evaluation's list: {note}");
}

/// File a report for `session`'s open evaluation of "p" the way Claude
/// Code files one (`crate::attest::fixture::attested_filing`), with the
/// session's transcript under `root`.
fn file_report(store: &mut EventStore, root: &Path, session: &str, id: &str, text: &str) {
    let report = Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: Some("p".to_string()),
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    crate::attest::fixture::attested_filing(store, root, session, &report, &format!("toolu_{id}")).unwrap();
}

/// Only the evaluation's OWN report closes it: a report another session
/// files for the same project in parallel must not restart this one.
#[test]
fn only_its_own_filed_report_closes_an_evaluation() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let first = start(&db, &mut store, "sess", "p", "skill").unwrap();

    file_report(&mut store, dir.path(), "other", "eval-p-other", "Another session reviewed the quoter rules today.");
    assert!(still_open(&store, &first.start), "a parallel report closes nothing");
    assert_eq!(start(&db, &mut store, "sess", "p", "stop-ask").unwrap().start, first.start);

    file_report(&mut store, dir.path(), "sess", "eval-p-mine", "This session settled its batch and judged its list.");
    assert!(!still_open(&store, &first.start), "its own filed report closes it");
    let next = start(&db, &mut store, "sess", "p", "skill").unwrap();
    assert!(next.fresh && next.start.frozen.started_seq > first.start.frozen.started_seq, "{next:?}");
}

/// Correcting a report filed BEFORE the start is not a filing: the
/// evaluation stays open.
#[test]
fn a_typo_fix_of_an_earlier_report_closes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    file_report(&mut store, dir.path(), "sess", "eval-p-earlier", "Last week this session settled its batch and its list.");
    let started = start(&db, &mut store, "sess", "p", "command").unwrap();
    assert!(started.fresh);

    let filed = model::store::show(&store, "eval-p-earlier").unwrap();
    let mut fixed = filed.clone();
    // Below the machine section THOR wrote: the only part a revise may
    // change.
    fixed.text = filed.text.replace("its batch and its list.", "its batch and its whole list.");
    assert_ne!(fixed.text, filed.text, "fixture sanity");
    model::store::revise(&mut store, "sess", "l", "a", &filed, &fixed).unwrap();
    assert!(still_open(&store, &started.start), "a correction of an older report files nothing");
}

/// An evaluation abandoned for longer than the open window is closed: the
/// next signal starts a fresh one.
#[test]
fn an_evaluation_older_than_its_window_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (_db, mut store) = store_with_events(dir.path(), 2);
    let mut frozen = model::store::frozen_now(&store, "sess", "p", "skill", 1_000).unwrap();
    frozen.started_unix = crate::time::now_unix() - (model::store::EVALUATION_OPEN_HOURS * 3600 + 60);
    let item = Item {
        id: model::store::evaluation_start_id("p", frozen.started_seq),
        kind: Kind::Report,
        text: "an old start".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("p".to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    model::store::record_evaluation_start(&mut store, SystemActor::new(model::store::EVAL_MACHINE_ACTOR), &item, &frozen).unwrap();
    assert_eq!(open_evaluation(&store, "sess", "p"), None, "too old to be the one running");
}

/// The note names exactly what the record froze.
#[test]
fn the_note_names_the_lists_the_record_froze() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 1);
    let started = start(&db, &mut store, "sess", "p", "command").unwrap();
    let note = start_note(&started.start);
    let stored = model::store::show(&store, &started.start.id).unwrap();
    assert_eq!(note, stored.text, "the record's text is the note");
    assert!(note.contains("1. JUDGEMENT - no item that fired in this session, or in another session of this project, owes a verdict"), "{note}");
    assert!(note.contains("2. TEETH - no rule"), "{note}");
    assert!(note.contains("4. OPEN POINTS - none."), "{note}");
}

/// The retired handover sidecar is deleted, and a planted one changes
/// nothing: nothing reads it.
#[test]
fn the_retired_handover_sidecar_is_deleted_and_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 2);
    let planted = serde_json::json!({
        "evaluations": [{"session_id": "sess", "project": "p", "started_seq": 1, "started_unix": crate::time::now_unix(), "started_by": "skill"}],
        "filings": [],
    });
    std::fs::write(retired_handover_path(&db), planted.to_string()).unwrap();
    assert_eq!(open_evaluation(&store, "sess", "p"), None, "a planted sidecar opens nothing");
    let started = start(&db, &mut store, "sess", "p", "skill").unwrap();
    assert!(started.fresh && started.start.frozen.started_seq == 2, "the start is the log's own: {started:?}");
    retire_handover_sidecar(&db);
    assert!(!retired_handover_path(&db).exists());
}

/// An evaluation whose list was changed behind it is closed as
/// void by eval-machine - once - and the next start signal of the session
/// writes a fresh start with a fresh list, never the void one again.
#[test]
fn a_void_evaluation_is_closed_and_the_next_start_is_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 4);
    let started = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    let outside = model::store::FrozenVoid {
        id: "some-id".to_string(),
        seq: 3,
        door: "written by 'cli' with no stamp of THOR's tool server".to_string(),
    };
    let void = super::void(&mut store, &started.start, &outside).expect("closed");
    assert_eq!(void.frozen.void.as_ref(), Some(&outside));
    assert!(!still_open(&store, &void), "a void evaluation is not the one running");
    assert_eq!(open_evaluation(&store, "sess", "p"), None);
    let records = start_records(&store);
    assert_eq!(records.len(), 3, "start, batch record, void mark: {records:?}");
    assert!(records.iter().all(|e| e.actor == "eval-machine" && e.session_id == "sess"));
    assert_eq!(super::void(&mut store, &started.start, &outside), Some(void.clone()), "voided once");
    assert_eq!(start_records(&store).len(), 3);
    assert!(resume(&mut store, "sess").is_empty(), "nothing to resume in a void evaluation");

    let fresh = start(&db, &mut store, "sess", "p", "stop-ask").unwrap();
    assert!(fresh.fresh, "the next signal starts a fresh evaluation: {fresh:?}");
    assert_ne!(fresh.start.id, started.start.id);
    assert!(fresh.start.frozen.started_seq > started.start.frozen.started_seq);
}

/// An evaluation with nothing on its lists says so in its first line, in
/// the start note and in the Stop ask, gives the one call that files the
/// report, and says the routine file need not be read. With anything on a
/// list the line is absent.
#[test]
fn an_evaluation_with_empty_lists_says_so_first_and_gives_the_filing_call() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
    let frozen = &started.start.frozen;
    assert!(nothing_to_do(frozen), "fixture sanity: an empty store has nothing to do");
    let line = nothing_to_do_line(frozen).expect("the line");
    for part in [
        "NOTHING IS ON THIS EVALUATION'S LISTS",
        "do not have to read the routine file",
        "mcp__thor__remember(id: \"eval-Acme Demo-",
        "kind: \"report\"",
        "project: \"Acme Demo\"",
        "tags: [\"evaluation-report\"]",
        "one or two plain sentences",
        "THOR writes the machine section",
        "the turn cannot end until a report that counts is on file",
    ] {
        assert!(line.contains(part), "missing {part:?} in {line}");
    }
    let note = start_note(&started.start);
    assert!(note.starts_with(&line), "the start note opens with it: {note}");
    let ask = ask_with_note("[THOR] The ask.", &started.start);
    assert!(ask.starts_with(&line), "the Stop ask opens with it: {ask}");
    assert_eq!(ask.matches("NOTHING IS ON THIS EVALUATION'S LISTS").count(), 1, "said once: {ask}");
    assert!(ask.contains("[THOR] The ask.") && ask.contains("1. JUDGEMENT"), "the ask and the lists stay: {ask}");

    // Anything on a list takes the line away.
    let mut judged = frozen.clone();
    judged.judgement.push("some-rule".to_string());
    assert!(nothing_to_do_line(&judged).is_none());
    assert!(!start_note_after(&EvaluationStart { frozen: judged.clone(), ..started.start.clone() }, 0).contains("NOTHING IS ON"));
    let mut crowded = frozen.clone();
    crowded.open_points.push("legacy-point".to_string());
    assert!(!nothing_to_do(&crowded));
    let mut undecided = frozen.clone();
    undecided.batch = None;
    assert!(!nothing_to_do(&undecided), "while THOR is still deciding nothing is claimed");
}

/// A SHORT evaluation (only judgement, pinned re-read and/or owner messages
/// on its lists) carries the complete steps and no instruction to read the
/// routine file; any other list item keeps that instruction.
#[test]
fn a_short_evaluation_carries_the_steps_and_any_other_list_keeps_the_routine() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
    let ask = "[THOR] Due. Run the THOR evaluation before you finish: read '/x/thor-eval.md' and do what it says. \
               The owner can type /thor-eval to run it. A turn cannot end until the report is filed.";
    let with = |frozen: Frozen| ask_with_note(ask, &EvaluationStart { frozen, ..started.start.clone() });

    let mut judged = started.start.frozen.clone();
    judged.judgement.push("some-rule".to_string());
    assert!(short_evaluation(&judged));
    let text = with(judged.clone());
    for part in [
        "THIS EVALUATION IS SHORT",
        "do not have to read the routine file",
        "mcp__thor__get(id: \"<id>\", fired: true)",
        "mcp__thor__mark(id: \"<id>\", noise: true)",
        "End the turn once",
        "mcp__thor__remember(id: \"eval-Acme Demo-",
        "tags: [\"evaluation-report\"]",
    ] {
        assert!(text.contains(part), "missing {part:?} in {text}");
    }
    assert!(!text.contains("thor-eval.md") && !text.contains("do what it says"), "no routine instruction: {text}");
    assert!(text.contains("A turn cannot end"), "the rest of the ask stays: {text}");

    let mut pinned = started.start.frozen.clone();
    pinned.reread.push("pinned-note".to_string());
    assert!(short_evaluation_line(&pinned).unwrap().contains("Never unpin it"));

    for other in [
        |f: &mut Frozen| f.open_points.push("legacy-point".to_string()),
        |f: &mut Frozen| f.batch = Some(vec!["a-rule".to_string()]),
    ] {
        let mut frozen = judged.clone();
        other(&mut frozen);
        assert!(!short_evaluation(&frozen));
        let text = with(frozen);
        assert!(text.contains("read '/x/thor-eval.md' and do what it says"), "the routine stays: {text}");
        assert!(!text.contains("THIS EVALUATION IS SHORT"));
    }
    assert!(!short_evaluation(&started.start.frozen), "an empty evaluation is the other short path");
}

/// The short path asks the question the routine asks, with the format and
/// the example the filing refusal quotes.
#[test]
fn the_short_evaluation_line_asks_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let started = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
    let mut judged = started.start.frozen.clone();
    judged.judgement.push("some-rule".to_string());
    let line = short_evaluation_line(&judged).expect("a short evaluation");
    for part in [
        "what would you change about THOR, from what happened in this project?",
        model::store::THOR_CHANGE_FORMAT,
        model::store::THOR_CHANGE_EXAMPLE,
        "THOR-CHANGE: none",
        "one-off",
    ] {
        assert!(line.contains(part), "missing {part:?} in {line}");
    }
    assert!(nothing_to_do_line(&started.start.frozen).is_some_and(|l| !l.contains("THOR-CHANGE")), "the nothing-to-do path asks nothing");
}

/// A second evaluation of a project on the same day is told the first FREE report id.
#[test]
fn a_second_evaluation_on_the_same_day_is_told_the_next_free_report_id() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut store) = store_with_events(dir.path(), 3);
    let first = start(&db, &mut store, "sess", "Acme Demo", "stop-ask").unwrap();
    let date = started_on(&first.start.frozen);
    let plain = format!("eval-Acme Demo-{date}");
    assert_eq!(first.start.frozen.report_id, plain);
    let line = nothing_to_do_line(&first.start.frozen).expect("the line");
    assert!(line.contains(&format!("id: \"{plain}\",")), "{line}");

    // The first evaluation's report now holds that id.
    let earlier = Item {
        id: plain.clone(),
        kind: Kind::Report,
        text: "the first evaluation of the day".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("Acme Demo".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    model::store::declare(&mut store, "fixture", "fixture", "fixture", &earlier).unwrap();
    assert_eq!(free_report_id_now(&store, &first.start.frozen), format!("{plain}-2"), "the Stop names the free one");

    let mut second = model::store::frozen_now(&store, "sess-2", "Acme Demo", "stop-ask", first.start.frozen.started_unix).unwrap();
    second.report_id = model::store::free_evaluation_report_id(&store, "Acme Demo", &started_on(&second));
    second.batch = Some(vec![]);
    second.a4_list = Some(vec![]);
    second.machine = Some(model::store::MachinePass::default());
    let line = nothing_to_do_line(&second).expect("the line");
    assert!(line.contains(&format!("id: \"{plain}-2\",")) && !line.contains(&format!("id: \"{plain}\",")), "{line}");

    // A record written before the field existed names the plain id.
    second.report_id.clear();
    assert!(nothing_to_do_line(&second).unwrap().contains(&format!("id: \"{plain}\",")));
}

/// An item that fired in another session only at its session start, or on a typed prompt, says what to judge.
#[test]
fn an_item_that_fired_elsewhere_at_session_start_or_on_a_prompt_says_what_to_judge() {
    let place = |trigger: &str| model::store::Firings {
        count: 3,
        triggers: vec![trigger.to_string()],
        elsewhere: true,
        last_date: Some("2026-11-17".to_string()),
        sessions: vec!["abcd1234".to_string()],
        ..Default::default()
    };
    let line = fired_line(Some(&place("session start")), 3);
    assert!(line.contains("fired only in another session of this project: 3 time(s), last on 2026-11-17"), "{line}");
    assert!(line.contains("shown as a standing rule at the start of that session"), "{line}");
    assert!(line.contains("whether it still belongs at EVERY session start"), "{line}");
    assert!(line.contains("no other session is needed") && line.contains("mark it as noise if it should not be pinned"), "{line}");

    let mut prompted = place("(prompt) ram, board");
    let bare = fired_line(Some(&prompted), 3);
    assert!(bare.contains("words 'ram, board' of it reached this item") && bare.contains("no longer on record"), "{bare}");
    prompted.excerpts = vec![Some("how much RAM does the board have?".to_string())];
    let quoted = fired_line(Some(&prompted), 3);
    assert!(quoted.contains("\"how much RAM does the board have?\"") && quoted.contains("quoted above"), "{quoted}");

    let other = fired_line(Some(&place("git push origin main")), 3);
    assert!(other.contains("If this place is not enough to judge it, skip it with the not-judgeable tag"), "{other}");
}
