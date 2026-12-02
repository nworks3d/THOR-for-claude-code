use super::*;

/// Doctor names every `answer-guard:` tag whose entry
/// is not in the response rulebook beside the store; one whose entry is
/// there is not named. No rulebook at all: every entry is missing.
#[test]
fn answer_guard_line_names_an_entry_missing_from_the_rulebook() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut say = rule("fx-say");
        say.tags = vec!["answer-guard:no-such-entry".to_string()];
        legacy_declare(&mut s, &say);
        let mut known = rule("fx-known");
        known.tags = vec!["answer-guard:no-plain-language-tldr".to_string()];
        legacy_declare(&mut s, &known);
        legacy_declare(&mut s, &rule("fx-plain"));
    }
    let line = answer_guard_line(&db).expect("no rulebook: both entries are missing");
    assert!(line.contains("answer-guard: 2 rule(s)") && line.contains("does not exist or does not read as a rulebook"), "{line}");

    std::fs::write(
        serve::respond::default_rulebook_path(&db),
        r#"[{"id": "no-plain-language-tldr", "any_of": ["commit "], "reminder": "Open with a summary."}]"#,
    )
    .unwrap();
    let line = answer_guard_line(&db).expect("one entry is still missing");
    assert!(line.contains("answer-guard: 1 rule(s) name a response-rulebook entry that is not there"), "{line}");
    assert!(line.contains("  fx-say - its answer-guard entry 'no-such-entry' is not in the response rulebook"), "{line}");
    assert!(!line.contains("fx-known") && !line.contains("fx-plain"), "{line}");
    assert!(report(&db, None, None, None, None, None, false, None).iter().any(|l| l.contains("fx-say - its answer-guard entry")), "part of doctor's report");

    std::fs::write(
        serve::respond::default_rulebook_path(&db),
        r#"[{"id": "no-plain-language-tldr", "reminder": "a"}, {"id": "no-such-entry", "reminder": "b"}]"#,
    )
    .unwrap();
    assert_eq!(answer_guard_line(&db), None, "every named entry exists: silent");
}

/// The open points line - THOR's own counted and named
/// apart from the legacy ones an agent filed, which are listed for the
/// owner. Silent on a store with none.
#[test]
fn open_points_line_counts_machine_and_legacy_apart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        legacy_declare(&mut s, &rule("plain-fixture"));
    }
    assert_eq!(open_points_line(&db, false), None);
    {
        let mut s = EventStore::open_existing(&db).unwrap();
        // A file-check rule of a project with no registered working copy:
        // an evaluation start writes THOR's own point for it.
        let mut held = rule("held-fixture");
        held.project = Some("gamma".to_string());
        held.text = "README.md keeps `x marks it`.".to_string();
        held.bindings = vec![model::item::Binding::Target { kind: model::item::TargetKind::Path, value: "README.md".to_string() }];
        held.check = Some(model::item::Check::Contains { path: "README.md".to_string(), literal: "x marks it".to_string() });
        legacy_declare(&mut s, &held);
        serve::eval_session::start(&db, &mut s, "0de7dc52-1b97-4b66-948f-61e4438043b2", "gamma", "command").expect("the evaluation starts");
        // And one an agent filed before this build.
        let mut old = rule("open-old-fixture");
        old.kind = model::item::Kind::Report;
        old.bindings = vec![];
        old.falsifier = None;
        old.project = Some("gamma".to_string());
        old.text = "held-fixture still needs a real call, later.".to_string();
        old.tags = vec![store::OPEN_POINT_TAG.to_string()];
        legacy_declare(&mut s, &old);
    }
    let line = open_points_line(&db, false).expect("two open points");
    assert!(line.starts_with("open points: 1 written by THOR itself (machine)"), "{line}");
    assert!(line.contains("; 1 legacy (filed by an agent before THOR wrote them itself) - they settle nothing and hold no filing"), "{line}");
    assert!(line.contains("  machine: open-no-working-copy-gamma [gamma] no-working-copy - about gamma"), "{line}");
    assert!(line.contains("  legacy: open-old-fixture [gamma] held-fixture still needs a real call, later."), "{line}");
}

// ------------------------------------------ the evaluations

