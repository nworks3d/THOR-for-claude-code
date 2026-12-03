use super::*;

/// The batch the next report is held to, and what stays owed beyond it,
/// are both named - the summary count and the named lists agree.
#[test]
fn the_evaluation_batch_line_names_the_batch_and_every_rule_left_owed() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut s = EventStore::new(&db).unwrap();
    let mut report = rule("eval-batch-0");
    report.kind = Kind::Report;
    report.bindings = vec![];
    report.falsifier = None;
    report.project = Some("proj".to_string());
    report.tags = vec![store::EVALUATION_REPORT_TAG.to_string()];
    // Filed through THOR's remember tool, the way Claude Code files one
    // By the shared attested fixture.
    serve::attest::fixture::attested_filing(&mut s, &dir.path().join("transcripts"), "doctor-fixture", &report, "toolu_batch_0")
        .unwrap();
    let owed = store::EVALUATION_TEETH_BATCH + 3;
    for i in 0..owed {
        let mut heavy = rule(&format!("heavy-{i:02}"));
        heavy.severity = Some(model::item::Severity::Irreversible);
        heavy.project = Some("proj".to_string());
        legacy_declare(&mut s, &heavy);
        s.append_event("s", "l", "hook", EventKind::ItemServed, &heavy.id, None, "{}").unwrap();
    }
    drop(s);

    let line = evaluation_batch_line(&db, Some("proj"), true).expect("rules are owed");
    assert_eq!(number_before(&line, " rule(s) - its batch"), store::EVALUATION_TEETH_BATCH, "{line}");
    assert_eq!(line.matches("\n  batch: ").count(), store::EVALUATION_TEETH_BATCH, "{line}");
    assert_eq!(number_before(&line, " more rule(s)"), 3, "{line}");
    assert_eq!(line.matches("\n  owed later: ").count(), 3, "{line}");
    assert!(evaluation_batch_line(&db, None, true).is_none(), "no project, no report to file, no line");
}

/// Why:
/// doctor named four items owed a judgement and all four were retracted,
/// so the debt could be settled with the dead and the number meant
/// nothing. The Stop-time ask already dropped them; this line did not.
#[test]
fn a_retracted_item_is_no_longer_counted_as_owing_a_judgement() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("gone");
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/main.rs".to_string() }];
        // A source-file anchor needs a project - a global one would fire in
        // every repository that happens to hold a file by that name.
        item.project = Some("a-project".to_string());
        store::declare(&mut store, "s", "l", "t", &item).unwrap();
        for i in 0..50 {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", "t", "now", &["gone".to_string()]);
        }
        store::retract(&mut store, "s", "l", "t", "gone", "wrong from the start", None).unwrap();
    }
    let line = unjudged_line(&db);
    assert!(
        line.contains("every item that has ever fired has been judged")
            || !line.contains("1 trigger-bound"),
        "a retracted item owes nothing: {line}"
    );
}

// ----------------------------------------------- judgement_debt_line
//
// Built on `serve::usefulness::judgement_debt_counts`, the same fold
// `bin/serve/hook_stop.rs`'s own Stop-time `judgement_debt` now shares - see
// `judgement_debt_line`'s own doc comment for why `doctor` needs this at
// all now that the Stop hook floors each item to at most one ask per
// session (`oordeelschuld-komt-binnen-de-sessie-terug`).

