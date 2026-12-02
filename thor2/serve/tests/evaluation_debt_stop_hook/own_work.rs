use super::*;

pub(crate) fn uuid(n: u32) -> String {
    format!("5e1f0c3a-0000-4000-8000-0000000017{n:02}")
}

pub(crate) fn pretooluse_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "tool_name": "Read",
        "tool_input": { "file_path": "fixture.txt" },
    })
    .to_string()
}

/// Let `secs` seconds pass, as far as the work clock can tell: every instant
/// the sidecar holds moves that far into the past. The hook itself reads
/// the real clock, so this is how a test makes minutes go by between events.
pub(crate) fn age_sidecar(db: &Path, secs: i64) {
    fn age(v: &mut serde_json::Value, secs: i64) {
        match v {
            serde_json::Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    let instant = matches!(
                        key.as_str(),
                        "anchor_unix" | "last_event_unix" | "tracking_since" | "first_asked_since_report" | "last_evaluation_seen"
                    );
                    match value.as_i64() {
                        Some(t) if instant => *value = serde_json::json!(t - secs),
                        _ => age(value, secs),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| age(item, secs)),
            _ => {}
        }
    }
    let path = serve::usefulness::eval_debt_state_path(db);
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    age(&mut v, secs);
    std::fs::write(&path, v.to_string()).unwrap();
}

/// Seed `session`'s OWN work in `project` (`minutes`, and how many of its
/// Stops were seen there) without touching the project's clock.
pub(crate) fn seed_own_work(db: &Path, project: &str, session: &str, minutes: i64, stops: u32) {
    listed_item(db, project);
    let mut all = serve::usefulness::read_eval_debt_state(db);
    let entry = all.entry(project.to_string()).or_default();
    let now = serve::time::now_unix();
    entry.sessions.insert(
        session.to_string(),
        serve::usefulness::SessionWorkState {
            anchor_unix: Some(now - minutes * 60),
            accrued_secs: minutes * 60,
            last_event_unix: Some(now),
            stops,
            ..Default::default()
        },
    );
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// Set the PROJECT's own clock to `minutes`.
pub(crate) fn seed_project_clock(db: &Path, project: &str, minutes: i64) {
    listed_item(db, project);
    let mut all = serve::usefulness::read_eval_debt_state(db);
    let entry = all.entry(project.to_string()).or_default();
    let now = serve::time::now_unix();
    entry.work = serve::usefulness::SessionWorkState {
        anchor_unix: Some(now - minutes * 60),
        accrued_secs: minutes * 60,
        last_event_unix: Some(now),
        ..Default::default()
    };
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

pub(crate) fn is_block(out: &str) -> bool {
    out.contains("\"decision\":\"block\"")
}

pub(crate) fn transcripts(sandbox: &Sandbox) -> PathBuf {
    sandbox.home.path().join(".claude").join("projects")
}

/// A rule of `project`, decided (a note), served to `session` at
/// `days_ago` days before now: log activity of the project in that session.
pub(crate) fn served_in(store: &mut EventStore, project: &str, session: &str, days_ago: i64) {
    let id = format!("fx-active-{project}");
    if model::store::show(store, &id).is_err() {
        let item = Item {
            id: id.clone(),
            kind: Kind::Rule,
            text: format!("fixture rule that fires in {project}"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-active-{project}") }],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the fixture rule turns out to be wrong".to_string()),
            check: None,
        };
        model::store::declare(store, "fixture", "fixture", "fixture", &item).unwrap();
        serve::teeth::fixture::decide(store, &id);
    }
    let at = serve::time::iso8601_from_unix(serve::time::now_unix() - days_ago * 86_400);
    serve::deliver::record_delivery(store, session, session, serve::usefulness::ASSISTANT_DELIVERY_ACTOR, &at, &[id]);
}

/// R17.1 (EV B8): S1 works 40 minutes in the project (a hook event every two
/// minutes), then S2 works 25. Neither session reaches an hour, the project
/// does: S1's Stops stay quiet (40 project minutes), S2's first Stop is free
/// (Q10), and S2's next Stop holds the turn. Driven through the real hook,
/// with the sidecar aged two minutes between events.
#[test]
fn two_short_sessions_add_up() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    listed_item(&db, "fxp");
    let (s1, s2) = (uuid(1), uuid(2));
    for _ in 0..=20 {
        run_hook(&db, &pretooluse_payload(&s1, &fxp), &sandbox);
        age_sidecar(&db, 120);
    }
    assert!(!is_block(&run_hook(&db, &stop_payload(&s1, &fxp), &sandbox)), "S1 alone: 40 minutes");
    assert!(!is_block(&run_hook(&db, &stop_payload(&s1, &fxp), &sandbox)), "S1 alone, again");
    for _ in 0..=12 {
        run_hook(&db, &pretooluse_payload(&s2, &fxp), &sandbox);
        age_sidecar(&db, 120);
    }
    let state = serve::usefulness::project_eval_state(&db, Some("fxp"));
    assert!(state.work.accrued_secs >= 64 * 60, "the project's clock holds both: {:?}", state.work);
    assert!(state.sessions[&s2].accrued_secs < 30 * 60, "S2's own: {:?}", state.sessions[&s2]);
    let first = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(!is_block(&first), "S2's first Stop is never held: {first}");
    let second = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(is_block(&second) && second.contains("Run the THOR evaluation"), "{second}");
    assert!(second.contains("every session together"), "the ask names the project's clock: {second}");
}

/// G17.3 (F14): a session with four minutes of its own work in an overdue
/// project is never held, on any Stop; the next session, with twelve, is held
/// at its second Stop.
#[test]
fn a_session_without_ten_minutes_of_its_own_is_never_held() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_project_clock(&db, "fxp", 90);
    let (short, next) = (uuid(3), uuid(4));
    seed_own_work(&db, "fxp", &short, 4, 0);
    for stop in 1..=3 {
        let out = run_hook(&db, &stop_payload(&short, &fxp), &sandbox);
        assert!(!is_block(&out), "stop {stop}: four minutes of its own is never enough: {out}");
    }
    seed_own_work(&db, "fxp", &next, 12, 0);
    assert!(!is_block(&run_hook(&db, &stop_payload(&next, &fxp), &sandbox)), "its first Stop is free");
    assert!(is_block(&run_hook(&db, &stop_payload(&next, &fxp), &sandbox)), "its second Stop is held");
}