/// One VALID evaluation of project `p` by `DOCTOR_EVALUATOR`: `useful`
/// items judged useful, `noise` judged noise and `skipped` skipped with a
/// reason, all on its frozen judgement list - each verdict given through
/// THOR's mark tool and verified the way a Stop verifies it - then the
/// report filed and validated. Returns the validator's record.
fn evaluation_with_verdicts(store: &mut EventStore, p: &str, useful: usize, noise: usize, skipped: usize) -> model::store::EvaluationValidation {
    let transcripts = tempfile::tempdir().unwrap();
    let session = DOCTOR_EVALUATOR;
    let ids: Vec<String> = (0..useful + noise + skipped).map(|i| format!("judged-{p}-{i:02}")).collect();
    for id in &ids {
        let mut item = rule(id);
        item.text = format!("fixture judged rule {id}");
        item.project = Some(p.to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-judged-{id}") }];
        store::declare(store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(store, &serve::deliver::nth_session(session, i), session, serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(id));
        }
    }
    let start = serve::attest::fixture::quiet_start(store, session, p);
    assert_eq!(start.frozen.judgement.len(), ids.len(), "fixture sanity: every item is on the frozen list");
    for (i, id) in ids.iter().enumerate().take(useful + noise) {
        serve::attest::fixture::attested_mark(store, transcripts.path(), session, id, i >= useful, &format!("toolu_mark_{i}"));
    }
    let mut report = report_item(&format!("eval-{p}-2026-09-30"), p);
    report.tags.extend(ids[useful + noise..].iter().map(|id| format!("not-judgeable:{id}:the fixture never saw where it fired")));
    serve::eval_filing::fixture::valid_filing(store, transcripts.path(), session, &report, "toolu_filing")
}

/// G16.4 (B7): 3 useful, 1 noise, 1 skipped (a full list of five) - doctor
/// names the newest evaluation that counts and its share, "75% useful",
/// and no flag.
#[test]
fn evaluations_line_shows_the_share() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let record = evaluation_with_verdicts(&mut EventStore::new(&db).unwrap(), "fxp", 3, 1, 1);
    assert_eq!((record.verdicts.useful, record.verdicts.noise, record.verdicts.skipped), (3, 1, 1), "{record:?}");
    let line = evaluations_line(&db, Some("fxp")).expect("a valid evaluation, the line must speak");
    assert!(
        line.starts_with(&format!(
            "evaluations: newest evaluation report 'eval-fxp-2026-09-30' (valid, filed by session {DOCTOR_EVALUATOR})"
        )),
        "{line}"
    );
    assert!(line.contains("  eval-fxp-2026-09-30: 3 useful, 1 noise, 1 skipped (75% useful)"), "{line}");
    assert!(!line.contains("every verdict went one way"), "{line}");
    assert_eq!(evaluations_line(&db, Some("other")), None, "silent for a project with no report at all");
    assert_eq!(evaluations_line(&db, None), None, "silent outside a project");
}

/// R16.6 (B7): a whole judgement list (the cap, five items) judged useful,
/// every one - doctor flags it: a blind pass looks exactly like this.
#[test]
fn one_way_flag_at_a_full_list_of_verdicts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    evaluation_with_verdicts(&mut EventStore::new(&db).unwrap(), "fxp", 5, 0, 0);
    let line = evaluations_line(&db, Some("fxp")).unwrap();
    assert!(
        line.contains(
            "eval-fxp-2026-09-30: 5 useful, 0 noise, 0 skipped (100% useful) - every verdict went one way - a blind pass \
                 looks exactly like this; nothing here can tell whether the items were read"
        ),
        "{line}"
    );

    // Four the same way is below the flag's floor.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    evaluation_with_verdicts(&mut EventStore::new(&db).unwrap(), "fxp", 0, 4, 0);
    let line = evaluations_line(&db, Some("fxp")).unwrap();
    assert!(line.contains("0 useful, 4 noise, 0 skipped (0% useful)") && !line.contains("went one way"), "{line}");
}

