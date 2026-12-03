use super::*;

// ---------------------------------------------- setup note retract ground

fn owner_setup_answers() -> Item {
    Item {
        id: OWNER_SETUP_ANSWERS_ID.to_string(),
        kind: Kind::Report,
        text: "reply length: short. language: Dutch. lanes: work only. rules: kept as seeded. \
               project scoping: yes, per checkout."
            .to_string(),
        bindings: vec![], // ground 6: archive material may carry none
        severity: None,
        project: Some("test-project".to_string()), // ground 21: archive material needs a scope
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None, // ground 10 does not reach a Report
        check: None,
    }
}

fn setup_note() -> Item {
    Item {
        id: SETUP_NOTE_ID.to_string(),
        kind: Kind::Rule,
        text: "walk the owner through setup once, then retract this note".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec!["working-contract".to_string()],
        expires: None,
        key: None,
        falsifier: Some("this note is still served after the owner already answered".to_string()),
        check: None,
    }
}

/// Why: retracting the seeded note must not cost
/// nothing but the words in the reason field - see `gate::retract`'s own
/// doc comment. Nothing is written when the gate refuses it.
#[test]
fn retracting_the_setup_note_with_no_answers_on_record_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

    let err = retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "done", None).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)), "{err}");
    assert!(show(&store, SETUP_NOTE_ID).is_ok(), "a refused retract must leave the note live");
}

/// Storing the answers first is exactly what the refusal above asks for
/// - once they exist as a live item, the same retract goes through.
#[test]
fn retracting_the_setup_note_once_answers_are_on_record_succeeds() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
    declare(&mut store, "s", "l", "a", &owner_setup_answers()).unwrap();

    retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "owner walked through setup", None).unwrap();
    assert!(matches!(show(&store, SETUP_NOTE_ID).unwrap_err(), ReadError::Retracted(_)));
}

/// A reluctant owner is not trapped: recording "no" is still recording an
/// answer, and this is the same code path either way - `retract` never
/// inspects the CONTENT of `OWNER_SETUP_ANSWERS_ID`, only that it exists.
#[test]
fn a_flat_no_recorded_as_the_answer_still_clears_the_note() {
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
    let mut declines = owner_setup_answers();
    declines.text = "he does not want any of this - no rules, no lanes, nothing kept".to_string();
    declare(&mut store, "s", "l", "a", &declines).unwrap();

    retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "owner declined setup", None).unwrap();
}

/// THE NARROW SCOPE THIS GROUND MUST KEEP: an ordinary retract, on an
/// ordinary id, must never even notice this ground exists.
#[test]
fn retracting_an_unrelated_id_never_needs_the_answers_item() {
    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s", "l", "a", &item).unwrap();

    retract(&mut store, "s", "l", "a", &item.id, "config/app.toml is no longer true", None).unwrap();
}

/// A store that never had the seeded note at all (an old install, or one
/// that predates this feature) must retract normally - `show` on an
/// unknown id already refuses with `NotFound` before this ground is ever
/// reached, so there is nothing new here to trip over.
#[test]
fn a_store_with_no_seeded_note_is_unaffected() {
    let mut store = EventStore::in_memory().unwrap();
    let err = retract(&mut store, "s", "l", "a", SETUP_NOTE_ID, "cleanup", None).unwrap_err();
    assert!(matches!(err, WriteError::Store(_)), "an id that was never declared is NotFound, not Refused: {err}");
}

fn mark_useful(store: &mut EventStore, id: &str) {
    store.append_event("s", "l", "a", EventKind::ItemMarkedUseful, id, None, "{}").unwrap();
}

/// `serve_in` with a place recorded on each serving, so another session's
/// firing can be judged from the list.
fn serve_in_at_a_place(store: &mut EventStore, session: &str, id: &str, n: usize) {
    for i in 0..n {
        let this = if i == 0 { session.to_string() } else { format!("{session}-{i}") };
        let body = r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#;
        store.append_event(&this, session, ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, body).unwrap();
    }
}