/// Silent at zero, the same convention `ship_line` already uses above: a
/// clean backlog is not a finding - `--full` must not change that.
#[test]
fn items_with_two_current_versions_are_named_with_the_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    for id in ["split-one", "fine-one"] {
        let body = format!(r#"{{"id":"{id}","kind":"orientation","text":"note {id} about the cache folder","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"x","check":null}}"#);
        store.append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
    }
    let body = r#"{"id":"split-one","kind":"orientation","text":"a second version of the note","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"x","check":null}"#;
    store.append_event("s", "l", "a", thor_core::event_store::EventKind::FactCreated, "split-one", None, body).unwrap();
    drop(store);
    let line = split_items_line(&db).expect("one split item");
    assert!(line.contains("1 note(s)") && line.contains("'split-one'") && !line.contains("fine-one"), "{line}");
    assert!(line.contains("resolve") && line.contains("history"), "{line}");
    let events = open_and_read(&db).unwrap();
    assert_eq!(split_item_ids(&events), vec!["split-one".to_string()]);
    let summary = plain_summary(&db, dir.path(), None, None);
    assert!(summary.iter().any(|l| l.starts_with("  PROBLEM: 1 note(s) exist in two versions")), "{summary:?}");
    let many: Vec<String> = (0..13).map(|i| format!("id-{i}")).collect();
    assert!(split_items_words(&many).contains("and 3 more"));
}

#[test]
fn judgement_debt_line_is_silent_when_nothing_is_owed() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert_eq!(judgement_debt_line(&db, None, false), None);
    assert_eq!(judgement_debt_line(&db, Some("thor"), false), None);
    assert_eq!(judgement_debt_line(&db, Some("thor"), true), None);
}

/// Once something is owed, the line names both the store-wide count and
/// this checkout's own share of it - built on the exact same fold the
/// Stop hook acts on, so it can never disagree with what it reports on -
/// and, NAMES the item itself: id, how many times it
/// fired, its kind, and WHERE it fires, so an evaluation has a place to
/// judge "did it belong there" against rather than only a number.
#[test]
fn judgement_debt_line_names_both_numbers_once_something_is_owed() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("owed-global");
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/lib.rs".to_string() }];
        // A source-file anchor needs a project, same reason
        // `a_retracted_item_is_no_longer_counted_as_owing_a_judgement`
        // above already gives: a global one would fire in every
        // repository that happens to have a file by that name.
        item.project = Some("thor".to_string());
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-global".to_string()]);
        }
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("something is owed, the line must speak");
    assert!(line.starts_with("judgement debt: "), "{line}");
    assert!(line.contains("1 item"), "{line}");
    assert!(line.contains("thor"), "must name this checkout's own project: {line}");
    assert!(
        line.contains(&format!("  judgement debt: owed-global ({}x, Rule) at src/lib.rs", serve::usefulness::JUDGEMENT_DEBT_AFTER)),
        "must name the item, its count, its kind and where it fires: {line}"
    );
}

/// Field test 11: the line promised that every owed item "is asked about
/// inside the project's next evaluation". An evaluation asks only about
/// items that fired in the evaluating session or in another session of the
/// project, so an owed item that fired in none is not asked. The sentence now says exactly that,
/// and points at the two calls that settle such an item by hand.
#[test]
fn judgement_debt_line_promises_only_what_the_evaluation_does() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("owed-promise");
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/lib.rs".to_string() }];
        item.project = Some("thor".to_string());
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-promise".to_string()]);
        }
    }
    for project in [Some("thor"), None] {
        let line = judgement_debt_line(&db, project, false).expect("something is owed, the line must speak");
        let first = line.lines().next().unwrap();
        assert!(!first.contains("asked about inside the project's next evaluation"), "the old promise is gone: {first}");
        assert!(first.contains("only when it fired in the evaluating session or in another session of the"), "{first}");
        assert!(first.contains("mark or retract"), "and says how to settle the rest: {first}");
        assert!(first.contains("sessions since its last verdict"), "and what the number after each name means: {first}");
    }
}

/// Why: acme-shop eval 1
/// skipped two owed items because it could not see where they fired;
/// eval 2 skipped three more from the same gap in another session of the
/// same project. The named list now prints the newest serving's own
/// trigger after the binding, so "did it belong where it fired" has an
/// answer to judge.
#[test]
fn judgement_debt_line_names_the_last_trigger_when_one_was_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("owed-with-trigger");
        item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "npm run deploy".to_string() }];
        item.project = Some("thor".to_string());
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..(serve::usefulness::JUDGEMENT_DEBT_AFTER - 1) {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-with-trigger".to_string()]);
        }
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            "the-last-session",
            "l",
            "hook",
            "2026-09-17T00:00:00Z",
            &["owed-with-trigger".to_string()],
            Some("npm run deploy"),
        );
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("something is owed, the line must speak");
    assert!(
        line.contains("  judgement debt: owed-with-trigger (") && line.contains(", last fired at 'npm run deploy'"),
        "must name where the newest serving actually fired: {line}"
    );
}