/// B5, B6: THOR's own open points of a project a valid evaluation was
/// filed past are the owner's; doctor counts them against the budget of
/// 8, names each with who carried it, and over the budget opens with the
/// same banner as the owner's session start. The points and the
/// validator's record are written raw here - what doctor reads, not how
/// the machine pass makes them (`serve/tests/owner_queue_banner.rs` and
/// `serve::eval_filing`'s units prove that).
/// THOR's one store-wide point (the rules with no project) is
/// carried by every project's valid evaluations together and counted ONCE
/// in the owner queue - never against a project's budget: eight points of
/// fxp's own plus that one open no banner.
#[test]
fn owner_queue_line_counts_the_store_wide_point_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let point = |id: String, project: Option<&str>, blocker: &store::Blocker| Item {
        id,
        kind: Kind::Report,
        text: "THOR's own open point".to_string(),
        bindings: vec![],
        severity: None,
        project: project.map(str::to_string),
        tags: store::machine_point_tags(blocker),
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let entry = |subject: &str, session: &str| store::CarryEntry {
        subject: subject.to_string(),
        carried: 0,
        session: session.to_string(),
        agent: None,
    };
    let mut fxp_carry = Vec::new();
    for i in 0..store::OPEN_POINTS_OWNER_BUDGET {
        let subject = format!("notes-{i}.md");
        let blocker = store::Blocker::WorkingTreeDiffers { path: subject.clone() };
        let body = store::canonical_body(&point(store::machine_point_id("fxp", &blocker), Some("fxp"), &blocker)).unwrap();
        store.append_event("s", "s", "eval-machine", EventKind::FactCreated, &store::machine_point_id("fxp", &blocker), None, &body).unwrap();
        fxp_carry.push(entry(&subject, DOCTOR_EVALUATOR));
    }
    let global = store::Blocker::global_rules();
    let id = store::machine_point_id("fxp", &global);
    assert_eq!(id, store::GLOBAL_RULES_POINT_ID, "one id whatever project is evaluated");
    let body = store::canonical_body(&point(id.clone(), None, &global)).unwrap();
    store.append_event("s", "s", "eval-machine", EventKind::FactCreated, &id, None, &body).unwrap();
    fxp_carry.push(entry(store::GLOBAL_RULES_SUBJECT, DOCTOR_EVALUATOR));
    let other = "7a1e0c3a-0000-4000-8000-0000000000b2";
    for (report, project, session, carry, at) in [
        ("eval-fxp-2026-09-29", "fxp", DOCTOR_EVALUATOR, fxp_carry, "2026-09-29T10:00:00Z"),
        ("eval-beta-2026-09-30", "beta", other, vec![entry(store::GLOBAL_RULES_SUBJECT, other)], "2026-09-30T10:00:00Z"),
    ] {
        let validation = store::EvaluationValidation {
            valid: true,
            why: String::new(),
            drift: false,
            report: report.to_string(),
            report_seq: 1,
            project: Some(project.to_string()),
            session: session.to_string(),
            agent: None,
            started_seq: Some(1),
            filed_seq: Some(2),
            filed_at: Some(at.to_string()),
            machine_sha256: None,
            verdicts: store::VerdictShares::default(),
            carry,
        };
        let body = serde_json::to_string(&validation).unwrap();
        store.append_event("s", "s", "eval-validator", EventKind::GateStoodAside, report, None, &body).unwrap();
    }
    drop(store);
    let line = owner_queue_line(&db).expect("points wait on the owner");
    assert!(!line.contains("[THOR] 9 open points"), "the store-wide point is in no project's budget: {line}");
    assert!(line.starts_with("owner queue: 8 of THOR's open points in 'fxp' wait on the owner (budget 8)"), "{line}");
    assert!(
        line.contains(&format!(
            "owner queue, the whole memory: {} - one point for every project's rules with no project",
            store::GLOBAL_RULES_POINT_ID
        )) && line.contains(&format!("carried by session {DOCTOR_EVALUATOR} on 2026-09-29, {other} on 2026-09-30")),
        "counted once, carried by both projects' evaluations: {line}"
    );
    assert_eq!(line.matches(store::GLOBAL_RULES_POINT_ID).count(), 1, "{line}");
}

#[test]
fn owner_queue_line_counts_against_the_budget() {
    let queue = |n: usize| {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        let mut carry = Vec::new();
        for i in 0..n {
            let subject = format!("notes-{i}.md");
            let blocker = store::Blocker::WorkingTreeDiffers { path: subject.clone() };
            let point = Item {
                id: store::machine_point_id("fxp", &blocker),
                kind: Kind::Report,
                text: format!("THOR's own open point about {subject}"),
                bindings: vec![],
                severity: None,
                project: Some("fxp".to_string()),
                tags: store::machine_point_tags(&blocker),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            let body = store::canonical_body(&point).unwrap();
            store.append_event("s", "s", "eval-machine", EventKind::FactCreated, &point.id, None, &body).unwrap();
            carry.push(store::CarryEntry { subject, carried: 0, session: DOCTOR_EVALUATOR.to_string(), agent: None });
        }
        let validation = store::EvaluationValidation {
            valid: true,
            why: String::new(),
            drift: false,
            report: "eval-fxp-2026-09-29".to_string(),
            report_seq: 1,
            project: Some("fxp".to_string()),
            session: DOCTOR_EVALUATOR.to_string(),
            agent: None,
            started_seq: Some(1),
            filed_seq: Some(2),
            filed_at: Some("2026-09-29T10:00:00Z".to_string()),
            machine_sha256: None,
            verdicts: store::VerdictShares::default(),
            carry,
        };
        let body = serde_json::to_string(&validation).unwrap();
        store.append_event("s", "s", "eval-validator", EventKind::GateStoodAside, "eval-fxp-2026-09-29", None, &body).unwrap();
        drop(store);
        (dir, owner_queue_line(&db))
    };
    let (_dir, none) = queue(0);
    assert_eq!(none, None, "silent when nothing waits on the owner");

    let (_dir, within) = queue(3);
    let within = within.expect("three points wait on the owner");
    assert!(
        within.starts_with("owner queue: 3 of THOR's open points in 'fxp' wait on the owner (budget 8)"),
        "within the budget: no banner: {within}"
    );
    assert!(
        within.contains(&format!("  open-working-tree-differs-fxp-notes-0-md - carried by session {DOCTOR_EVALUATOR} on 2026-09-29")),
        "{within}"
    );

    let (_dir, over) = queue(9);
    let over = over.expect("nine points wait on the owner");
    assert!(
        over.starts_with(
            "[THOR] 9 open points wait on YOU in fxp (budget 8) - each one says what to do, step by step\nowner queue: 9 of \
                 THOR's open points in 'fxp' wait on the owner (budget 8)"
        ),
        "{over}"
    );
}