#[test]
fn a_write_that_is_not_an_evaluation_report_is_never_touched_by_this_gate() {
    let mut store = EventStore::in_memory().unwrap();
    // Real, outstanding judgement debt for "p" - would refuse an
    // evaluation report, must never so much as be consulted for an
    // ordinary Rule or for a Report that carries no evaluation-report
    // tag at all.
    let heavy = heavy_command_rule("heavy-1", "p");
    declare(&mut store, "s", "l", "a", &heavy).unwrap();
    serve_n(&mut store, "heavy-1", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    declare(&mut store, "s", "l", "a", &heavy_command_rule("heavy-2", "p")).expect("an ordinary Rule must never consult this gate");

    let mut untagged_report = eval_report("plain-report-not-tagged", "p");
    untagged_report.tags = vec![];
    declare(&mut store, "s", "l", "a", &untagged_report)
        .expect("a Report with no evaluation-report tag must never be touched by this gate");
}

/// THE OTHER DOOR. `declare` is not the only way an item could end up
/// carrying `EVALUATION_REPORT_TAG` - a `revise` that adds the tag to
/// an item that did not have it is filing exactly as much as a fresh
/// `declare` is, and must be held to the identical conditions.
#[test]
fn revising_an_ordinary_report_onto_the_evaluation_report_tag_is_also_gated() {
    let mut store = EventStore::in_memory().unwrap();
    // This door carries no filing context at all (`FilingContext`), so
    // a revise that files through it is refused outright.
    let mut plain = eval_report("not-yet-an-eval-report", "z");
    plain.tags = vec!["some-other-tag".to_string()];
    declare(&mut store, "s", "l", "a", &plain).expect("an ordinary, untagged Report may be declared freely");

    let mut now_tagged = plain.clone();
    now_tagged.tags.push(EVALUATION_REPORT_TAG.to_string());
    let err = revise(&mut store, "s", "l", "a", &plain, &now_tagged).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("not coming through a THOR tool call"), "{}", refusal.problem);
    assert_eq!(show(&store, "not-yet-an-eval-report").unwrap().tags, vec!["some-other-tag".to_string()], "nothing written");
}

/// THE CONCESSION THIS MUST NOT COST: a report that has ALREADY been
/// filed (it already carries the tag) must stay freely correctable
/// afterwards - conditions that were only ever about the FILING moment
/// must never re-hold a plain typo fix hostage, the same distinction
/// `declare` draws between "may this be created" and "the finished
/// item's own later life".
#[test]
fn revising_an_already_filed_report_that_keeps_the_tag_is_never_gated() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-4", "y");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-4", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);

    // A filed report exists (bypassing declare's own gate on purpose -
    // this fixture is about proving `revise`'s own SEPARATE gate stays
    // out of the way once the tag is already there, not about how it
    // got there).
    let filed = eval_report("already-filed", "y");
    let body = serde_json::to_string(&filed).unwrap();
    store.append_event("legacy", "already-filed", "migration", EventKind::FactCreated, "already-filed", None, &body).unwrap();

    let mut typo_fixed = filed.clone();
    typo_fixed.text = format!("{} (typo fixed)", filed.text);
    revise(&mut store, "s", "l", "a", &filed, &typo_fixed)
        .expect("a report that already carried the tag must stay correctable regardless of live debt");
}

#[test]
fn evaluation_report_filing_is_refused_while_judgement_debt_is_outstanding() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-1", "p");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-1", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);

    let start = record_start(&mut store, "s", "p");
    let err = file_in(&mut store, &eval_report("eval-p-1", "p"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("owe a judgement"), "{}", refusal.problem);
    assert!(show(&store, "eval-p-1").is_err(), "a refused report must not be live");
}

#[test]
fn evaluation_report_filing_succeeds_once_judgement_debt_is_paid_down() {
    let mut store = EventStore::in_memory().unwrap();
    let light = light_command_rule("owed-2", "p");
    declare_noted(&mut store, &light);
    serve_n(&mut store, "owed-2", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    // Attested: only such a verdict clears anything.
    mark_verified(&mut store, "owed-2", "s", true);

    let start = record_start(&mut store, "s", "p");
    file_in(&mut store, &eval_report("eval-p-2", "p"), &start).expect("debt is settled, filing must succeed");
}

#[test]
fn evaluation_report_filing_is_refused_when_a_fired_heavy_rule_has_neither_a_real_tooth_nor_a_real_reason() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-q-old", "q")).unwrap();
    legacy_thinly_answered(&mut store, "unboxed-heavy", Some("q"));
    serve_n(&mut store, "unboxed-heavy", "hook", 1);

    let err = file_now(&mut store, &eval_report("eval-q-new", "q")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("unboxed-heavy"), "{}", refusal.problem);
    assert!(refusal.problem.contains("no current verdict from THOR's trial"), "{}", refusal.problem);
}