/// The contrast: no trigger ever recorded (every delivery in this
/// fixture is a plain `record_delivery`) must print no suffix at all,
/// never "last fired at 'None'" or an empty pair of quotes.
#[test]
fn judgement_debt_line_names_no_trigger_clause_when_none_was_ever_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("owed-without-trigger");
        item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "npm run build".to_string() }];
        item.project = Some("thor".to_string());
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-without-trigger".to_string()]);
        }
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("something is owed, the line must speak");
    assert!(!line.contains("last fired at"), "no trigger was ever recorded, so nothing must be named: {line}");
}

/// A checkout that resolves to no project at all still gets an honest
/// answer - the global share of the backlog, said plainly rather than
/// silently dropped - and still gets the item itself named.
#[test]
fn judgement_debt_line_still_speaks_for_a_checkout_with_no_project() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        // NOT `rule()`'s own default binding (`Always`, i.e. pinned): a
        // pinned item is excluded from the judgement debt entirely since
        // So this fixture needs a real trigger to still be
        // "owed" - a global Moment, since this test is specifically about
        // a checkout that resolves to no project at all.
        let mut item = rule("owed-global-2");
        item.bindings = vec![Binding::Moment(intent::Action::Commit)];
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-global-2".to_string()]);
        }
    }
    let line = judgement_debt_line(&db, None, false).expect("a global item is still owed with no project resolved");
    assert!(line.contains("resolves to no project"), "{line}");
    assert!(line.contains("1 global"), "{line}");
    assert!(line.contains("  judgement debt: owed-global-2 ("), "must name the global item too: {line}");
}

/// THE TWENTY-ITEM CAP, the same `NAMES_AT_MOST`/`name_cap` mechanism
/// `decay_line`'s "dead anchor"/"false proof" lists and `crowding_line`'s
/// "outranked" list already use: past twenty, the rest are held back and
/// counted in a tail line rather than printed - `--full` (tested next)
/// is the only way to see them all.
#[test]
fn judgement_debt_line_caps_named_items_at_twenty_with_a_tail() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        for n in 0..25 {
            let id = format!("owed-{n:02}");
            // Distinct text per item - `rule`'s own fixture text is
            // identical for every id, and 25 near-identical rules trip
            // the write gate's own near-duplicate check (Jaccard word
            // overlap >= 0.8, see `model::store::NEAR_DUPLICATE_JACCARD_
            // THRESHOLD`); this fixture's own words are common on
            // purpose except the one that carries `n`, which keeps every
            // pair's overlap well under that bar.
            let mut item = rule(&id);
            item.text = format!("fixture debt case {n:02}");
            // NOT `rule()`'s own default binding (`Always`, i.e.
            // pinned): a pinned item is excluded from the judgement
            // debt entirely and `Always` also exists
            // in this fixture to dodge the crowding limit this loop
            // would otherwise hit (`model::item::MAX_ITEMS`) - a unique
            // Command anchor per item does both jobs at once, with no
            // rival ever sharing one, and (unlike a Path anchor) with no
            // project required to clear ground 19.
            item.bindings =
                vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-debt-command-{n:02}") }];
            store::declare(&mut store, "s", "l", "a", &item).unwrap();
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(&id));
            }
        }
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("25 items are owed, the line must speak");
    assert!(line.contains("25 item"), "{line}");
    let named_lines = line.lines().filter(|l| l.starts_with("  judgement debt: owed-")).count();
    assert_eq!(named_lines, NAMES_AT_MOST, "must name at most twenty: {line}");
    assert!(line.contains("  judgement debt: and 5 more, not named here"), "{line}");
}