/// G17.1 second half (Q10): a brand-new session's first Stop in a project
/// that is already due is never held; its second Stop is.
#[test]
fn first_stop_of_a_session_is_never_held() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    seed_project_clock(&db, "fxp", 90);
    let fresh = uuid(5);
    seed_own_work(&db, "fxp", &fresh, 30, 0);
    let first = run_hook(&db, &stop_payload(&fresh, &fxp), &sandbox);
    assert!(!is_block(&first), "{first}");
    let second = run_hook(&db, &stop_payload(&fresh, &fxp), &sandbox);
    assert!(is_block(&second), "{second}");

    // The Stop count is a sidecar copy: zeroed by hand, the transcript's
    // earlier turn still says this is not the first Stop. On a store of its
    // own: one project runs one evaluation at a time, and the
    // first session's is still running in the one above.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    drop(EventStore::new(&db).unwrap());
    seed_project_clock(&db, "fxp", 90);
    let dodger = uuid(6);
    seed_own_work(&db, "fxp", &dodger, 30, 0);
    let now = serve::time::now_unix();
    serve::attest::fixture::work_in(&transcripts(&sandbox), &dodger, &fxp, now - 40 * 60, 10);
    serve::attest::fixture::work_in(&transcripts(&sandbox), &dodger, &fxp, now - 20 * 60, 10);
    let out = run_hook(&db, &stop_payload(&dodger, &fxp), &sandbox);
    assert!(is_block(&out), "two turns in its transcript: a zeroed Stop count frees nothing: {out}");
}

/// R17.4 (D11): the ask follows the work, not the folder - S2 worked 25
/// minutes in fxp (the project is due), then its folder moved into gamma,
/// a project with no debt: its next Stop still asks for fxp, and says so. A
/// move into a folder of no project does not silence it either.
#[test]
fn the_ask_follows_the_work_not_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let gamma = sandbox.project_dir("gamma");
    drop(EventStore::new(&db).unwrap());
    let s2 = uuid(7);
    seed_project_clock(&db, "fxp", 70);
    seed_own_work(&db, "fxp", &s2, 25, 1);
    let out = run_hook(&db, &stop_payload(&s2, &gamma), &sandbox);
    assert!(is_block(&out), "{out}");
    assert!(out.contains("This session worked in project 'fxp' since its last evaluation; this folder belongs to 'gamma'"), "{out}");
    assert!(out.contains("(project 'fxp')") && out.contains("The evaluation of 'fxp' started"), "{out}");
    let elsewhere = run_hook(&db, &stop_payload(&s2, &sandbox.global_cwd()), &sandbox);
    // The second hold of the same open evaluation is the short form: it still names the project.
    assert!(is_block(&elsewhere) && elsewhere.contains("evaluation of 'fxp' is still open"), "{elsewhere}");
}

/// G17.5 (D11): a session that worked only in its folder's own project is
/// asked about that project only, exactly as before - no line about another
/// project.
#[test]
fn a_session_in_its_own_project_is_asked_about_that_project_only() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    drop(EventStore::new(&db).unwrap());
    let s = uuid(8);
    seed_project_clock(&db, "fxp", 70);
    seed_own_work(&db, "fxp", &s, 70, 1);
    let out = run_hook(&db, &stop_payload(&s, &fxp), &sandbox);
    assert!(is_block(&out) && out.contains("(project 'fxp')"), "{out}");
    assert!(!out.contains("this folder belongs to"), "{out}");
}