/// C: the refusal must not point at a maintenance pass that
/// labels in bulk as the way out. It must send a fresh agent to the real
/// work instead - THOR's trial, by the retest command that
/// decides the rule - and never to relabelling.
#[test]
fn the_filing_refusal_names_the_real_work_and_never_the_bulk_relabel() {
    let mut store = EventStore::in_memory().unwrap();
    file_now(&mut store, &eval_report("eval-c-old", "c")).unwrap();
    legacy_thinly_answered(&mut store, "needs-work", Some("c"));
    serve_n(&mut store, "needs-work", "hook", 1);
    let err = file_now(&mut store, &eval_report("eval-c-new", "c")).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    let text = format!("{} {}", refusal.problem, refusal.fix);
    assert!(!text.contains("backfill_teeth"), "a bulk relabel is never the way out: {text}");
    assert!(text.contains("retest --id 'needs-work'"), "the command that decides it: {text}");
    assert!(text.contains("mcp__thor__revise with only the rule's id"), "{text}");
    assert!(text.contains("A tag, a reason, an open point, a refusal on record or a probe settles nothing"), "{text}");
}

/// C: the judgement half names the owed items, so a writer
/// does not have to go and find them - and says what a verdict must rest
/// on.
#[test]
fn the_filing_refusal_names_every_item_that_owes_a_judgement() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-a", "o"));
    declare_noted(&mut store, &light_command_rule("owed-b", "o"));
    serve_n(&mut store, "owed-a", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    serve_n(&mut store, "owed-b", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "s", "o");
    let err = file_in(&mut store, &eval_report("eval-o-1", "o"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'owed-a'") && refusal.problem.contains("'owed-b'"), "{}", refusal.problem);
    assert!(refusal.problem.contains("not-judgeable:<id>:<reason>"), "the refusal names the honest skip: {}", refusal.problem);
}

// ------------------------------------------ the scoped, frozen judgement
//
// in a fresh evaluation: eight filing attempts, eight
// refusals, on a list that kept growing (14, 6, 13, 4, 4, 1, 5, 4) - the
// evaluation's own writes fired the remember-bound rules, and parallel
// sessions fired items this session never saw. It ended up stamping sixty
// items useful. These pin the fix (see `evaluation_judgement_owed`).

/// An owed item that fired only in another session of the project is on
/// this evaluation's list and holds its report, with the place and the
/// date of those firings kept beside it; the honest exit is the
/// not-judgeable tag.
#[test]
fn an_item_that_fired_only_in_another_session_of_the_project_is_listed_and_holds_the_report() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("elsewhere", "w"));
    for i in 0..JUDGEMENT_DEBT_AFTER {
        let session = format!("other-{i}");
        let body = r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#;
        store.append_event(&session, &session, ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, "elsewhere", None, body).unwrap();
    }
    let start = record_start(&mut store, "this-session", "w");
    assert_eq!(start.frozen.judgement, ["elsewhere"], "it is on the list although this session never saw it fire");
    let fired = &start.frozen.fired["elsewhere"];
    assert!(fired.elsewhere, "{fired:?}");
    assert_eq!(fired.count, JUDGEMENT_DEBT_AFTER);
    assert_eq!(fired.last_date.as_deref(), Some("2026-11-17"));
    assert_eq!(fired.sessions.len(), fired.triggers.len(), "each place keeps the session it was served in: {fired:?}");
    assert!(fired.sessions.iter().all(|s| s.starts_with("other-")), "{fired:?}");
    assert_eq!(fired.triggers, ["git push origin main"]);

    let err = file_in(&mut store, &eval_report("eval-w-1", "w"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'elsewhere'"), "{}", refusal.problem);

    let mut skipped = eval_report("eval-w-2", "w");
    skipped.tags.push("not-judgeable:elsewhere:the firing context is not enough to judge it".to_string());
    file_in(&mut store, &skipped, &start).expect("a not-judgeable tag with a reason settles it for this filing");
    assert_eq!(judgement_debt_in_project(&store, Some("w")).unwrap(), vec!["elsewhere".to_string()], "it stays owed store-wide");
}

/// An item that fired only in sessions that worked in ANOTHER project is
/// not on this project's list, and holds nothing.
#[test]
fn an_item_that_fired_only_in_another_project_is_not_listed() {
    let mut store = EventStore::in_memory().unwrap();
    let mut global = light_command_rule("everywhere", "w");
    global.project = None;
    declare_noted(&mut store, &global);
    declare_noted(&mut store, &light_command_rule("only-q", "q"));
    serve_in(&mut store, "q-session", "only-q", 1);
    serve_in_at_a_place(&mut store, "q-session", "everywhere", JUDGEMENT_DEBT_AFTER);
    assert_eq!(evaluation_judgement_list(&store, Some("w"), "this-session", i64::MAX).unwrap(), Vec::<String>::new());
    let start = record_start(&mut store, "this-session", "w");
    file_in(&mut store, &eval_report("eval-w-1", "w"), &start).expect("nothing of project w is owed");
    // The same global item, once a session that worked in w was served it too, is.
    declare_noted(&mut store, &light_command_rule("own-w", "w"));
    serve_in(&mut store, "q-session", "own-w", 1);
    assert_eq!(evaluation_judgement_list(&store, Some("w"), "this-session", i64::MAX).unwrap(), ["everywhere"]);
}

/// What this session saw fire comes first, then the most-served; five at
/// most, whichever session fired them.
#[test]
fn the_list_keeps_this_sessions_items_first_and_stops_at_five() {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..3 {
        declare_noted(&mut store, &light_command_rule(&format!("mine-{n}"), "pr"));
        serve_in(&mut store, "s", &format!("mine-{n}"), JUDGEMENT_DEBT_AFTER);
    }
    for n in 0..4 {
        declare_noted(&mut store, &light_command_rule(&format!("theirs-{n}"), "pr"));
        serve_in_at_a_place(&mut store, "t", &format!("theirs-{n}"), JUDGEMENT_DEBT_AFTER + 5 + n);
    }
    let list = evaluation_judgement_list(&store, Some("pr"), "s", i64::MAX).unwrap();
    assert_eq!(list, ["mine-0", "mine-1", "mine-2", "theirs-3", "theirs-2"], "{list:?}");
    assert_eq!(judgement_debt_in_project(&store, Some("pr")).unwrap().len(), 7, "the rest stays owed store-wide");
}

/// A fact counts ONCE PER SESSION toward the 40 that make a verdict
/// owed - in the store-wide debt and in an evaluation's frozen list alike.
/// Eighty showings in one session are one session; forty sessions that saw
/// it once each are forty.
#[test]
fn a_fact_counts_once_per_session_toward_the_debt_and_the_frozen_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("one-session", "o"));
    declare_noted(&mut store, &light_command_rule("many-sessions", "o"));
    for _ in 0..JUDGEMENT_DEBT_AFTER * 2 {
        store.append_event("busy", "busy", ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, "one-session", None, "{}").unwrap();
    }
    serve_in(&mut store, "busy", "many-sessions", JUDGEMENT_DEBT_AFTER);
    assert_eq!(served_since_last_verdict_local(&store).unwrap().get("one-session"), Some(&1));
    assert_eq!(served_since_last_verdict_local(&store).unwrap().get("many-sessions"), Some(&JUDGEMENT_DEBT_AFTER));
    assert_eq!(judgement_debt_in_project(&store, Some("o")).unwrap(), vec!["many-sessions".to_string()]);
    assert_eq!(evaluation_judgement_list(&store, Some("o"), "busy", i64::MAX).unwrap(), vec!["many-sessions".to_string()]);
}