/// `--full` LIFTS THE CAP: the same 25-item store as above, but every one
/// of them named and no tail line at all.
#[test]
fn judgement_debt_line_names_all_items_with_full() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        for n in 0..25 {
            let id = format!("owed-{n:02}");
            // Distinct text per item - `rule`'s own fixture text is
            // identical for every id, and 25 near-identical rules trip
            // the write gate's own near-duplicate check (Jaccard word
            // overlap >= 0.8, see `model::store::NEAR_DUPLICATE_JACCARD_
            // THRESHOLD`); this fixture's own words are common on
            // purpose except the one that carries `n`, which keeps every
            // pair's overlap well under that bar.
            let mut item = rule(&id);
            item.text = format!("fixture debt case {n:02}");
            // NOT `rule()`'s own default binding (`Always`, i.e.
            // pinned): a pinned item is excluded from the judgement
            // debt entirely and `Always` also exists
            // in this fixture to dodge the crowding limit this loop
            // would otherwise hit (`model::item::MAX_ITEMS`) - a unique
            // Command anchor per item does both jobs at once, with no
            // rival ever sharing one, and (unlike a Path anchor) with no
            // project required to clear ground 19.
            item.bindings =
                vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-debt-command-{n:02}") }];
            store::declare(&mut store, "s", "l", "a", &item).unwrap();
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(&id));
            }
        }
    }
    let line = judgement_debt_line(&db, Some("thor"), true).expect("25 items are owed, the line must speak");
    let named_lines = line.lines().filter(|l| l.starts_with("  judgement debt: owed-")).count();
    assert_eq!(named_lines, 25, "--full must name every one of them: {line}");
    assert!(!line.contains("not named here"), "--full must leave no tail: {line}");
}

/// THE EVALUATION DEBT'S OWN TAIL, (trigger rewritten
/// several times, most recently from a UTC
/// calendar day to a rolling `serve::usefulness::EVAL_REPORT_COVERS_
/// HOURS`-hour window, with no `tracking_since` grace period at all -
/// see `serve::usefulness`'s own "evaluation debt" section for why: with
/// no sidecar at all yet, a real backlog still gets its tail, and -
/// UNLIKE THE RETIRED `tracking_since` GRACE PERIOD - the "not covered"
/// note appears immediately: no report has ever been seen, so nothing
/// can possibly cover, from the very first Stop this project is ever
/// seen at.
#[test]
fn judgement_debt_line_shows_no_evaluation_in_the_window_with_no_sidecar_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    // Nothing was ever filed, so the line must not say that "none on file passed".
    assert!(line.contains("no evaluation report of this project is on file yet"), "{line}");
    assert!(!line.contains("none on file passed"), "{line}");
    assert!(line.contains("this project has not had an evaluation yet"), "{line}");
    assert!(line.contains("not asked yet"), "{line}");
    assert!(
        line.contains("the Stop hook holds every turn of a session with 10 minutes of its own work here once the project"),
        "{line}"
    );
}

/// Once the sidecar carries a non-zero ask count and a first-asked
/// instant, the tail names both, alongside the "no evaluation in the
/// window" note.
#[test]
fn judgement_debt_line_names_the_ask_count_and_first_asked_day_when_nothing_covers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
    }
    let two_days_ago = serve::time::now_unix() - 2 * 86400;
    seed_eval_debt_state(
        &db,
        "thor",
        serve::usefulness::ProjectEvalState { asked_count: 4, first_asked_since_report: Some(two_days_ago), ..Default::default() },
    );
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(line.contains("no evaluation report of this project is on file yet"), "{line}");
    assert!(line.contains("this project has not had an evaluation yet"), "{line}");
    assert!(line.contains("asked 4 time(s), the first 2 days ago"), "{line}");
    assert!(
        line.contains("the Stop hook holds every turn of a session with 10 minutes of its own work here once the project"),
        "{line}"
    );
}