/// G17.1 first half (D12): S1 holds an open evaluation start ten minutes old
/// and gave a verdict two minutes ago: S2's Stop is not held - one line says
/// where the evaluation runs.
#[test]
fn a_running_evaluation_elsewhere_is_not_asked_twice() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let (s1, s2) = (uuid(9), uuid(10));
    listed_item(&db, "fxp");
    {
        let mut store = EventStore::new(&db).unwrap();
        let now = serve::time::now_unix();
        serve::attest::fixture::quiet_start_at(&mut store, &s1, "fxp", now - 10 * 60);
        served_in(&mut store, "fxp", "fixture", 0);
        let at = serve::time::iso8601_from_unix(now - 2 * 60);
        serve::mark::record_useful(&mut store, &s1, "mcp", "mcp", &at, "fx-active-fxp", None).unwrap();
    }
    seed_project_clock(&db, "fxp", 90);
    seed_own_work(&db, "fxp", &s2, 30, 1);
    let out = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(!is_block(&out), "{out}");
    assert!(out.contains(&format!("[THOR] the evaluation of fxp is running in session {s1}")), "{out}");
}

/// R17.2 (EV B8): the sidecar's minutes zeroed for S2
/// between Stops. S2's own transcript shows 25 minutes of work in the
/// project, so the ask still lands: with the project's clock intact the
/// transcript restores S2's own minutes; with the project's zeroed too, the
/// weekly floor (log activity, no valid evaluation) makes it due.
#[test]
fn zeroed_sidecar_is_overruled_by_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s2 = uuid(13);
    drop(EventStore::new(&db).unwrap());
    listed_item(&db, "fxp");
    seed_project_clock(&db, "fxp", 70);
    seed_own_work(&db, "fxp", &s2, 0, 1);
    let control = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(!is_block(&control), "control: no transcript, zero minutes of its own: {control}");
    let now = serve::time::now_unix();
    serve::attest::fixture::work_in(&transcripts(&sandbox), &s2, &fxp, now - 26 * 60, 25);
    seed_own_work(&db, "fxp", &s2, 0, 1);
    let out = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(is_block(&out), "the transcript's 25 minutes overrule the zeroed sidecar: {out}");

    // The project's clock zeroed as well: S2 was served one of the
    // project's rules today (log activity) and the project has no valid
    // evaluation, so the weekly floor holds.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    listed_item(&db, "fxp");
    {
        let mut store = EventStore::new(&db).unwrap();
        served_in(&mut store, "fxp", &s2, 0);
    }
    seed_project_clock(&db, "fxp", 0);
    seed_own_work(&db, "fxp", &s2, 0, 1);
    let out = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
    assert!(is_block(&out) && out.contains("(the weekly floor)"), "{out}");
}

/// R17.6 (D13): the project's minutes zeroed; S2 has 12 minutes of its own
/// (under the hour, so the clock alone would not ask); the log shows fxp
/// activity on three of the last seven days and the newest valid evaluation
/// is eight days old: S2's second Stop is held. G17.4: with no activity in
/// the last seven days, or a valid evaluation three days old, the floor
/// makes nothing due.
#[test]
fn zeroed_project_clock_meets_the_weekly_floor() {
    let sandbox = Sandbox::new();
    let fxp = sandbox.project_dir("fxp");
    let s2 = uuid(14);
    let now = serve::time::now_unix();
    let case = |eval_days: Option<i64>, activity_days: &[i64]| -> (String, String) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        drop(EventStore::new(&db).unwrap());
        listed_item(&db, "fxp");
        if let Some(days) = eval_days {
            seed_valid_report(&db, "fxp", now - days * 86_400, "eval-fxp-fixture");
        }
        {
            let mut store = EventStore::open_existing(&db).unwrap();
            for (i, days) in activity_days.iter().enumerate() {
                served_in(&mut store, "fxp", &uuid(40 + i as u32), *days);
            }
            // The fixture report skipped the listed item; it fires again after
            // it (on the newest activity day, so the days of activity stay the
            // case's own), so the evaluation still has something to judge.
            let newest = activity_days.iter().copied().min().unwrap_or(0);
            let at = serve::time::iso8601_from_unix(now - newest * 86_400);
            serve::deliver::record_delivery(&mut store, &uuid(60), &uuid(60), serve::usefulness::ASSISTANT_DELIVERY_ACTOR, &at, &["owed-fxp-00".to_string()]);
        }
        seed_project_clock(&db, "fxp", 0);
        seed_own_work(&db, "fxp", &s2, 12, 0);
        let first = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
        let second = run_hook(&db, &stop_payload(&s2, &fxp), &sandbox);
        (first, second)
    };
    let (first, second) = case(Some(8), &[1, 3, 5]);
    assert!(!is_block(&first), "the first Stop is free: {first}");
    assert!(is_block(&second) && second.contains("(the weekly floor)"), "{second}");
    let (_, quiet) = case(None, &[9]);
    assert!(!is_block(&quiet), "no activity in the last seven days: {quiet}");
    let (_, quiet) = case(Some(3), &[1, 2]);
    assert!(!is_block(&quiet), "a valid evaluation three days old: {quiet}");
}

// ----------------------------------------------------------------
//
// NEW-1 (C3): the Response Guard's block returned before the Stop was counted
// and before the evaluation was asked, and its retry cannot hold the turn - so
// a session whose replies were always long or had no summary was never asked
// and its Stops were never counted. The ask now rides with the guard's block,
// and every first-pass Stop is counted, whoever holds it.