/// The list is fixed when the evaluation starts: an item pushed over the
/// threshold afterwards - by the evaluation's own writes firing the
/// remember-bound rules, or by anything else - never joins it.
#[test]
fn nothing_that_fires_after_the_evaluation_started_can_add_to_its_list() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-before", "f"));
    declare_noted(&mut store, &light_command_rule("remember-bound", "f"));
    serve_in(&mut store, "eval-session", "owed-before", JUDGEMENT_DEBT_AFTER);
    serve_in(&mut store, "eval-session", "remember-bound", JUDGEMENT_DEBT_AFTER - 1);
    let start = record_start(&mut store, "eval-session", "f");
    // The evaluation's own writes fire it again, well past the threshold.
    serve_in(&mut store, "late-session", "remember-bound", 10);

    let err = file_in(&mut store, &eval_report("eval-f-1", "f"), &start).unwrap_err();
    let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
    assert!(refusal.problem.contains("'owed-before'"), "{}", refusal.problem);
    assert!(!refusal.problem.contains("remember-bound"), "the list cannot grow: {}", refusal.problem);

    mark_useful(&mut store, "owed-before");
    assert!(file_in(&mut store, &eval_report("eval-f-1", "f"), &start).is_err(), "a verdict with no recorded attestation settles nothing");
    mark_verified(&mut store, "owed-before", "eval-session", true);
    file_in(&mut store, &eval_report("eval-f-1", "f"), &start).expect("the fixed list is settled, so the report files");
}