/// THE FIX ITSELF (`no evaluation is asked outside a project, where no
/// report can be filed`), proven for `doctor`: a checkout with no
/// project still names its own judgement debt (a global item, exactly
/// like `judgement_debt_line_still_speaks_for_a_checkout_with_no_
/// project` above), but the evaluation tail names nothing at all - not
/// a report clause, not a coverage status, not an ask count
/// - and says plainly that the evaluation is only ever asked inside a
///   project. Proven even with a sidecar entry already carrying an ask
///   count and a first-asked clock - the exact shape a sidecar written
///   before this fix could still carry (see `usefulness::update_eval_
/// debt_state`'s own doc comment) - to show that legacy entry is read
///   for nothing here, not merely unmentioned by coincidence.
#[test]
fn judgement_debt_line_names_no_clock_at_all_for_a_checkout_with_no_project() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut item = rule("owed-global-no-project-tail");
        item.bindings = vec![Binding::Moment(intent::Action::Commit)];
        store::declare(&mut store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(&mut store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", &["owed-global-no-project-tail".to_string()]);
        }
    }
    let yesterday = serve::time::now_unix() - 25 * 3600;
    seed_eval_debt_state(
        &db,
        "",
        serve::usefulness::ProjectEvalState { asked_count: 9, first_asked_since_report: Some(yesterday), ..Default::default() },
    );

    let line = judgement_debt_line(&db, None, false).expect("a global item is owed, the line must speak");
    assert!(line.contains("resolves to no project"), "{line}");
    assert!(
        line.contains("the evaluation is only ever asked inside a project"),
        "must say plainly why there is nothing else here: {line}"
    );
    assert!(!line.contains("no evaluation report of this project"), "must never name a report clause for no project: {line}");
    assert!(
        !line.contains("still covers this project") && !line.contains("no evaluation in the last"),
        "must never claim any evaluation status for no project: {line}"
    );
    assert!(!line.contains("asked 9 time(s)"), "must never name an ask count for no project: {line}");
    assert!(
        !line.contains("the Stop hook holds every turn"),
        "must never claim the Stop hook will block, since it never does for no project: {line}"
    );
}

/// A recently seen report still names itself and its age, and says
/// plainly that the last evaluation still covers this project - and the
/// "no evaluation in the window"/ask clauses and the Stop-hook note are
/// all absent. The report must be a REAL live Report in the store, not
/// merely a sidecar entry - see `declare_report`'s own doc comment.
#[test]
fn judgement_debt_line_names_a_recently_seen_report_and_says_it_still_covers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let today = recently_covered();
    {
        let mut store = EventStore::new(&db).unwrap();
        declare_owed_for_eval_debt(&mut store, 12, "thor");
        declare_report_at(&mut store, &report_item("eval-thor-2026-09-14", "thor"), today);
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("a real backlog, the line must speak");
    assert!(
        line.contains(&format!(
            "newest evaluation report 'eval-thor-2026-09-14' (valid, filed by session {DOCTOR_EVALUATOR}), filed today"
        )),
        "{line}"
    );
    assert!(line.contains("the last evaluation still covers this project"), "{line}");
    assert!(!line.contains("no evaluation in the last"), "{line}");
    assert!(!line.contains("the Stop hook holds every turn"), "a report that still covers must leave out the blocking note: {line}");
}

/// UNLIKE THE OLD CEILING GATE: the evaluation tail no longer depends on
/// how many items are owed at all - even a single owed item (nowhere
/// near any ceiling) still shows the "no
/// evaluation in the window" note.
#[test]
fn the_evaluation_tail_speaks_regardless_of_how_few_items_are_owed() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        // Exactly one owed item: real judgement debt (the line must
        // still speak), but nowhere near any ceiling.
        declare_owed_for_eval_debt(&mut store, 1, "thor");
    }
    let line = judgement_debt_line(&db, Some("thor"), false).expect("one item is still owed, the line must speak");
    assert!(line.contains("this project has not had an evaluation yet"), "{line}");
    assert!(
        line.contains("the Stop hook holds every turn of a session with 10 minutes of its own work here once the project"),
        "{line}"
    );
}