/// "When in doubt, skip" and "the list must be settled" no longer
/// collide: an explicit skip with a reason settles an item for this
/// filing, and the item stays owed store-wide. A skip without a real
/// reason settles nothing.
#[test]
fn a_skip_with_a_reason_settles_an_item_for_this_filing_only() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("unsure", "n"));
    serve_in(&mut store, "eval-session", "unsure", JUDGEMENT_DEBT_AFTER);
    let start = record_start(&mut store, "eval-session", "n");

    let mut thin = eval_report("eval-n-1", "n");
    thin.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}unsure:no"));
    assert!(file_in(&mut store, &thin, &start).is_err(), "a skip with no real reason settles nothing");

    let mut honest = eval_report("eval-n-1", "n");
    honest.tags.push(format!("{NOT_JUDGEABLE_TAG_PREFIX}unsure:it fired on a grep of a log I never opened"));
    file_in(&mut store, &honest, &start).expect("an honest skip settles it for this filing");
    assert!(judgement_debt_in_project(&store, Some("n")).unwrap().contains(&"unsure".to_string()), "and it stays owed store-wide");
}

/// At the store: a write that files an evaluation report
/// with NO filing context - the model CLI, a replica's drain, a one-off
/// binary, the tool server on a side door - is REFUSED, never waived.
/// Without the gate it would be stored, and its receipt would say "no
/// verdict was required here". Nothing is written, through any door.
#[test]
fn filing_without_context_is_refused_not_waived() {
    let mut store = EventStore::in_memory().unwrap();
    declare_noted(&mut store, &light_command_rule("owed-x", "x"));
    serve_n(&mut store, "owed-x", ASSISTANT_DELIVERY_ACTOR, JUDGEMENT_DEBT_AFTER);
    let report = eval_report("eval-x-1", "x");
    let before = store.get_next_seq().unwrap();

    let refused = |err: WriteError| {
        let WriteError::Refused(refusal) = err else { panic!("expected a refusal: {err}") };
        assert!(
            refusal.problem.contains("not coming through a THOR tool call that both Claude Code and THOR's hook saw"),
            "{}",
            refusal.problem
        );
        assert!(refusal.problem.contains("Nothing was written"), "{}", refusal.problem);
        assert!(refusal.fix.contains("File it with the THOR tool itself") && refusal.fix.contains("ToolSearch"), "{}", refusal.fix);
    };
    refused(declare(&mut store, "s", "l", "a", &report).unwrap_err());
    refused(declare_in(&mut store, "s", "l", "a", &report, None).unwrap_err());
    refused(declare_scoped(&mut store, "s", "l", "mcp", &report, None, None).unwrap_err());
    // An open evaluation changes nothing about it: the context is what
    // the write brings, and this one brings none.
    let start = record_start(&mut store, "s", "x");
    refused(declare_scoped(&mut store, "s", "l", "mcp", &report, None, None).unwrap_err());
    // A side door gives no context at all.
    assert_eq!(FilingContext::new(INFLIGHT_SIDE_DOOR, start.clone()), None);
    // The revise doors: tagging an existing report files it.
    let mut plain = report.clone();
    plain.id = "notes-x".to_string();
    plain.tags = vec!["notes".to_string()];
    declare(&mut store, "s", "l", "a", &plain).unwrap();
    let mut tagged = plain.clone();
    tagged.tags.push(EVALUATION_REPORT_TAG.to_string());
    refused(revise(&mut store, "s", "l", "a", &plain, &tagged).unwrap_err());
    refused(revise_because(&mut store, "s", "l", "a", &plain, &tagged, &plain, None).unwrap_err());

    assert!(show(&store, "eval-x-1").is_err(), "nothing stored");
    let written: Vec<String> =
        store.events_since(before - 1).unwrap().into_iter().map(|e| e.entity_id).filter(|id| id.starts_with("eval-")).collect();
    assert!(written.is_empty(), "no event on the report at all: {written:?}");
    // And the one sentence every door prints.
    let sentence = refusal_sentence(&unattested_filing_refusal("no toolUseId in the call's _meta"));
    assert!(
        sentence.starts_with(
            "REFUSED: this evaluation report is not coming through a THOR tool call that both Claude Code and THOR's hook \
             saw (no toolUseId in the call's _meta), so it could never count - the Stop hook only accepts a report whose \
             filing call is in this session's own transcript. Nothing was written. File it with the THOR tool itself, not \
             a script, a second client, the model CLI or an older binary: if mcp__thor__remember is not loaded yet, load \
             it with ToolSearch, query \"select:mcp__thor__remember,mcp__thor__revise,mcp__thor__mark\", then call it with \
             the same arguments."
        ),
        "{sentence}"
    );
}
